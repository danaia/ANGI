"""Escalate a Pi builder lookup loop and keep a bounded lesson in ANGI memory."""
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
    with database(run) as connection:
        # Give the orchestrator one automatic recovery per run. A second stall
        # still pauses the builder and remains visible in its pane for review.
        sent = connection.execute("SELECT 1 FROM mail WHERE sender='builder' AND recipient='orchestrator' AND body=?",
                                  (NOTICE,)).fetchone()
        if sent is None:
            insert_mail(connection, "builder", "orchestrator", NOTICE)
    if sent is None:
        remember(run)
    print("queued" if sent is None else "already-queued")


if __name__ == "__main__":
    main()
