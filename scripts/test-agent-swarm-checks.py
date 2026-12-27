#!/usr/bin/env python3
"""Check that a browser failure prevents a verified report for a green native build."""
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
from types import SimpleNamespace
import tempfile
import time
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/agent"))
from messaging import database
from acceptance_plan import PLAN, read_plan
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

    def test_pi_os_runs_one_focused_test_and_saves_revision_bound_evidence(self):
        (self.run / "run.json").write_text('{"mode":"os","harness":"pi"}')
        (self.root / "verify.py").write_text("print('targeted test passed')")
        command = json.dumps([sys.executable, "verify.py"])
        self.assertEqual(self.command("builder", "build", ["--test-command", command]), 0)
        with patch("work_history.write_report", wraps=write_report) as report:
            tick(self.run, self.root)
            tick(self.run, self.root)
            report.assert_called_once()
        evidence = load(self.run / "report.json")["verification"]
        self.assertEqual(evidence["stage"], "focused_checks")
        self.assertEqual(len(list(self.run.glob("*-runner-test.log"))), 1)
        self.assertEqual(evidence["revision"], load(self.run / "runner-test.json")["revision"])
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT count(*) FROM mail WHERE recipient='tester'").fetchone()[0], 0)

    def test_pi_os_stale_build_does_not_start_the_focused_test(self):
        (self.run / "run.json").write_text('{"mode":"os","harness":"pi"}')
        command = json.dumps([sys.executable, "-c", "raise SystemExit(3)"])
        self.assertEqual(self.command("builder", "build", ["--test-command", command]), 0)
        (self.root / "src").write_text("new revision")
        tick(self.run, self.root)
        self.assertFalse((self.run / "report.json").exists())
        self.assertFalse((self.run / "runner-test.json").exists())

    def test_os_direct_review_uses_one_check_without_running_a_second_command(self):
        (self.run / "run.json").write_text('{"mode":"os","harness":"hermes"}')
        self.assertEqual(self.command("builder", "build", ["--review-only"]), 0)
        with patch("swarm_checks.run_check") as run_check:
            tick(self.run, self.root)
            tick(self.run, self.root)
            run_check.assert_not_called()
        build = load(self.run / "builder-build.json")
        report = load(self.run / "report.json")
        self.assertEqual(report["verification"]["logs"], [build["log"]])
        self.assertEqual(report["verification"]["revision"], build["revision"])
        self.assertIn("live behavior still needs its own evidence", report["summary"])

    def test_os_direct_review_rejects_stale_source_and_is_unavailable_to_projects(self):
        with self.assertRaisesRegex(ValueError, "Only the OS swarm builder"):
            self.command("builder", "build", ["--review-only"])
        (self.run / "run.json").write_text('{"mode":"os","harness":"opencode"}')
        self.assertEqual(self.command("builder", "build", ["--review-only"]), 0)
        (self.root / "src").write_text("new revision")
        tick(self.run, self.root)
        self.assertFalse((self.run / "report.json").exists())

    def build_preview(self):
        source = "from pathlib import Path; Path('dist').mkdir(exist_ok=True); Path('dist/index.html').write_text('Queue')"
        self.assertEqual(self.command("builder", "build", ["--preview", "dist", "--expect", "Queue"], source), 0)

    def test_project_check_timeout_records_failure_and_stops_children(self):
        marker = self.root / "survived"
        source = (
            "from pathlib import Path; import subprocess, sys, time; "
            "Path('started').touch(); "
            "subprocess.Popen([sys.executable, '-c', "
            "'import time; from pathlib import Path; time.sleep(.6); Path(\"survived\").touch()']); "
            "time.sleep(10)"
        )
        with patch("swarm_checks.PROJECT_CHECK_TIMEOUT", .4):
            self.assertEqual(self.command("builder", "build", source=source), 124)
        self.assertTrue((self.root / "started").exists())
        result = load(self.run / "builder-build.json")
        self.assertIn("timed out", result["error"])
        time.sleep(.4)
        self.assertFalse(marker.exists())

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
            with patch("work_history.write_report", wraps=write_report) as save, patch("agent_preview.request") as preview:
                (self.run / "preview-shown.json").write_text("{}")
                tick(self.run, self.root)
                tick(self.run, self.root)
                save.assert_called_once()
                preview.assert_called_once_with(self.root / "dist/index.html")
            browser.assert_called_once()
        summary = load(self.run / "report.json")["summary"]
        self.assertIn("Ready for human review.", summary)
        self.assertIn("Chromium passed", summary)

    def test_failed_build_retains_browser_requirement(self):
        self.build_preview()
        self.assertEqual(self.command("builder", "build", source="raise SystemExit(1)"), 1)
        with self.assertRaisesRegex(ValueError, "Pass --preview"):
            self.command("builder", "build")
        self.submit()
        tick(self.run, self.root)
        self.assertFalse((self.run / "report.json").exists())

    def test_browser_contract_rejects_a_changed_expectation(self):
        self.build_preview()
        with self.assertRaisesRegex(ValueError, "Keep this swarm's recorded browser"):
            self.command("builder", "build", ["--preview", "dist", "--expect", "Different"])
        self.assertIsNone(load(self.run / "builder-build.json").get("browser"))
        self.build_preview()
        self.assertEqual(load(self.run / "builder-build.json")["browser"]["expect"], ["Queue"])

    def test_repeated_native_failure_escalates_once_and_pass_resets_it(self):
        (self.root / "check.py").write_text("print('same assertion'); raise SystemExit(1)")
        command = "exec(open('check.py').read())"
        for version in ("first", "second", "third"):
            (self.root / "src").write_text(version)
            self.assertEqual(self.command("builder", "test", source=command), 1)
        with database(self.run) as connection:
            rows = connection.execute("SELECT recipient, body FROM mail").fetchall()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0][0], "orchestrator")
        self.assertIn("same assertion", rows[0][1])
        (self.root / "check.py").write_text("pass")
        self.assertEqual(self.command("builder", "test", source=command), 0)
        (self.root / "check.py").write_text("print('same assertion'); raise SystemExit(1)")
        self.assertEqual(self.command("builder", "test", source=command), 1)
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT delivered FROM mail").fetchall(), [(-1,)])
        self.assertEqual(self.command("builder", "test", source=command), 1)
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT delivered FROM mail ORDER BY id").fetchall(), [(-1,), (0,)])

    def test_browser_second_failure_replaces_the_pending_builder_notice(self):
        failure = {"status": "failed", "detail": "Missing Queue"}
        with patch("swarm_checks.browser_result", return_value=failure):
            self.build_preview()
            tick(self.run, self.root)
            tick(self.run, self.root)
            with database(self.run) as connection:
                self.assertEqual(connection.execute("SELECT recipient, delivered FROM mail").fetchall(),
                                 [("builder", 0)])
            self.build_preview()
            tick(self.run, self.root)
            self.build_preview()
            tick(self.run, self.root)
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT recipient, delivered FROM mail ORDER BY id").fetchall(),
                             [("builder", -1), ("orchestrator", 0)])

    def test_external_browser_pass_requires_both_viewports(self):
        self.build_preview()
        self.submit()
        verdict = {"status": "passed", "viewports": [{"viewport": [1536, 1024], "passed": True}]}
        with patch.dict(os.environ, {"AGX_SWARM_BROWSER_REVIEWER": "/reviewer"}):
            with patch("swarm_checks.subprocess.run", return_value=SimpleNamespace(stdout=json.dumps(verdict))) as reviewer:
                tick(self.run, self.root)
        request = json.loads(reviewer.call_args.kwargs["input"])
        self.assertEqual(request["build_id"], load(self.run / "builder-build.json")["id"])
        self.assertEqual(load(self.run / "browser-result.json")["status"], "unavailable")
        self.assertFalse((self.run / "report.json").exists())

    def test_local_webkit_retries_an_unavailable_browser_for_the_same_build(self):
        self.build_preview()
        self.submit()
        verdict = {"status": "passed", "engine": "ANGI Web (WebKit)"}
        with patch.dict(os.environ, {"AGX_SWARM_CHROMIUM": "", "AGX_SWARM_BROWSER_REVIEWER": ""}):
            with patch("web_smoke.available", return_value=False), patch("browser_smoke.chromium", return_value=None):
                tick(self.run, self.root)
            previous = load(self.run / "browser-result.json")
            self.assertEqual(previous["status"], "unavailable")
            with patch("web_smoke.available", return_value=True), patch("web_smoke.run", return_value=verdict) as review:
                tick(self.run, self.root)
                review.assert_called_once()
        result = load(self.run / "browser-result.json")
        self.assertEqual(result["id"], previous["id"])
        self.assertIn("ANGI Web (WebKit) passed", load(self.run / "report.json")["summary"])

    def plan(self, test="pass"):
        build = "from pathlib import Path; Path('dist').mkdir(exist_ok=True); Path('dist/index.html').write_text('Queue')"
        raw = {"build": [sys.executable, "-c", build], "test": [sys.executable, "-c", test],
               "preview": "dist", "expect": ["Queue"]}
        (self.root / PLAN).parent.mkdir()
        (self.root / PLAN).write_text(json.dumps(raw))
        (self.run / "run.json").write_text(json.dumps({"project": str(self.root), "acceptance": read_plan(self.root)}))
        return build

    def test_fixed_plan_verifies_without_tester_and_reuses_exact_browser_pass(self):
        build = self.plan()
        self.assertEqual(self.command("builder", "build", source=build), 0)
        with patch("swarm_checks.browser_result", return_value={"status": "passed"}) as browser:
            tick(self.run, self.root)
            self.assertIn("fixed acceptance plan passed", load(self.run / "report.json")["summary"])
            self.assertFalse((self.run / "verify.json").exists())
            self.assertFalse((self.run / "tester-test.json").exists())
            self.assertEqual(load(self.run / "runner-test.json")["exit"], 0)
            self.assertEqual(load(self.run / "runner-build.json")["exit"], 0)
            (self.root / "src").write_text("same output, different source revision")
            self.assertEqual(self.command("builder", "build", source=build), 0)
            tick(self.run, self.root)
            browser.assert_called_once()
        result = load(self.run / "browser-result.json")
        self.assertIn("reused_from", result)
        self.assertEqual(load(self.run / "report.json")["verification"]["revision"],
                         load(self.run / "builder-build.json")["revision"])

    def test_fixed_failure_is_sent_once_and_cannot_write_green_report(self):
        build = self.plan(test="raise SystemExit(1)")
        self.command("builder", "build", source=build)
        with patch("swarm_checks.browser_result", return_value={"status": "passed"}):
            tick(self.run, self.root)
            tick(self.run, self.root)
        self.assertFalse((self.run / "report.json").exists())
        self.assertEqual(load(self.run / "runner-test.json")["exit"], 1)
        with database(self.run) as connection:
            self.assertEqual(connection.execute("SELECT recipient FROM mail").fetchall(), [("builder",)])

    def test_fixed_plan_rejects_builder_overrides(self):
        build = self.plan()
        with self.assertRaisesRegex(ValueError, "acceptance plan"):
            self.command("builder", "build", source="pass")
        with self.assertRaisesRegex(ValueError, "acceptance plan"):
            self.command("builder", "build", ["--preview", "other"], source=build)

    def test_fixed_native_plan_does_not_require_a_browser(self):
        build = [sys.executable, "-c", "pass"]
        plan = {"build": build, "test": build, "preview": None, "expect": []}
        (self.run / "run.json").write_text(json.dumps({"project": str(self.root), "acceptance": plan}))
        self.command("builder", "build")
        with patch("swarm_checks.browser_result") as browser:
            tick(self.run, self.root)
            browser.assert_not_called()
        self.assertIsNone(load(self.run / "report.json")["verification"]["browser"])


if __name__ == "__main__":
    unittest.main()
