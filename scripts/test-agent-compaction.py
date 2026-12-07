#!/usr/bin/env python3
"""Compaction checkpoints stay bounded and isolated from sibling Herdr sessions."""
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/agent"))
from compaction_memory import HANDOFF_LIMIT, checkpoint
from graph import open_graph


class CompactionTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.state = self.root / "state" / "angi-swarm"
        self.run = self.state / "angi-build"
        self.run.mkdir(parents=True)
        (self.run / "run.json").write_text(json.dumps({"brief": "Deliver the redesign and retain the native checks."}))
        data = self.root / "data" / "opencode"
        data.mkdir(parents=True)
        self.enterContext(patch.dict(os.environ, {
            "XDG_DATA_HOME": str(data.parent), "XDG_STATE_HOME": str(self.state.parent),
            "AGX_SWARM_RUN": str(self.run), "AGX_SWARM_ROLE": "builder",
        }))
        self.db = sqlite3.connect(data / "opencode.db")
        self.addCleanup(self.db.close)
        self.db.executescript("""
            CREATE TABLE session(id TEXT PRIMARY KEY, agent TEXT, parent_id TEXT);
            CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
            CREATE TABLE part(id TEXT PRIMARY KEY, session_id TEXT, message_id TEXT, data TEXT);
            CREATE TABLE todo(session_id TEXT, content TEXT, status TEXT, position INTEGER);
            INSERT INTO session VALUES('ses_builder', 'angi-builder', NULL);
            INSERT INTO session VALUES('ses_tester', 'angi-tester', NULL);
            INSERT INTO session VALUES('ses_plain', 'build', NULL);
            INSERT INTO todo VALUES('ses_builder', 'Run responsive checks', 'pending', 0);
            INSERT INTO todo VALUES('ses_builder', 'Old finished item', 'completed', 1);
        """)
        self.message(1, "Wait for assignment.")
        self.message(2, "[ANGI message 2 from orchestrator] Implement the keyboard navigation.")
        self.message(3, "Use Control+K and keep mobile behavior unchanged.")
        self.message(4, "Synthetic instruction that must never become a user correction.", synthetic=True)

    def message(self, number, text, *, summary=False, synthetic=False, session="ses_builder"):
        key = f"msg_{number:06d}"
        data = {"role": "assistant" if summary else "user"}
        if summary:
            data.update(agent="compaction", summary=True, time={"completed": number})
        with self.db:
            self.db.execute("INSERT INTO message VALUES (?,?,?,?)", (key, session, number, json.dumps(data)))
            self.db.execute("INSERT INTO part VALUES (?,?,?,?)", ("prt_" + key, session, key,
                            json.dumps({"type": "text", "text": text, "synthetic": synthetic})))
        return key

    def test_hundreds_of_compactions_replace_one_checkpoint_and_preserve_input(self):
        for number in range(10, 260):
            last = self.message(number, f"## Next steps\nVerify change {number}.\n\n## Progress\n"
                                        "The build passed. token: private-value", summary=True)
            self.assertLessEqual(len(checkpoint("ses_builder", last)), HANDOFF_LIMIT)
        handoff = checkpoint("ses_builder")
        for evidence in ("retain the native checks", "Implement the keyboard navigation", "Use Control+K",
                         "Run responsive checks", "Verify change 259", "[hidden]"):
            self.assertIn(evidence, handoff)
        for stale in ("Verify change 10.", "Old finished item", "Synthetic instruction", "private-value"):
            self.assertNotIn(stale, handoff)
        with open_graph(self.state) as graph:
            row = graph.db.execute("SELECT session, summary_id FROM compaction_checkpoints").fetchall()
            self.assertEqual([tuple(item) for item in row], [("ses_builder", last)])
            self.assertEqual(graph.counts(), {"work": 1})

    def test_sibling_isolation_and_memory_controls(self):
        last = self.message(10, "## Blockers\nBuilder-only detail.", summary=True)
        self.assertIn("Builder-only detail", checkpoint("ses_builder", last))
        self.assertNotIn("Builder-only detail", checkpoint("ses_tester"))
        self.assertEqual(checkpoint("ses_plain"), "")
        with open_graph(self.state) as graph:
            graph.set_enabled(False)
        self.assertEqual(checkpoint("ses_builder"), "")
        with open_graph(self.state) as graph:
            graph.set_enabled(True)
            graph.forget(graph.find("work", self.run.name))
            self.assertEqual(graph.db.execute("SELECT COUNT(*) FROM compaction_checkpoints").fetchone()[0], 0)
        self.assertEqual(checkpoint("ses_builder"), "")

    def test_late_or_failed_summary_cannot_replace_latest_checkpoint(self):
        old = self.message(10, "## Next steps\nEarlier action.", summary=True)
        latest = self.message(11, "## Next steps\nCurrent action.", summary=True)
        failed = self.message(12, "Broken summary.", summary=True)
        with self.db:
            self.db.execute("UPDATE message SET data=json_set(data,'$.error','aborted') WHERE id=?", (failed,))
        self.assertIn("Current action", checkpoint("ses_builder", latest))
        checkpoint("ses_builder", old)
        self.assertIn("Current action", checkpoint("ses_builder"))
        self.assertNotIn("Broken summary", checkpoint("ses_builder"))


if __name__ == "__main__":
    unittest.main()
