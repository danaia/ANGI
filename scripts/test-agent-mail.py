#!/usr/bin/env python3
"""Exercise durable messaging and isolation without invoking a model."""
import concurrent.futures
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/agent"))
from messaging import current_run, database, enqueue, inbox
from session import attach, deliver_pending, iterate, live_runs
import chat


class MailTests(unittest.TestCase):
    def test_inbox_excludes_assignments_the_dispatcher_has_not_delivered(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            enqueue(run, "orchestrator", "builder", "Pending assignment")
            identifier = enqueue(run, "orchestrator", "builder", "Delivered assignment")
            with database(run) as connection:
                connection.execute("UPDATE mail SET delivered=1 WHERE id=?", (identifier,))
            with patch("messaging.current_run", return_value=run), patch.dict(os.environ, {"AGX_SWARM_ROLE": "builder"}):
                with redirect_stdout(io.StringIO()) as output:
                    inbox()
            self.assertEqual([item["text"] for item in json.loads(output.getvalue())], ["Delivered assignment"])

    def test_delivers_only_one_message_to_a_ready_registered_peer(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            for role in ("orchestrator", "builder", "tester", "builder"):
                enqueue(run, "user", role, "Check readiness")
            live = {"agents": [{"pane_id": "w1:p1", "agent_status": "working"}, {"pane_id": "w1:p2", "agent_status": "idle"}]}
            manifest = {"session": "angi-test", "panes": {"orchestrator": "w1:p1", "builder": "w1:p2", "tester": "w1:p3"}}
            with patch("session.herdr", side_effect=[live, {}]) as api:
                deliver_pending(run, manifest)
                self.assertEqual(api.call_args.args[:4], ("angi-test", "agent", "prompt", "w1:p2"))
                self.assertEqual(api.call_count, 2)
            with database(run) as connection:
                self.assertEqual(connection.execute("SELECT delivered FROM mail ORDER BY id").fetchall(), [(0,), (1,), (0,), (0,)])

    def test_builder_debug_marker_precedes_mail_heading(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            enqueue(run, "orchestrator", "builder", "[builder-low] Diagnose the failed check")
            live = {"agents": [{"pane_id": "w1:p2", "agent_status": "idle"}]}
            with patch("session.herdr", side_effect=[live, {}]) as api:
                deliver_pending(run, {"session": "angi-test", "panes": {"builder": "w1:p2"}})
                self.assertEqual(api.call_args.args[-1], "[builder-low] [ANGI message 1 from orchestrator] Diagnose the failed check")

    def test_waiting_question_holds_mail_even_if_herdr_reports_idle(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            enqueue(run, "orchestrator", "builder", "Follow-up assignment")
            live = {"agents": [{"pane_id": "w1:p2", "agent_status": "idle"}]}
            manifest = {"session": "angi-test", "panes": {"builder": "w1:p2"}}
            with patch("session.herdr", return_value=live) as api:
                with patch("swarm_questions.live_requests", return_value=[(run, {"role": "builder"})]):
                    deliver_pending(run, manifest)
                api.assert_called_once_with("angi-test", "agent", "list")
                deliver_pending(run, manifest)
                self.assertEqual(api.call_args.args[1:4], ("agent", "prompt", "w1:p2"))

    def test_fixed_acceptance_starts_deferred_tester_for_a_runner_blocker(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            enqueue(run, "runner", "tester", "The configured browser is unavailable.")
            manifest = {"session": "angi-test", "panes": {"tester": "w1:p3"}, "acceptance": {"test": ["pytest"]}}
            with patch("session.herdr", return_value={"agents": []}), patch("session.start_role") as start:
                deliver_pending(run, manifest)
            start.assert_called_once_with("angi-test", "tester", "w1:p3",
                                          "Read your assignment with agent inbox --message 1. Then act on it.")
            with database(run) as connection:
                self.assertEqual(connection.execute("SELECT delivered FROM mail").fetchone()[0], 1)

    def test_deferred_tester_starts_with_the_builder_handoff(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            manifest = {"session": "angi-test", "panes": {"tester": "w1:p3"}, "defer_tester": True}
            with patch("session.herdr", return_value={"agents": []}), patch("session.start_role") as start:
                deliver_pending(run, manifest)
                start.assert_not_called()
                handoff = "Run both commands:\nagent check test -- ./test.sh\nagent check build -- ./build.sh"
                identifier = enqueue(run, "builder", "tester", handoff)
                with patch("messaging.current_run", return_value=run), patch.dict(os.environ, {"AGX_SWARM_ROLE": "tester"}):
                    with redirect_stdout(io.StringIO()) as output:
                        inbox(identifier)
                    self.assertEqual(json.loads(output.getvalue())[0]["text"], handoff)
                with patch("messaging.current_run", return_value=run), patch.dict(os.environ, {"AGX_SWARM_ROLE": "builder"}):
                    with self.assertRaisesRegex(ValueError, "No assignment"):
                        inbox(identifier)
                deliver_pending(run, manifest)
            start.assert_called_once_with("angi-test", "tester", "w1:p3",
                                          "Read your assignment with agent inbox --message 1. Then act on it.")

    def test_submission_failure_preserves_the_message(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            enqueue(run, "tester", "builder", "Fix the failing test")
            live = {"agents": [{"pane_id": "w1:p2", "agent_status": "done"}]}
            with patch("session.herdr", side_effect=[live, RuntimeError("Disconnected")]):
                with self.assertRaises(RuntimeError):
                    deliver_pending(run, {"session": "angi-test", "panes": {"builder": "w1:p2"}})
            with database(run) as connection:
                self.assertEqual(connection.execute("SELECT delivered FROM mail").fetchone()[0], 0)

    def test_review_feedback_wakes_only_the_same_orchestrator(self):
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary)
            run = state / "angi-review"
            run.mkdir()
            (state / "current").write_text(run.name)
            manifest = {"session": run.name, "panes": {"orchestrator": "w1:p1", "builder": "w1:p2"}}
            (run / "run.json").write_text(json.dumps(manifest))
            live = {"agents": [{"pane_id": pane, "state": "idle"} for pane in manifest["panes"].values()]}
            with patch.dict(os.environ, {"AGX_SWARM_RUN": ""}), redirect_stdout(io.StringIO()):
                with patch("session.herdr", side_effect=[live, live, {}]) as api:
                    iterate(state, "Improve the mobile layout.")
                    deliver_pending(run, manifest)
            api.assert_called_with(run.name, "agent", "prompt", "w1:p1",
                                   "[ANGI message 1 from user] Improve the mobile layout.")
            with database(run) as connection:
                self.assertEqual(connection.execute("SELECT sender,recipient,delivered FROM mail").fetchall(),
                                 [("user", "orchestrator", 1)])

    def test_desktop_chat_refines_the_live_project_without_another_agent(self):
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary)
            older, current = state / "angi-older", state / "angi-current"
            for run, project in ((older, "Other"), (current, "Project")):
                run.mkdir()
                (run / "run.json").write_text(json.dumps({
                    "session": run.name, "project": str(state / project),
                    "panes": {"orchestrator": "w1:p1"},
                }))
            (state / "current").write_text(current.name)
            live = {"agents": [{"pane_id": "w1:p1", "state": "idle"}]}
            with patch.dict(os.environ, {"AGX_CHAT_PREVIEW_PROJECT": ""}), \
                    patch("chat.prepare", side_effect=AssertionError("started a separate Chat model")), \
                    patch("session.herdr", return_value=live) as api:
                self.assertEqual(chat.turn(state, "Refine the layout.", session_id="ses_existing"),
                                 {"text": "Queued your request for the current swarm on Project."})
                api.assert_called_once_with(current.name, "agent", "list", timeout=3)
                api.reset_mock()
                reply = chat.turn(state, "Update the notes.", folder=str(state / "Other"))
                self.assertIn("swarm on Other", reply["text"])
                api.assert_called_once_with(older.name, "agent", "list", timeout=3)
            for run, expected in ((current, "Refine the layout."), (older, "Update the notes.")):
                with database(run) as connection:
                    self.assertEqual(connection.execute("SELECT sender, recipient, body FROM mail").fetchall(),
                                     [("user", "orchestrator", expected)])

    def test_concurrent_peer_messages_survive_reopen(self):
        with tempfile.TemporaryDirectory() as temporary:
            run = Path(temporary)
            with database(run):
                pass
            with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
                ids = list(pool.map(lambda index: enqueue(run, "builder", "tester", f"Check {index}"), range(60)))
            self.assertEqual(len(set(ids)), 60)
            with database(run) as connection:
                self.assertEqual(connection.execute("SELECT COUNT(*) FROM mail WHERE delivered=0").fetchone()[0], 60)

    def test_rejects_invalid_recipient_and_empty_message(self):
        with tempfile.TemporaryDirectory() as temporary:
            for recipient, text in (("shell", "test"), ("builder", "  ")):
                with self.assertRaises(ValueError):
                    enqueue(Path(temporary), "user", recipient, text)

    def test_run_must_be_inside_private_state(self):
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary)
            run = state / "angi-swarm/run"
            run.mkdir(parents=True)
            with patch.dict(os.environ, {"XDG_STATE_HOME": str(state), "AGX_SWARM_RUN": str(run)}):
                self.assertEqual(current_run(), run)
                os.environ["AGX_SWARM_RUN"] = str(state)
                with self.assertRaises(RuntimeError):
                    current_run()


class AttachTests(unittest.TestCase):
    def runs(self, state, **sessions):
        for name, record in sessions.items():
            (state / name).mkdir()
            (state / name / "run.json").write_text(__import__("json").dumps(record))

    def test_live_runs_skip_stopped_servers_and_os_runs_newest_first(self):
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary)
            self.runs(state, **{
                "angi-20261117-100000-1": {"session": "angi-20261117-100000-1"},
                "angi-20261117-110000-2": {"session": "angi-20261117-110000-2"},
                "angi-20261117-120000-3": {"session": "angi-20261117-120000-3"},
                "angi-os-20261117-130000-4": {"mode": "os", "solo": True},
            })

            def server(name, *arguments, timeout=45):
                if name == "angi-20261117-110000-2":
                    raise RuntimeError("no server")
                return {}
            with patch("session.herdr", side_effect=server):
                self.assertEqual([run.name for run in live_runs(state)], ["angi-20261117-120000-3", "angi-20261117-100000-1"])

    def test_attach_opens_the_newest_live_swarm_and_never_starts_one(self):
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary)
            self.runs(state, **{"angi-20261117-100000-1": {"session": "angi-20261117-100000-1"}, "angi-20261117-120000-3": {"session": "angi-20261117-120000-3"}})
            with patch("session.herdr", return_value={}), patch("session.configure"), patch("session.start_size_guard"), \
                    patch("session.role_config", return_value="{}"), patch("session.ensure_dispatcher") as dispatcher, \
                    patch("session.os.execvp") as execute:
                attach(state)
            execute.assert_called_once_with("herdr", ["herdr", "--session", "angi-20261117-120000-3"])
            self.assertEqual(dispatcher.call_args.args[0].name, "angi-20261117-120000-3")

    def test_attach_without_a_running_swarm_says_so(self):
        with tempfile.TemporaryDirectory() as temporary:
            with patch("session.herdr", side_effect=RuntimeError("no server")):
                with self.assertRaisesRegex(RuntimeError, "No Agent Angi swarm is running"):
                    attach(Path(temporary))


if __name__ == "__main__":
    unittest.main()
