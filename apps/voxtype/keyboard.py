#!/usr/bin/python3
"""Apply the desktop's hold-to-record key to the installed Voxtype daemon."""

import fcntl
from pathlib import Path
import signal
import struct
import subprocess
import threading


# HID keyboard usage and its usual evdev key code. Voxtype listens for F24,
# leaving the chosen key's normal navigation action out of the focused app.
KEYS = {
    "insert": (0x70049, 110),
    "home": (0x7004A, 102),
    "page-up": (0x7004B, 104),
    "end": (0x7004D, 107),
    "page-down": (0x7004E, 109),
}
KEY_F24 = 194
GET_KEY = 0x80284504  # EVIOCGKEYCODE_V2
SET_KEY = 0x40284504  # EVIOCSKEYCODE_V2
KEYMAP_ENTRY = struct.Struct("=BBHI32s")


def preference():
    config = Path.home() / ".config/agx/voxtype-key.conf"
    try:
        key = config.read_text().strip()
    except (FileNotFoundError, UnicodeError):
        key = "home"
    return key if key in KEYS or key == "off" else "home"


def read_key(device, usage):
    entry = bytearray(KEYMAP_ENTRY.pack(0, 4, 0, 0, struct.pack("=I", usage)))
    fcntl.ioctl(device, GET_KEY, entry)
    return KEYMAP_ENTRY.unpack(entry)


def remap(device, usage, current, desired):
    with device.open("r+b", buffering=0) as keyboard:
        flags, size, index, key, scancode = read_key(keyboard, usage)
        if key == current:
            entry = KEYMAP_ENTRY.pack(flags, size, index, desired, scancode)
            fcntl.ioctl(keyboard, SET_KEY, entry)


def update_keyboards(devices, selected):
    for device, _ in devices:
        for name, (usage, code) in KEYS.items():
            if name == selected:
                before, after = code, KEY_F24
            else:
                before, after = KEY_F24, code
            try:
                remap(device, usage, before, after)
            except OSError:
                # Some receiver interfaces have no corresponding HID usage.
                continue


def keyboards():
    devices = set()
    for event in Path("/sys/class/input").glob("event*"):
        try:
            bus = (event / "device/id/bustype").read_text().strip()
            # A reconnected keyboard can reuse an event number.
            if bus in {"0003", "0005"}:
                node = Path("/dev/input") / event.name
                devices.add((node, node.stat().st_ino))
        except OSError:
            continue
    return devices


def main():
    stopped = threading.Event()
    for signum in (signal.SIGINT, signal.SIGTERM):
        signal.signal(signum, lambda *_: stopped.set())

    selected = preference()
    devices = keyboards()
    update_keyboards(devices, selected)
    daemon = None
    try:
        daemon = subprocess.Popen(["/usr/local/bin/voxtype", "--tray=false", "daemon"])
        while not stopped.wait(0.5):
            status = daemon.poll()
            if status is not None:
                return status
            new_key, new_devices = preference(), keyboards()
            if new_key != selected:
                update_keyboards(new_devices, new_key)
            else:
                update_keyboards(new_devices - devices, new_key)
            selected, devices = new_key, new_devices
    finally:
        update_keyboards(keyboards(), "off")
        if daemon is not None and daemon.poll() is None:
            daemon.terminate()
            try:
                daemon.wait(timeout=4)
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
