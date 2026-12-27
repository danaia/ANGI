"""Native build/test evidence, browser jobs, and verified swarm reporting."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import signal
import subprocess
from threading import Event
import time

from check_failures import observe
from messaging import current_run, enqueue
from models import atomic_write
import os_workflow
from scope import OS_SOURCE, validate_project
from work_changes import GENERATED as WORK_GENERATED, candidates

GENERATED = WORK_GENERATED | {"dist", "build", "coverage", ".nuxt", ".next", ".output"}
WAIT = .25
PROJECT_CHECK_TIMEOUT = 300
OS_FOCUSED_TEST_TIMEOUT = 900


def load(path):
    try:
        return json.loads(path.read_text())
    except FileNotFoundError:
        return {}


def project(run):
    folder = load(run / "run.json").get("project")
    return validate_project(folder) if folder else OS_SOURCE


def checked_path(root, value):
    path = (root / value).resolve(strict=True)
    if not path.is_relative_to(root):
        raise ValueError("The browser input must belong to this project.")
    return path


def revision(root):
    digest = hashlib.sha256()
    for name in candidates(root):
        path = root / name
        if any(part in GENERATED for part in Path(name).parts) or path.is_symlink():
            continue
        try:
            info = path.stat()
        except FileNotFoundError:
            continue
        if path.is_file():
            digest.update(f"{name}\0{info.st_size}:{info.st_mtime_ns}:{info.st_ctime_ns}\0".encode())
    return digest.hexdigest()


def bundle_identity(page):
    digest = hashlib.sha256()
    for folder, directories, files in os.walk(page.parent):
        directories[:] = sorted(name for name in directories if not name.startswith(".") and name not in GENERATED)
        for name in sorted(files):
            path = Path(folder) / name
            if not name.startswith(".") and not path.is_symlink() and path.is_file():
                with path.open("rb") as asset:
                    digest.update(os.fsencode(path.relative_to(page.parent)) + b"\0")
                    digest.update(hashlib.file_digest(asset, "sha256").digest())
    return digest.hexdigest()


def preview_spec(root, options, start):
    if options.preview:
        path = checked_path(root, options.preview)
        if path.is_dir():
            path = checked_path(root, str(path / "index.html"))
    else:
        path = next((root / directory / "index.html" for directory in ("dist", "build")
                     if (root / directory / "index.html").is_file()
                     and (root / directory / "index.html").stat().st_mtime_ns >= start), None)
        if path is None:
            return None
        path = checked_path(root, str(path))
    if not path.is_file() or path.suffix.lower() not in (".html", ".htm"):
        raise ValueError("The preview must be a built HTML file or a directory with index.html.")
    spec = {"page": str(path), "bundle": bundle_identity(path), "expect": options.expect}
    if options.smoke:
        spec["script"] = checked_path(root, options.smoke).read_text()
    return spec


def preview_contract(spec):
    return {"page": spec["page"], "expect": sorted(set(spec["expect"])), "script": spec.get("script")}


def check(args):
    split = args.index("--") if "--" in args else len(args)
    options, command = args[:split], args[split + 1:]
    parser = argparse.ArgumentParser(prog="agent check")
    parser.add_argument("kind", choices=("build", "test"))
    parser.add_argument("--preview")
    parser.add_argument("--expect", action="append", default=[])
    parser.add_argument("--smoke")
    parser.add_argument("--review-only", action="store_true",
                        help="Record an OS check for review without a second build or test.")
    parser.add_argument("--test-command", help="Run this JSON argument list after a successful OS build check.")
    check = parser.parse_args(options)
    if not command:
        raise ValueError("Give the project command after --.")
    role = os.environ.get("AGX_SWARM_ROLE")
    if role not in ("builder", "tester") or (role != "builder" and (check.preview or check.expect or check.smoke)):
        raise ValueError("Run checks from a builder or tester pane. Only the builder can declare a browser check.")
    if check.kind != "build" and (check.preview or check.expect or check.smoke):
        raise ValueError("Declare the browser preview on the build command.")
    if not check.preview and (check.expect or check.smoke):
        raise ValueError("Browser expectations require --preview.")
    run = current_run()
    root = project(run)
    manifest = load(run / "run.json")
    project_mode = manifest.get("project") is not None
    if check.preview and not project_mode:
        raise ValueError("Browser previews belong to project swarms.")
    if check.review_only or check.test_command is not None:
        if not os_workflow.active(manifest) or role != "builder" or check.kind != "build":
            raise ValueError("Only the OS swarm builder can submit a build check for direct review or a focused test.")
    if check.review_only and check.test_command is not None:
        raise ValueError("Choose direct review or a focused follow-up test.")
    test_command = None
    if check.test_command is not None:
        test_command = json.loads(check.test_command)
        if not isinstance(test_command, list) or not test_command or not all(
                isinstance(arg, str) and "\0" not in arg for arg in test_command) or not test_command[0].strip():
            raise ValueError("Give --test-command as a JSON array starting with an executable name.")
    plan = manifest.get("acceptance")
    if plan and role == "builder" and check.kind == "build":
        if command != plan["build"] or check.preview or check.expect or check.smoke:
            raise ValueError("Use the acceptance plan's build command without preview overrides.")
        check.preview, check.expect = plan["preview"], plan["expect"]
    record = run_check(run, root, role, check.kind, command,
                       timeout=PROJECT_CHECK_TIMEOUT if project_mode else None)
    start, code = int(record["id"]), record["exit"]
    if test_command is not None:
        record["focused_test"] = test_command
    if check.review_only:
        record["review_only"] = True
    if role == "builder" and check.kind == "build" and project_mode:
        previous = load(run / "builder-build.json")
        contract_path = run / "browser-contract.json"
        contract = load(contract_path)
        record["requires_browser"] = bool(check.preview or contract or previous.get("requires_browser") or previous.get("browser"))
        if code == 0:
            try:
                spec = preview_spec(root, check, start) if not plan or check.preview else None
                if spec:
                    declared = preview_contract(spec)
                    if contract and contract != declared:
                        raise ValueError("Keep this swarm's recorded browser page, expected text, and smoke script.")
                    if not contract:
                        atomic_write(contract_path, declared)
                    record.update(browser=spec, requires_browser=True)
                elif record["requires_browser"]:
                    raise ValueError("This project declared a browser preview. Pass --preview again for the new build.")
            except (OSError, ValueError) as error:
                atomic_write(run / "builder-build.json", {**record, "requires_browser": True, "preview_error": str(error)})
                if observe(run, "browser setup", start, failure=str(error), detail=str(error)):
                    raise ValueError(f"{error} The repeated failure was sent to the orchestrator. End this turn.") from error
                raise ValueError(f"Build succeeded but browser verification could not start: {error}") from error
            observe(run, "browser setup", start)
    atomic_write(run / f"{role}-{check.kind}.json", record)
    print(log_tail(run / record["log"]))
    print(json.dumps({key: record[key] for key in ("exit", "log", "revision", "wall_ms")}))
    if test_command is not None and record["unchanged"] and code == 0:
        print("Focused test queued for the runner. End this turn while it runs.")
    if check.review_only and record["unchanged"] and code == 0:
        print("Check recorded for review. Identify any live behavior still to verify, then end this turn.")
    if observe_native(run, f"{role} {check.kind}", record):
        print("The repeated failure was sent to the orchestrator. End this turn and wait for a decision.")
    return code if code >= 0 else 128 - code


def log_tail(log, limit=2000):
    with log.open("rb") as output:
        output.seek(max(0, log.stat().st_size - limit))
        return output.read().decode(errors="replace").strip()


def observe_native(run, phase, record, notify=None):
    attempt = int(record["id"])
    if record["exit"] == 0:
        return observe(run, phase, attempt)
    detail = " ".join(log_tail(run / record["log"], 700).split())
    return observe(run, phase, attempt,
                   failure=[record["command"], record["exit"], detail], notify=notify,
                   detail=f"{shlex.join(record['command'])} exited {record['exit']} on revision "
                          f"{record['revision'][:12]}. See {record['log']}. {detail}")


def run_check(run, root, role, kind, command, timeout=None):
    start = time.time_ns()
    before = revision(root)
    log = run / f"{start}-{role}-{kind}.log"
    error = ""
    with log.open("wb") as output:
        try:
            with subprocess.Popen(command, cwd=root, stdin=subprocess.DEVNULL, stdout=output,
                                  stderr=subprocess.STDOUT, start_new_session=timeout is not None) as child:
                try:
                    code = child.wait(timeout=timeout)
                except subprocess.TimeoutExpired:
                    try:
                        os.killpg(child.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    raise
        except (OSError, subprocess.TimeoutExpired) as failure:
            if timeout is None:
                raise
            error = f"Could not complete the {kind} command: {failure}"
            output.write((error + "\n").encode())
            code = 124 if isinstance(failure, subprocess.TimeoutExpired) else 127
    finished = time.time_ns()
    current = revision(root)
    return {"id": str(start), "command": command, "exit": code, "log": log.name, "revision": current,
            "unchanged": current == before, "finished_ns": finished, "error": error,
            "wall_ms": (finished - start) // 1_000_000}


def planned_evidence(run, root, build, plan, kinds=("test", "build"), timeout=None):
    timeout = PROJECT_CHECK_TIMEOUT if timeout is None else timeout
    current = build["revision"]
    if revision(root) != current:
        return None
    evidence = []
    for kind in kinds:
        path = run / f"runner-{kind}.json"
        record = load(path)
        if record.get("build_id") == build["id"] and record.get("stale"):
            return None
        reusable = (record.get("revision") == current and record.get("unchanged") and record.get("command") == plan[kind]
                    and (record.get("exit") == 0 or record.get("build_id") == build["id"]))
        if not reusable:
            record = run_check(run, root, "runner", kind, plan[kind], timeout=timeout)
            if record["revision"] != current or not record["unchanged"]:
                atomic_write(path, {**record, "build_id": build["id"], "stale": True})
                if load(run / "builder-build.json").get("id") == build["id"]:
                    enqueue(run, "runner", "builder",
                            f"Project files changed during the fixed {kind} check. "
                            f"See {record['log']} and record a fresh build for the current source.")
                return None
            atomic_write(path, {**record, "build_id": build["id"]})
        observe_native(run, f"fixed {kind}", record, notify="tester" if record["error"] else "builder")
        if record["exit"] != 0:
            return None
        evidence.append(record)
    return evidence


def verify(summary):
    if os.environ.get("AGX_SWARM_ROLE") != "tester":
        raise ValueError("Only the independent tester can submit verification.")
    if not summary.strip() or len(summary) > 8000:
        raise ValueError("Enter a verification summary between 1 and 8000 characters.")
    run = current_run()
    current = revision(project(run))
    evidence = [load(run / f"tester-{kind}.json") for kind in ("test", "build")]
    if not all(item.get("exit") == 0 and item["revision"] == current and item["unchanged"] for item in evidence):
        raise ValueError("Record successful independent test and build commands for this revision with agent check.")
    atomic_write(run / "verify.json", {"revision": current, "summary": summary, "logs": [item["log"] for item in evidence]})
    print("Verification queued for the ANGI runner.")


def browser_result(run, root, build):
    from browser_smoke import run as run_smoke

    data = build["browser"]
    page = checked_path(root, data["page"])
    if bundle_identity(page) != data["bundle"]:
        return {"status": "stale", "detail": "The preview changed after the recorded build."}
    log = run / f"{build['id']}-browser.log"
    reviewer = os.environ.get("AGX_SWARM_BROWSER_REVIEWER")
    if reviewer:
        try:
            response = subprocess.run(
                [reviewer], input=json.dumps({"build_id": build["id"], "run": str(run), **data}),
                capture_output=True, text=True, timeout=95, check=True,
            )
            result = json.loads(response.stdout)
            if result.get("status") not in ("passed", "failed", "unavailable", "stale"):
                raise ValueError("Invalid browser verdict.")
            if result.get("status") == "passed" and {tuple(item["viewport"]) for item in result.get("viewports", [])
                    if item.get("passed") is True} != {(1536, 1024), (390, 844)}:
                raise ValueError("The reviewer did not verify both viewports.")
        except (OSError, ValueError, TypeError, KeyError, AttributeError, subprocess.SubprocessError) as error:
            return {"status": "unavailable", "detail": f"Browser reviewer could not return a verdict ({type(error).__name__})."}
    else:
        result = run_smoke(page, data["expect"], data.get("script"), log)
    if bundle_identity(page) != data["bundle"]:
        return {"status": "stale", "detail": "The preview changed during the browser check."}
    if log.is_file():
        result["log"] = log.name
    return result


def tick(run, root):
    from browser_smoke import use_angi_web

    build = load(run / "builder-build.json")
    if build.get("exit") != 0 or (build.get("requires_browser") and not build.get("browser")):
        return
    manifest = load(run / "run.json")
    if os_workflow.active(manifest) and (build.get("review_only") or build.get("focused_test")):
        finish_os_check(run, root, build)
        return
    plan = manifest.get("acceptance")
    if plan and build.get("command") != plan["build"]:
        return
    result = load(run / "browser-result.json")
    spec = build.get("browser")
    reviewer = os.environ.get("AGX_SWARM_BROWSER_REVIEWER")
    backend = ["reviewer", reviewer] if reviewer else (
        ["webkit"] if use_angi_web() else ["chromium", os.environ.get("AGX_SWARM_CHROMIUM")])
    retry = result.get("status") == "unavailable" and result.get("backend") != backend
    if spec and (result.get("id") != build["id"] or retry):
        started = time.time_ns()
        identity = hashlib.sha256(json.dumps([spec, backend], sort_keys=True).encode()).hexdigest()
        cached = result.get("identity") == identity and result.get("status") == "passed"
        if cached:
            result = {**result, "reused_from": result.get("reused_from", result["id"]), "id": build["id"]}
        else:
            result = {"id": build["id"], "identity": identity, "backend": backend, "started_ns": started,
                      **browser_result(run, root, build), "finished_ns": time.time_ns()}
        if load(run / "builder-build.json").get("id") != build["id"]:
            return
        atomic_write(run / "browser-result.json", result)
        detail = result.get("detail") or "; ".join(
            f"{item['viewport'][0]}×{item['viewport'][1]}: {item['detail']}"
            for item in result.get("viewports", []) if item.get("detail"))
        if result["status"] == "failed":
            observe(run, "browser verification", started, failure=[preview_contract(spec), backend, detail],
                    detail=f"{result.get('engine', 'Chromium')} verification failed. Browser observations: {detail}",
                    notify="builder")
        elif result["status"] == "passed":
            observe(run, "browser verification", started)
        else:
            observe(run, "browser verification", started)
            recipient = "tester" if plan and result["status"] == "unavailable" else "builder"
            enqueue(run, "runner", recipient, f"{result.get('engine', 'Chromium')} verification {result['status']}. Browser observations: {detail}")
    if spec and (result.get("id") != build["id"] or result.get("status") != "passed"):
        return
    if load(run / "report.json").get("verification", {}).get("revision") == build["revision"]:
        return
    if plan:
        evidence = planned_evidence(run, root, build, plan)
        if evidence is None:
            return
        request = {"revision": build["revision"], "summary": "The project's fixed acceptance plan passed.",
                   "logs": [item["log"] for item in evidence]}
    else:
        request = load(run / "verify.json")
        if not request or request["revision"] != build["revision"]:
            return
        evidence = [load(run / f"tester-{kind}.json") for kind in ("test", "build")]
        if [item.get("log") for item in evidence] != request["logs"]:
            return
    if build["revision"] != revision(root):
        return
    page = None
    if spec:
        page = checked_path(root, spec["page"])
        if bundle_identity(page) != spec["bundle"]:
            detail = "The preview changed during the independent build. Run the builder check again against this output."
            atomic_write(run / "browser-result.json", {"id": build["id"], "status": "stale", "detail": detail})
            enqueue(run, "runner", "builder", detail)
            return
    if load(run / "builder-build.json").get("id") != build["id"]:
        return
    from work_history import write_report
    browser = (f"{result.get('engine', 'Chromium')} passed at 1536×1024 and 390×844."
               if spec else "No browser preview was declared.")
    summary = f"Ready for human review. {request['summary']}\n\nVerified build and tests: {', '.join(request['logs'])}. {browser}"
    write_report(run, summary, [str(root)], verification={
        "revision": request["revision"], "logs": request["logs"],
        "browser": result if spec else None, "preview": str(page) if page else None, "saved_ns": time.time_ns(),
    })


def finish_os_check(run, root, build):
    if not build.get("unchanged"):
        return
    report = load(run / "report.json").get("verification", {})
    if report.get("build_id") == build["id"]:
        return
    logs = [build["log"]]
    stage = "review_check"
    summary = "The submitted OS check passed."
    if build.get("focused_test"):
        evidence = planned_evidence(run, root, build, {"test": build["focused_test"]},
                                    kinds=("test",), timeout=OS_FOCUSED_TEST_TIMEOUT)
        if evidence is None:
            return
        logs.append(evidence[0]["log"])
        stage = "focused_checks"
        summary = "The OS build check and focused test passed."
    if build["revision"] != revision(root):
        return
    if load(run / "builder-build.json").get("id") != build["id"]:
        return
    from work_history import write_report

    summary += " This records the command result. Any deployment or live behavior still needs its own evidence."
    write_report(run, summary, [str(root)], verification={
        "revision": build["revision"], "build_id": build["id"], "logs": logs, "stage": stage,
        "saved_ns": time.time_ns(),
    })


def watch(run, stop: Event):
    try:
        root = project(run)
    except (OSError, ValueError) as error:
        print(str(error), flush=True)
        return
    while not stop.is_set():
        try:
            tick(run, root)
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
            print(str(error), flush=True)
        stop.wait(WAIT)
