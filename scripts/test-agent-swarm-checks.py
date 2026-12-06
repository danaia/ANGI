#!/usr/bin/env python3
"""Check that a browser failure prevents a verified report for a green native build."""
from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/agent"))
from messaging import database
from swarm_checks import check, load, tick, verify
from work_history import write_report


class VerifiedBuild(unittest.TestCase):
    def setUp(self):
        temporary = self.enterContext(tempfile.TemporaryDirectory())
        self.state = Path(temporary)
        self.root = self.state / "app"
        self.root.mkdir()
        (self.root / "src").write_text("first")
        self.run = self.state / "angi-swarm" / "test"
        self.run.mkdir(parents=True)
        (self.run / "run.json").write_text('{"project": "/project"}')
        self.enterContext(patch.dict(os.environ, {"XDG_STATE_HOME": str(self.state), "AGX_SWARM_RUN": str(self.run)}))
        self.enterContext(patch("swarm_checks.project", return_value=self.root))
        self.enterContext(redirect_stdout(io.StringIO()))

    def command(self, role, kind, options=(), source="pass"):
        with patch.dict(os.environ, {"AGX_SWARM_ROLE": role}):
            return check([kind, *options, "--", sys.executable, "-c", source])

    def build_preview(self):
        source = "from pathlib import Path; Path('dist').mkdir(exist_ok=True); Path('dist/index.html').write_text('Queue')"
        self.assertEqual(self.command("builder", "build", ["--preview", "dist", "--expect", "Queue"], source), 0)

    def submit(self):
        self.assertEqual(self.command("tester", "test"), 0)
        self.assertEqual(self.command("tester", "build", source="from pathlib import Path; Path('dist/index.html').write_text('Queue')"), 0)
        with patch.dict(os.environ, {"AGX_SWARM_ROLE": "tester"}):
            verify("Native checks passed.")

    def test_browser_starts_before_tester_and_only_current_pass_saves(self):
        self.build_preview()
        mobile_failure = {"status": "failed", "viewports": [{"viewport": [390, 844], "detail": "Queue missing"}]}
        with patch("swarm_checks.browser_result", return_value=mobile_failure) as browser:
            tick(self.run, self.root)
            self.submit()
            tick(self.run, self.root)
            browser.assert_called_once()
        self.assertFalse((self.run / "report.json").exists())
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT sender,recipient,body FROM mail").fetchall(), [
                ("runner", "builder", "Chromium verification failed. Browser observations: 390×844: Queue missing"),
            ])

        (self.root / "src").write_text("fixed")
        self.build_preview()
        with patch("swarm_checks.browser_result", return_value={"status": "passed"}) as browser:
            tick(self.run, self.root)
            self.assertFalse((self.run / "report.json").exists())
            self.submit()
            with patch("work_history.write_report", wraps=write_report) as save:
                tick(self.run, self.root)
                tick(self.run, self.root)
                save.assert_called_once()
            browser.assert_called_once()
        self.assertIn("Chromium passed", load(self.run / "report.json")["summary"])

    def test_failed_build_retains_browser_requirement(self):
        self.build_preview()
        self.assertEqual(self.command("builder", "build", source="raise SystemExit(1)"), 1)
        with self.assertRaisesRegex(ValueError, "Pass --preview"):
            self.command("builder", "build")
        self.submit()
        tick(self.run, self.root)
        self.assertFalse((self.run / "report.json").exists())


if __name__ == "__main__":
    unittest.main()
