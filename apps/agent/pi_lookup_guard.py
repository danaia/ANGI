"""Escalate Pi source inspection loops and keep a bounded lesson in ANGI memory."""
import os
import sys

from graph import open_graph
from graph_capture import safe
from messaging import current_run, database, insert_mail

NOTICE = ("Pi Dev paused the builder after seven source lookups returned the same evidence. "
          "Send one concrete next edit and a focused check, or surface the blocker for human review.")
LESSON = ("When source lookups return the same evidence, use the confirmed result to make one "
          "focused edit and run its check. If a decision is missing, surface it before searching again.")


@safe
def remember(run):
    with open_graph() as graph:
        if not graph.enabled():
            return
        work = graph.find("work", run.name)
        lesson = graph.upsert("note", "pi:repeated-source-lookup", "Pi Dev repeated source lookup", LESSON, "pi-guard")
        graph.link(work, lesson)
        graph.event(work, "The Pi Dev builder repeated source lookups after the same evidence was available.")


def main():
    run = current_run()
    role = os.environ.get("AGX_SWARM_ROLE", "builder")
    if role not in ("builder", "tester"):
        raise ValueError("Only development roles may escalate source inspection.")
    reason = sys.argv[1] if len(sys.argv) > 1 else "repeated"
    if role == "builder" and reason == "repeated":
        notice = NOTICE
    else:
        cause = "after repeated source lookups" if reason == "repeated" else "after 24 source inspections without an edit or check"
        notice = (f"Pi Dev paused the {role} {cause}. Send one focused next action "
                  "or surface the missing evidence for human review.")
    with database(run) as connection:
        # Give the orchestrator one automatic recovery per run. A second stall
        # still pauses the builder and remains visible in its pane for review.
        connection.execute("CREATE TABLE IF NOT EXISTS pi_lookup_escalations (role TEXT PRIMARY KEY)")
        sent = connection.execute("INSERT OR IGNORE INTO pi_lookup_escalations VALUES (?)", (role,)).rowcount == 0
        if not sent:
            insert_mail(connection, role, "orchestrator", notice)
    if not sent and reason == "repeated":
        remember(run)
    print("already-queued" if sent else "queued")


if __name__ == "__main__":
    main()
