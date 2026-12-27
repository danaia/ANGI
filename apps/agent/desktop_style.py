"""Apply Pebble Line overrides to the desktop that launched Agent Angi."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import stat

from models import atomic_write


# Keep these values aligned with agx-gui's appearance/theme_overrides.rs.
LIMITS = {
    "memory-badge-padding-left": 24,
    "memory-badge-padding-right": 24,
    "top-bar-opacity": 100,
}
COLORS = {"top-bar-light-color", "top-bar-dark-color"}
MAX_BYTES = 4096


def unique_object(pairs):
    values = {}
    for key, value in pairs:
        if key in values:
            raise ValueError(f"Duplicate Pebble Line key: {key}")
        values[key] = value
    return values


def parse(raw):
    if len(raw) > MAX_BYTES:
        raise ValueError("Pebble Line overrides exceed 4 KiB.")
    values = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    if not isinstance(values, dict):
        raise ValueError("Give a JSON object of Pebble Line overrides.")
    for key, value in values.items():
        if key not in LIMITS and key not in COLORS:
            raise ValueError(f"Unknown Pebble Line key: {key}")
        if value is None:
            continue
        if key in LIMITS:
            if type(value) is not int or not 0 <= value <= LIMITS[key]:
                raise ValueError(f"{key} must be an integer from 0 to {LIMITS[key]}.")
        elif not isinstance(value, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", value):
            raise ValueError(f"{key} must be a #RRGGBB color.")
    return values


def read(path):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        return {}
    with os.fdopen(fd, "rb") as source:
        if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
            raise ValueError("Pebble Line overrides must be a regular file.")
        return parse(source.read(MAX_BYTES + 1))


def run(args):
    parser = argparse.ArgumentParser(prog="agent desktop-style")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check", help="Validate and show the desktop profile's overrides.")
    edit = commands.add_parser("set", help="Apply a JSON object of overrides. Use null to reset a key.")
    edit.add_argument("overrides")
    options = parser.parse_args(args)
    base = Path(os.environ.get("AGX_DESKTOP_CONFIG_HOME", ""))
    if not base.is_absolute():
        parser.error("Launch this command with agent under the intended desktop profile.")
    path = base / "agx/pebble-overrides.json"
    try:
        if options.command == "set":
            patch = parse(options.overrides.encode())
            path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            with path.with_suffix(".lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                previous = read(path)
                values = {key: value for key, value in (previous | patch).items() if value is not None}
                if previous != values:
                    atomic_write(path, values)
        else:
            values = read(path)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps({"path": str(path), "overrides": values}, sort_keys=True))
