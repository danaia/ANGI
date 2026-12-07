"""Escalate repeated check failures through the durable swarm mailbox."""
import hashlib
import json

from messaging import database, insert_mail


def observe(run, phase, attempt, *, failure=None, detail="", notify=None):
    """Record a check outcome once and escalate the second matching failure."""
    fingerprint = (
        hashlib.sha256(json.dumps(failure, sort_keys=True).encode()).hexdigest()
        if failure is not None else None
    )
    with database(run) as connection:
        connection.execute("""CREATE TABLE IF NOT EXISTS check_outcomes (
            phase TEXT PRIMARY KEY, attempt INTEGER NOT NULL, fingerprint TEXT, repeats INTEGER NOT NULL,
            mail_id INTEGER
        )""")
        connection.execute("BEGIN IMMEDIATE")
        last = connection.execute(
            "SELECT attempt, fingerprint, repeats, mail_id FROM check_outcomes WHERE phase=?", (phase,)
        ).fetchone()
        if last and attempt <= last[0]:
            return last[2] >= 2 and last[1] == fingerprint
        same = last and last[1] == fingerprint
        repeats = 0 if fingerprint is None else (last[2] + 1 if same else 1)
        mail_id = last[3] if last else None
        if mail_id and (not same or repeats == 2):
            connection.execute("UPDATE mail SET delivered=-1 WHERE id=? AND delivered=0", (mail_id,))
            mail_id = None
        if repeats == 1 and notify:
            mail_id = insert_mail(connection, "runner", notify, detail)
        if repeats == 2:
            mail_id = insert_mail(connection, "runner", "orchestrator",
                                  f"The same {phase} failure occurred twice. {detail} "
                                  "Decide one focused next action or surface the blocker for human review.")
        connection.execute(
            "INSERT OR REPLACE INTO check_outcomes VALUES (?, ?, ?, ?, ?)",
            (phase, attempt, fingerprint, repeats, mail_id),
        )
    return repeats >= 2
