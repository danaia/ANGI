"""Route desktop answers to the requesting OpenCode process."""
import fcntl
import json
import os
from pathlib import Path
import re

from messaging import ROLES
from models import atomic_write

QUESTION_ID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def desktop_available(state):
    try:
        with (state / ".desktop-questions.lock").open("rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return True
    except OSError:
        pass
    return False


def live_requests(run):
    for path in (run / "questions").glob("*.json"):
        if not QUESTION_ID.fullmatch(path.stem):
            continue
        try:
            value = json.loads(path.read_text())
            role = value["role"]
            if role not in ROLES or value["id"] != path.stem:
                continue
            if not isinstance(value["question"], str) or not isinstance(value["options"], list):
                continue
            if not all(isinstance(option, str) for option in value["options"]):
                continue
            pid = int(value["pid"])
            if pid < 2:
                continue
            proc = Path("/proc") / str(pid)
            if proc.stat().st_uid != os.getuid():
                continue
            argv = (proc / "cmdline").read_bytes().split(b"\0")
            if argv[0].rsplit(b"/", 1)[-1] != b"opencode" or f"angi-{role}".encode() not in argv:
                continue
            if b"AGX_SWARM_RUN=" + os.fsencode(run) not in (proc / "environ").read_bytes().split(b"\0"):
                continue
            yield path, value
        except (OSError, ValueError, KeyError, TypeError):
            continue


def pending(state):
    questions = []
    for folder in state.glob("angi-*/questions"):
        run = folder.parent
        for path, value in live_requests(run):
            try:
                if path.with_suffix(".reply.json").exists():
                    continue
                manifest = json.loads((run / "run.json").read_text())
                questions.append((path.stat().st_mtime_ns, run.name, path, {
                    "id": value["id"], "run": run.name, "role": value["role"].capitalize(),
                    "project": Path(manifest["project"]).name if manifest.get("project") else "ANGI workshop",
                    "question": value["question"], "options": value["options"],
                }))
            except (OSError, ValueError, KeyError, TypeError):
                continue
    return sorted(questions, key=lambda item: (item[0], item[2].name))


def request(state, args, answer=None):
    questions = pending(state)
    if not args:
        return questions[0][3] if questions else None
    if len(args) == 3 and args[0] == "answer":
        _, run, identifier = args
        for _, source, path, value in questions:
            if source == run and value["id"] == identifier:
                if answer is not None and (not isinstance(answer, str) or not answer.strip() or len(answer) > 1500):
                    raise ValueError("Enter an answer between 1 and 1500 characters.")
                reply = path.with_suffix(".reply.json")
                directory = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
                try:
                    fcntl.flock(directory, fcntl.LOCK_EX)
                    if not path.is_file() or reply.exists():
                        raise ValueError("This question is no longer pending.")
                    atomic_write(reply, {"answer": answer.strip() if answer is not None else None})
                finally:
                    os.close(directory)
                return {"done": True}
        raise ValueError("This question is no longer pending.")
    raise ValueError("Invalid swarm question command.")


def serve(state, stream):
    state.mkdir(mode=0o700, exist_ok=True)
    with (state / ".desktop-questions.lock").open("ab") as lock:
        # Multiple desktop clients can read questions. The lock signals availability to new swarms.
        fcntl.flock(lock, fcntl.LOCK_SH)
        for line in stream:
            try:
                action = json.loads(line)
                result = request(state, []) if action is None else request(
                    state, ["answer", action["run"], action["id"]], action["answer"])
            except (OSError, KeyError, TypeError, ValueError) as error:
                result = {"error": str(error)}
            print(json.dumps(result), flush=True)
