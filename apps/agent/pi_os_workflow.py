"""Select current source anchors and the OS verification workflow for Pi Dev."""
import re


SOURCE_MAP = (
    (r"\b(header|taskbar|top bar|memory badge|memory indicator|clock|session menu)\b", (
        ("crates/agx-gui/ui/header-controls.slint", "header controls and pointer events"),
        ("crates/agx-gui/ui/app.slint", "AppWindow callbacks"),
        ("crates/agx-gui/src/runtime.rs", "Rust callback registration"),
    )),
    (r"\b(terminal|btop|shell|pty)\b", (
        ("crates/agx-gui/src/terminal/mod.rs", "terminal launch and tabs"),
        ("crates/agx-gui/src/terminal/session.rs", "PTY creation and lifecycle"),
        ("crates/agx-gui/src/terminal/windows.rs", "per-window terminal state"),
    )),
    (r"\b(install|package|catalog|launcher|extension)\b", (
        ("apps/agent/apps.json", "installed application catalog"),
        ("crates/agx-gui/src/library/mod.rs", "desktop application install state"),
        ("apps/agent/releases.py", "guarded desktop deployment and rollback"),
    )),
)

BUILDER = """Pi Dev OS workflow. Start with the matching paths below and gather related evidence in one tool call. Make the smallest edit as soon as the path is confirmed. Use the source and SDK in place.
For desktop Rust or Slint, run `angi-build gui-check` before a release build. For a requested deployment, run the preflight and one focused `agent check test` synchronously, then check `angi-update status` and build and install once with `angi-update gui`. Confirm the running release after refresh. An operator-built ARM64 artifact needs the exact device source tree and the standard release guard. Capture the build exit code directly.
For work going to review, submit the focused test to the runner. Example for a terminal change: `agent check build --test-command '[\"angi-build\",\"gui-test\",\"terminal::\"]' -- angi-build gui-check`. Choose a filter for the affected behavior. The runner owns this handoff. End your turn while it checks, and identify any on-device interaction that still needs review."""

TESTER = """Pi Dev OS verification. The runner owns the submitted focused command and its logs. If you are called to diagnose a failure, read the recorded command, revision and first useful error, then report one concrete next step. If an interactive display or other evidence is pending, report what is missing once and end your turn. Do not search the source to fill a waiting turn or claim an interaction passed without evidence."""


def active(manifest):
    return manifest.get("harness") == "pi" and manifest.get("mode") == "os"


def prompt(root, brief):
    matches = dict(entry for pattern, paths in SOURCE_MAP if re.search(pattern, brief, re.I) for entry in paths)
    rows = [f"- {path} — {label}" for path, label in matches.items() if (root / path).is_file()]
    return BUILDER + ("\nCurrent checkout entry points:\n" + "\n".join(rows[:6]) if rows else "")
