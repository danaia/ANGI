"""Keep a session's latest OpenCode continuation checkpoint on its graph node."""
import json
import os
import re
import sqlite3
import sys
import time

from graph import clean, open_graph
from history import CHAT_ID, database, read_json
from messaging import current_run

SESSION_LIMIT = 1000
HANDOFF_LIMIT = 2150
HEADING = re.compile(r"^#{1,4}\s+(.+?)\s*$", re.MULTILINE)
SUMMARY_FIELDS = {
    "accomplished": "Progress", "progress": "Progress", "decisions": "Decisions",
    "discoveries": "Discoveries", "next steps": "Next steps", "blockers": "Blockers",
    "relevant files / directories": "Files", "relevant files": "Files",
}
USER_TEXT = """
    SELECT p.id, substr(json_extract(p.data,'$.text'),1,12000) AS text
    FROM message m JOIN part p ON p.session_id=m.session_id AND p.message_id=m.id
    WHERE m.session_id=? AND json_extract(m.data,'$.role')='user'
      AND json_extract(p.data,'$.type')='text'
      AND NOT COALESCE(json_extract(p.data,'$.synthetic'),0)
      AND NOT COALESCE(json_extract(p.data,'$.ignored'),0)
"""


def active_run():
    if os.environ.get("AGX_SWARM_RUN"):
        return current_run()
    return None


def anchors(db, session, run):
    first = db.execute(USER_TEXT + " ORDER BY m.time_created,m.id,p.id LIMIT 1", (session,)).fetchone()
    recent = db.execute(USER_TEXT + " ORDER BY m.time_created DESC,m.id DESC,p.id DESC LIMIT 5", (session,)).fetchall()
    brief = read_json(run / "run.json").get("brief") if run else None
    intent = clean(brief or (first["text"] if first else ""), 12000)
    if len(intent) > 780:
        intent = intent[:465].rstrip() + " … " + intent[-312:].lstrip()
    role = os.environ.get("AGX_SWARM_ROLE", "")
    assignment = ""
    if role in ("builder", "tester"):
        sender = "orchestrator" if role == "builder" else "builder"
        row = db.execute(USER_TEXT + """
            AND json_extract(p.data,'$.text') GLOB ?
            ORDER BY m.time_created DESC,m.id DESC,p.id LIMIT 1
        """, (session, f"[[]ANGI message * from {sender}]*")).fetchone()
        assignment = clean(row["text"], 350) if row else ""
    updates = [clean(row["text"], 260) for row in reversed(recent)
               if row["text"] and (not first or row["id"] != first["id"])]
    updates = list(dict.fromkeys(updates))[-3:]
    tasks = db.execute(
        "SELECT content,status FROM todo WHERE session_id=? AND status IN ('in_progress','pending') "
        "ORDER BY (status='in_progress') DESC,position LIMIT 5", (session,),
    ).fetchall()
    verification = read_json(run / "report.json").get("verification") if run else None
    checks = ""
    if isinstance(verification, dict) and isinstance(verification.get("revision"), str) and verification.get("logs"):
        checks = "Independent build and tests passed"
        browser = verification.get("browser")
        if isinstance(browser, dict) and browser.get("status") == "passed":
            checks += f" with desktop and mobile {clean(browser.get('engine', 'Chromium'), 50)} checks"
        checks += f" for revision {clean(verification['revision'][:12], 12)}."
    return {
        "intent": intent, "assignment": assignment, "updates": updates,
        "open_tasks": [clean(f"{row['status'].replace('_', ' ')} — {row['content']}", 150) for row in tasks],
        "checks": checks,
    }


def summary_fields(text):
    headings = list(HEADING.finditer(text))
    learned = {}
    for index, heading in enumerate(headings):
        label = SUMMARY_FIELDS.get(heading[1].strip(" :*").lower())
        if label:
            end = headings[index + 1].start() if index + 1 < len(headings) else len(text)
            learned[label] = clean(text[heading.end():end], 330)
    return learned or {"Progress": clean(text, 430)}


def render(facts, learned):
    lines = []
    if facts["intent"]:
        lines.append(f"Original request: {facts['intent']}")
    if facts["assignment"]:
        lines.append(f"Role assignment: {facts['assignment']}")
    updates = list(reversed(facts["updates"]))
    if updates:
        lines.append(f"Latest input: {updates[0]}")
    if facts["checks"]:
        lines.append(f"Recorded verification: {facts['checks']}")
    lines.extend(f"Prior summary, {key.lower()}: {learned[key]}" for key in
                 ("Next steps", "Blockers") if learned.get(key))
    lines.extend(f"Open task: {item}" for item in facts["open_tasks"][:2])
    lines.extend(f"Prior summary, {key.lower()}: {learned[key]}" for key in
                 ("Decisions", "Progress", "Files", "Discoveries") if learned.get(key))
    lines.extend(f"Earlier input: {item}" for item in updates[1:])
    lines.extend(f"Open task: {item}" for item in facts["open_tasks"][2:])
    selected = []
    remaining = HANDOFF_LIMIT
    for line in lines:
        if len(line) < remaining:
            selected.append(line)
            remaining -= len(line) + 1
    return "\n".join(selected)


def completed_summary(db, session, summary_id):
    message = db.execute("""
        SELECT id FROM message WHERE session_id=? AND (? IS NULL OR id=?)
          AND json_extract(data,'$.agent')='compaction'
          AND json_extract(data,'$.summary')=1
          AND json_extract(data,'$.time.completed') IS NOT NULL
          AND json_extract(data,'$.error') IS NULL
        ORDER BY id DESC LIMIT 1
    """, (session, summary_id, summary_id)).fetchone()
    if message is None:
        return None, ""
    parts = db.execute("""
        SELECT substr(json_extract(data,'$.text'),1,16000) FROM part
        WHERE session_id=? AND message_id=? AND json_extract(data,'$.type')='text'
          AND NOT COALESCE(json_extract(data,'$.ignored'),0)
        ORDER BY id LIMIT 12
    """, (session, message["id"])).fetchall()
    text = "\n".join(part[0] for part in parts if part[0]).strip()[:16000]
    return (message["id"], text) if text else (None, "")


def checkpoint(session, summary_id=None):
    if not CHAT_ID.fullmatch(session):
        raise ValueError("Invalid OpenCode session.")
    run = active_run()
    with database() as db:
        if db is None:
            return ""
        owner = db.execute("SELECT agent,parent_id FROM session WHERE id=?", (session,)).fetchone()
        if owner is None or owner["parent_id"] or not (owner["agent"] or "").startswith("angi-"):
            return ""
        facts = anchors(db, session, run)
        summary_id, summary = completed_summary(db, session, summary_id)
    with open_graph() as graph:
        if not graph.enabled():
            return ""
        kind = "work" if run and owner["agent"] != "angi-chat" else "conversation"
        key = run.name if kind == "work" else session
        if graph.db.execute("SELECT 1 FROM forgotten WHERE kind=? AND key=?", (kind, key)).fetchone():
            return ""
        previous = graph.db.execute(
            "SELECT summary_id, learned FROM compaction_checkpoints WHERE session=?", (session,),
        ).fetchone()
        learned = json.loads(previous["learned"]) if previous and summary_id == previous["summary_id"] else {}
        if summary_id:
            if previous is None or summary_id != previous["summary_id"]:
                learned = summary_fields(summary)
            if previous is None or summary_id > previous["summary_id"]:
                node = graph.find(kind, key) or graph.upsert(kind, key, facts["intent"] or "OpenCode session",
                                                            facts["intent"], "compaction")
                if node is None:
                    return ""
                graph.db.execute(
                    "INSERT INTO compaction_checkpoints(session,node,summary_id,learned,updated) VALUES(?,?,?,?,?) "
                    "ON CONFLICT(session) DO UPDATE SET summary_id=excluded.summary_id, learned=excluded.learned, updated=excluded.updated "
                    "WHERE excluded.summary_id > compaction_checkpoints.summary_id",
                    (session, node, summary_id, json.dumps(learned), time.time()),
                )
                graph.db.execute("DELETE FROM compaction_checkpoints WHERE session IN ("
                                 "SELECT session FROM compaction_checkpoints ORDER BY updated DESC,session DESC LIMIT -1 OFFSET ?)",
                                 (SESSION_LIMIT,))
        return render(facts, learned)


if __name__ == "__main__":
    try:
        data = json.load(sys.stdin)
        print(json.dumps(checkpoint(data["session"], data.get("summary_id"))))
    except (OSError, ValueError, RuntimeError, KeyError, sqlite3.Error) as error:
        print(f"ANGI could not load the continuation checkpoint ({type(error).__name__}).", file=sys.stderr)
        raise SystemExit(1)
