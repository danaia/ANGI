"""Chat: one OpenCode agent with optional tools for a selected local folder."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from models import active_selections
from scope import chat_scope_text, validate_project
import graph_capture
import graph_recall
import session

AGENT = "angi-chat"
SKILL = "angi-chat"
MARKER = "chat-current"


def folder_skill():
    """Chat has no skill loader, so the folder-analysis guidance is added to the prompt when needed."""
    return (session.ASSETS / "skills/angi-folder-analysis/SKILL.md").read_text().split("---", 2)[2].strip()


def config(folder, memory="", analysis=False):
    """Include Angi's persona and remembered context in the prompt so they are available on every provider."""
    skill = (session.ASSETS / "skills" / SKILL / "SKILL.md").read_text().split("---", 2)[2].strip()
    prompt = (session.ASSETS / "profiles/chat.md").read_text().strip()
    from chat_files import TOOLS
    from chat_memory import TOOLS as MEMORY_TOOLS
    permission = {"*": "deny", **{f"angi_files_{name}": "allow" for name in TOOLS},
                  **{f"angi_memory_{name}": "allow" for name in MEMORY_TOOLS}}
    profile = {"description": "Angi, in conversation", "mode": "primary", "permission": permission,
               "prompt": "\n\n".join(part for part in (prompt, chat_scope_text(folder), skill, graph_recall.CHAT_HINT, memory, folder_skill() if analysis else "") if part)}
    # Chat is a single agent like an OS update, so it shares that role's model; none chosen means OpenCode's default.
    model = active_selections().get("os")
    if model:
        profile["model"] = model
    result = json.loads(session.opencode_config({AGENT: profile}))
    result["mcp"] = {"angi_files": {
        "type": "local",
        "command": ["/usr/bin/python3", str(Path(__file__).with_name("chat_files.py").resolve()), str(folder)],
    }, "angi_memory": {
        "type": "local",
        "command": ["/usr/bin/python3", str(Path(__file__).with_name("chat_memory.py").resolve())],
    }}
    return json.dumps(result)


def prepare(state, folder=None, message="", conversation=None, analysis=False):
    if folder is None:
        folder = str(Path.home().resolve())
    selected = validate_project(folder, allow_home=True)
    if str(selected) != folder:
        raise ValueError("The Chat folder has moved. Select it again.")
    session.prepare_provider()
    # Remembered context is chosen from what was just asked, before this exchange is itself remembered.
    memory = graph_recall.prompt_text(state, "chat", message, selected, ("conversation", conversation) if conversation else None)
    os.environ["OPENCODE_CONFIG_CONTENT"] = config(selected, memory, analysis)
    home = state / "chat"
    home.mkdir(mode=0o700, exist_ok=True)
    os.chdir(home)


def launch(state, brief):
    prepare(state, message=brief)
    run = state / ("angi-chat-" + time.strftime("%Y%m%d-%H%M%S") + f"-{os.getpid()}")
    run.mkdir(mode=0o700)
    (run / "run.json").write_text(json.dumps({"mode": "chat", "solo": True, "brief": brief}, indent=2))
    graph_capture.run_started(state, run.name, "chat", brief)
    marker = state / f"{MARKER}.{os.getpid()}.new"
    marker.write_text(run.name)
    marker.replace(state / MARKER)
    os.execvp("opencode", ["opencode", "--agent", AGENT, "--prompt", brief])


def resume(state):
    prepare(state)
    os.execvp("opencode", ["opencode", "--agent", AGENT, "--continue"])


def parse_reply(output):
    """Extract text, an error, and the session ID from OpenCode's JSON events."""
    text, error, session_id = [], None, None
    for line in output.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if not isinstance(event, dict):
            continue
        session_id = event.get("sessionID", session_id)
        if event.get("type") == "text":
            text.append(event.get("part", {}).get("text", ""))
        elif event.get("type") == "error":
            detail = event.get("error", {})
            error = (detail.get("data") or {}).get("message") or detail.get("message") or detail.get("name") or "Angi hit a problem."
    return "".join(text).strip(), error, session_id


ATTACH_DIR = "chat-attachments"
ATTACH_LIMIT = 8
ATTACH_BYTES = 20 * 1024 * 1024


def attachment_files(state, paths):
    """Resolve attachments the desktop staged; anything outside the staging folder is refused."""
    if len(paths) > ATTACH_LIMIT:
        raise ValueError(f"Attach at most {ATTACH_LIMIT} files to one message.")
    staging = (state / ATTACH_DIR).resolve()
    files = []
    for name in paths:
        path = Path(name).resolve()
        if path.parent != staging or not path.is_file():
            raise ValueError("An attachment is no longer available. Attach it again.")
        if path.stat().st_size > ATTACH_BYTES:
            raise ValueError("An attachment is larger than 20 MB.")
        files.append(str(path))
    return files


def turn(state, message, new=False, timeout=300, folder=None, session_id=None, attachments=()):
    """One chat exchange for the desktop's chat view: {"text": reply} or {"error": reason}.

    The desktop continues a particular conversation by ID. The CLI also accepts the legacy continuation flag.
    """
    # The desktop always passes its Project selection for previews, even when
    # empty. An explicitly selected Chat folder takes priority over that hint.
    if (desktop_project := os.environ.get("AGX_CHAT_PREVIEW_PROJECT")) is not None:
        from messaging import enqueue

        try:
            target = session.chat_project_swarm(state, folder or desktop_project)
            if target:
                run, name = target
                files = attachment_files(state, list(attachments))
                if files:
                    message += "\n\nAttached files:\n" + "\n".join(f"- {file}" for file in files)
                enqueue(run, "user", "orchestrator", message)
                return {"text": f"Queued your request for the current swarm on {name}."}
        except (OSError, RuntimeError, ValueError) as error:
            return {"error": str(error)}
    from harnesses import selected
    harness = selected()
    if harness != "opencode":
        from chat_alternate import turn as alternate
        return alternate(state, harness, message, folder, session_id, attachments, timeout)
    import history
    import sqlite3
    from agent_preview import show_chat_saves

    continuation = ["--session", session_id] if session_id else [] if new else ["--continue"]
    try:
        files = attachment_files(state, list(attachments))
    except (OSError, ValueError) as error:
        return {"error": str(error)}
    command = ["opencode", "run", "--agent", AGENT, "--format", "json", *continuation,
               *[part for file in files for part in ("--file", file)], "--", message]
    try:
        if session_id and not history.can_continue(state, session_id):
            return {"error": "This chat is no longer available."}
        prepare(state, folder, message, session_id, any(Path(f).name.startswith("folder-") for f in files))
    except (OSError, RuntimeError, ValueError, sqlite3.Error) as error:
        return {"error": str(error)}
    try:
        with tempfile.NamedTemporaryFile(mode="r", encoding="utf-8", prefix="angi-html-") as receipt:
            result = subprocess.run(command, capture_output=True, text=True, stdin=subprocess.DEVNULL,
                                    timeout=timeout, env={**os.environ, "AGX_CHAT_PREVIEW_QUEUE": receipt.name})
            show_chat_saves(receipt)
    except subprocess.TimeoutExpired:
        return {"error": "Angi took too long to answer. Try again."}
    except OSError:
        return {"error": "OpenCode is not available."}
    reply, error, returned_id = parse_reply(result.stdout)
    answer = {}
    if isinstance(returned_id, str) and history.CHAT_ID.fullmatch(returned_id):
        answer["session_id"] = returned_id
        history.remember_folder(state, returned_id, folder)
    if reply:
        graph_capture.chat_turn(state, answer.get("session_id") or session_id or "chat-" + time.strftime("%Y%m%d"), message, reply, folder)
        return {**answer, "text": reply}
    lines = result.stderr.strip().splitlines()
    return {**answer, "error": error or (lines[-1] if lines else "Angi did not answer. Check the model in Agent Angi's provider setup.")}


def newest(state):
    """True when the last run was a chat, not an OS update or a swarm."""
    chat = state / MARKER
    if not chat.exists():
        return False
    return all(not other.exists() or chat.stat().st_mtime >= other.stat().st_mtime for other in (state / "os-current", state / "current"))
