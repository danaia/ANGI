"""Native build/test evidence, browser jobs, and verified swarm reporting."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from threading import Event
import time

from messaging import current_run, enqueue
from models import atomic_write
from scope import OS_SOURCE, validate_project
from work_changes import GENERATED as WORK_GENERATED, candidates

GENERATED = WORK_GENERATED | {"dist", "build", "coverage", ".nuxt", ".next", ".output"}
WAIT = .25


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


def check(args):
    split = args.index("--") if "--" in args else len(args)
    options, command = args[:split], args[split + 1:]
    parser = argparse.ArgumentParser(prog="agent check")
    parser.add_argument("kind", choices=("build", "test"))
    parser.add_argument("--preview")
    parser.add_argument("--expect", action="append", default=[])
    parser.add_argument("--smoke")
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
    project_mode = load(run / "run.json").get("project") is not None
    if check.preview and not project_mode:
        raise ValueError("Browser previews belong to project swarms.")
    start = time.time_ns()
    before = revision(root)
    log = run / f"{start}-{role}-{check.kind}.log"
    with log.open("wb") as output:
        result = subprocess.run(command, cwd=root, stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT)
    finished = time.time_ns()
    record = {"id": str(start), "command": command, "exit": result.returncode, "log": log.name,
              "revision": revision(root), "finished_ns": finished, "wall_ms": (finished - start) // 1_000_000}
    record["unchanged"] = record["revision"] == before
    if role == "builder" and check.kind == "build" and project_mode:
        previous = load(run / "builder-build.json")
        record["requires_browser"] = bool(check.preview or previous.get("requires_browser") or previous.get("browser"))
        if result.returncode == 0:
            try:
                if spec := preview_spec(root, check, start):
                    record.update(browser=spec, requires_browser=True)
                elif record["requires_browser"]:
                    raise ValueError("This project declared a browser preview. Pass --preview again for the new build.")
            except (OSError, ValueError) as error:
                atomic_write(run / "builder-build.json", {**record, "requires_browser": True, "preview_error": str(error)})
                raise ValueError(f"Build succeeded but Chromium could not start: {error}") from error
    atomic_write(run / f"{role}-{check.kind}.json", record)
    with log.open("rb") as output:
        output.seek(max(0, log.stat().st_size - 2000))
        print(output.read().decode(errors="replace").strip())
    print(json.dumps({key: record[key] for key in ("exit", "log", "revision", "wall_ms")}))
    return result.returncode if result.returncode >= 0 else 128 - result.returncode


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
    log = run / f"{build['id']}-chromium.log"
    result = run_smoke(page, data["expect"], data.get("script"), log)
    if bundle_identity(page) != data["bundle"]:
        return {"status": "stale", "detail": "The preview changed during the browser check."}
    if log.is_file():
        result["log"] = log.name
    return result


def tick(run, root):
    build = load(run / "builder-build.json")
    if build.get("exit") != 0 or (build.get("requires_browser") and not build.get("browser")):
        return
    result = load(run / "browser-result.json")
    if build.get("browser") and result.get("id") != build["id"]:
        started = time.time_ns()
        result = {"id": build["id"], "started_ns": started, **browser_result(run, root, build),
                  "finished_ns": time.time_ns()}
        atomic_write(run / "browser-result.json", result)
        detail = result.get("detail") or "; ".join(
            f"{item['viewport'][0]}×{item['viewport'][1]}: {item['detail']}"
            for item in result.get("viewports", []) if item["detail"])
        if result["status"] != "passed":
            enqueue(run, "runner", "builder", f"Chromium verification {result['status']}. Browser observations: {detail}")
    request = load(run / "verify.json")
    if not request or request["revision"] != build["revision"]:
        return
    if load(run / "report.json").get("verification", {}).get("revision") == request["revision"]:
        return
    if build.get("browser") and (result.get("id") != build["id"] or result.get("status") != "passed"):
        return
    evidence = [load(run / f"tester-{kind}.json") for kind in ("test", "build")]
    if [item.get("log") for item in evidence] != request["logs"]:
        return
    if build["revision"] != revision(root):
        return
    if build.get("browser"):
        page = checked_path(root, build["browser"]["page"])
        if bundle_identity(page) != build["browser"]["bundle"]:
            detail = "The preview changed during the independent build. Run the builder check again against this output."
            atomic_write(run / "browser-result.json", {"id": build["id"], "status": "stale", "detail": detail})
            enqueue(run, "runner", "builder", detail)
            return
    from work_history import write_report
    browser = "Chromium passed at 1536×1024 and 390×844." if build.get("browser") else "No browser preview was declared."
    summary = f"{request['summary']}\n\nVerified build and tests: {', '.join(request['logs'])}. {browser}"
    write_report(run, summary, [str(root)], verification={
        "revision": request["revision"], "logs": request["logs"],
        "browser": result if build.get("browser") else None, "saved_ns": time.time_ns(),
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
