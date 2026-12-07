"""Desktop transcripts for Chat turns that use Pi or Hermes."""
import re
import subprocess
import time
import uuid

import graph_capture
from harnesses import LABELS, run_chat
from models import atomic_write
from scope import validate_project

IDENTIFIER = re.compile(r"alt-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}")


def turn(state, harness, message, folder, session_id, attachments, timeout):
    import history
    from pathlib import Path

    if attachments:
        return {"error": "Use OpenCode for Chat attachments."}
    if session_id and not IDENTIFIER.fullmatch(session_id):
        return {"error": "Start a new chat to switch harnesses."}
    session_id = session_id or f"alt-{uuid.uuid4()}"
    record = state / "alternate-chats" / f"{session_id}.json"
    previous = history.read_json(record)
    if (previous and previous.get("harness") != harness) or (state / "history-removed" / f"{session_id}.json").exists():
        return {"error": "This chat is no longer available in the selected harness."}
    try:
        selected = validate_project(folder or str(Path.home().resolve()), allow_home=True)
        reply = run_chat(harness, state / "chat-harnesses" / harness, session_id.removeprefix("alt-"),
                         "You are Agent Angi. Answer directly and concisely.\n\n" + message, timeout)
    except subprocess.TimeoutExpired:
        return {"error": f"{LABELS[harness]} took too long to answer. Try again."}
    except (OSError, RuntimeError, ValueError) as error:
        return {"error": str(error)}
    messages = [*previous.get("messages", []), {"mine": True, "text": message}, {"mine": False, "text": reply}]
    atomic_write(record, {
        "id": session_id, "mode": "chat", "folder": folder or "", "harness": harness, "messages": messages,
        "title": previous.get("title") or history.title_from_prompt(message), "updated": time.time_ns() // 1_000_000,
    })
    graph_capture.chat_turn(state, session_id, message, reply, str(selected))
    return {"text": reply, "session_id": session_id}
