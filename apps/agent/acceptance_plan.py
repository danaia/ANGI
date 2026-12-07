"""Operator-declared acceptance commands for a project swarm."""
import json
from pathlib import Path

PLAN = Path(".angi/acceptance.json")


def read_plan(root):
    if root is None:
        return None
    path = root / PLAN
    if not path.exists():
        return None
    source = path.resolve(strict=True)
    if not source.is_relative_to(root) or not source.is_file():
        raise ValueError("The ANGI acceptance plan must be a file inside the project.")
    try:
        plan = json.loads(source.read_text())
        if not isinstance(plan, dict) or set(plan) - {"build", "test", "preview", "expect"}:
            raise ValueError("Use build, test, preview and expect fields.")
        for name in ("build", "test"):
            argv = plan.get(name)
            if not isinstance(argv, list) or not argv or not all(isinstance(arg, str) and "\0" not in arg for arg in argv) or not argv[0]:
                raise ValueError(f"{name} must be a nonempty array of command arguments.")
        preview = plan.get("preview")
        expect = plan.get("expect", [])
        if preview is not None and (not isinstance(preview, str) or not preview or "\0" in preview
                                    or Path(preview).is_absolute() or ".." in Path(preview).parts):
            raise ValueError("preview must be a relative path inside the project.")
        if not isinstance(expect, list) or not all(isinstance(text, str) and text.strip() for text in expect):
            raise ValueError("expect must be an array of nonempty strings.")
        if expect and preview is None:
            raise ValueError("expect requires preview.")
        return {**plan, "preview": preview, "expect": expect}
    except ValueError as error:
        raise ValueError(f"Invalid {PLAN}: {error}") from error
