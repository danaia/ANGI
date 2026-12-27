"""Select current ANGI source entry points for the Pi Dev OS builder."""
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

def source_entries(root, brief):
    matches = dict(entry for pattern, paths in SOURCE_MAP if re.search(pattern, brief, re.I) for entry in paths)
    rows = [f"- {path} — {label}" for path, label in matches.items() if (root / path).is_file()]
    return "\n\nCurrent checkout entry points:\n" + "\n".join(rows[:6]) if rows else ""
