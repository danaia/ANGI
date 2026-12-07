"""Report full Hermes turns to the containing Herdr pane."""
import os
import subprocess
import time


def register_turn_state(ctx):
    pane = os.environ.get("HERDR_PANE_ID")
    if os.environ.get("HERDR_ENV") != "1" or not pane:
        return
    active = set()
    binary = os.environ.get("HERDR_BIN_PATH") or "herdr"

    def report(state):
        try:
            subprocess.run([binary, "pane", "report-agent", pane,
                            "--source", "angi:hermes-turn", "--agent", "hermes", "--state", state,
                            "--seq", str(time.time_ns())],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=1, check=False)
        except (OSError, subprocess.TimeoutExpired):
            pass

    def start(platform=None, turn_id=None, parent_session_id=None, **_):
        if platform == "cli" and turn_id and not parent_session_id:
            if not active:
                report("working")
            active.add(turn_id)

    def finish(turn_id=None, **_):
        if turn_id in active:
            active.remove(turn_id)
            if not active:
                report("idle")

    def reset(platform=None, **_):
        if platform == "cli":
            active.clear()
            report("idle")

    ctx.register_hook("pre_llm_call", start)
    ctx.register_hook("post_llm_call", finish)
    ctx.register_hook("on_session_reset", reset)
