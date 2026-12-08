#!/usr/bin/python3
"""Run Steam's ARM64 client in an authenticated XWayland window."""

import ctypes
import fcntl
import os
from pathlib import Path
import secrets
import signal
import subprocess
import tempfile
import time


BRIDGE = Path("/usr/libexec/angi-steam-xwayland")
XWAYLAND = BRIDGE / "usr"


def wait_for_display(server, display, number, authority):
    xlib = ctypes.CDLL("libX11.so.6")
    xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    previous = os.environ.get("XAUTHORITY")
    os.environ["XAUTHORITY"] = str(authority)
    try:
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("XWayland exited during startup.")
            if Path(f"/tmp/.X11-unix/X{number}").is_socket():
                handle = xlib.XOpenDisplay(display.encode())
                if handle:
                    xlib.XCloseDisplay(handle)
                    return
            time.sleep(0.05)
    finally:
        if previous is None:
            os.environ.pop("XAUTHORITY", None)
        else:
            os.environ["XAUTHORITY"] = previous
    raise RuntimeError("XWayland did not accept the authenticated connection.")


def stop(child, group=False):
    if child.poll() is None:
        if group:
            os.killpg(child.pid, signal.SIGTERM)
        else:
            child.terminate()
        try:
            child.wait(5)
        except subprocess.TimeoutExpired:
            if group:
                os.killpg(child.pid, signal.SIGKILL)
            else:
                child.kill()
            child.wait()


def run_steam(home, steam, runtime, log):
    xauth = runtime / "Xauthority"
    xauth.touch(mode=0o600)
    number = next((number for number in range(130, 150)
                   if not Path(f"/tmp/.X11-unix/X{number}").exists()
                   and not Path(f"/tmp/.X{number}-lock").exists()), None)
    if number is None:
        raise RuntimeError("There is no free XWayland display.")
    display = f":{number}"
    subprocess.run(["xauth", "-f", str(xauth), "add", display, ".", secrets.token_hex(16)],
                   check=True)
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"),
               XDG_CACHE_HOME=str(home / ".cache"), XDG_DATA_HOME=str(home / ".local/share"),
               DISPLAY=display, XAUTHORITY=str(xauth), PRESSURE_VESSEL_BWRAP="/opt/angi-steam/bwrap")
    x_env = dict(env, LD_LIBRARY_PATH=str(XWAYLAND / "lib/aarch64-linux-gnu"))
    # Desktop OpenGL avoids the corrupted frames seen with Glamor's GLES path on Orin.
    server = subprocess.Popen(
        [XWAYLAND / "bin/Xwayland", display, "-auth", xauth, "-nolisten", "tcp", "-noreset",
         "-geometry", "1280x760", "-decorate", "-glamor", "gl",
         "-fp", XWAYLAND / "share/fonts/X11/misc"], env=x_env, stdout=log, stderr=log)
    try:
        wait_for_display(server, display, number, xauth)
        rc = runtime / "twmrc"
        rc.write_text("RandomPlacement\nNoGrabServer\n")
        wm = subprocess.Popen([XWAYLAND / "bin/twm", "-f", rc], env=x_env,
                              stdout=log, stderr=log)
        try:
            child = subprocess.Popen(
                ["dbus-run-session", "--", steam / "pv-runtime/steam-runtime-steamrt/run",
                 "--", "/usr/bin/env", "-u", "VK_DRIVER_FILES", "-u", "VK_ICD_FILENAMES",
                 "-u", "__EGL_VENDOR_LIBRARY_FILENAMES", "-u", "__EGL_EXTERNAL_PLATFORM_CONFIG_FILENAMES",
                 "PRESSURE_VESSEL_GRAPHICS_PROVIDER=/run/host",
                 steam / "steam", "-cef-disable-gpu", "-nobootstrapupdate",
                 "-skipinitialbootstrap", "-noverifyfiles", "-norepairfiles"],
                cwd=steam.parent, env=env, stdout=log, stderr=log, start_new_session=True)
            try:
                while server.poll() is None and child.poll() is None:
                    time.sleep(0.2)
                return child.returncode or 0
            finally:
                stop(child, group=True)
        finally:
            stop(wm)
    finally:
        stop(server)


def main():
    if os.getuid() == 0 or not os.environ.get("WAYLAND_DISPLAY"):
        raise RuntimeError("Open Steam from your ANGI Full Desktop session.")
    runtime_dir = Path(os.environ["XDG_RUNTIME_DIR"])
    home = Path(f"/var/lib/agx-data/agx-opencode-users/{os.getuid()}/steam-beta")
    data = home / ".local/share/Steam"
    steam = data / "steamrtarm64"
    if not (steam / "steam").is_file():
        raise RuntimeError("Steam Beta is missing from this account.")
    with (runtime_dir / "angi-steam.lock").open("w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("Steam is already open in this desktop session.") from None
        links = home / ".steam"
        links.mkdir(mode=0o700, exist_ok=True)
        for name, target in (("steam", data), ("root", data), ("sdkarm64", data / "linuxarm64")):
            link = links / name
            if not link.is_symlink() and not link.exists():
                link.symlink_to(target)
        helper = steam / "steamwebhelper.sh"
        command = helper.read_text()
        if "--force-sandbox" not in command:
            updated = command.replace('steamwebhelper "$@"', 'steamwebhelper "$@" --force-sandbox', 1)
            if updated == command:
                raise RuntimeError("Steam's web helper changed and its sandbox could not be enabled.")
            helper.write_text(updated)
        with tempfile.TemporaryDirectory(prefix="angi-steam-", dir=runtime_dir) as runtime:
            with (home / "launcher.log").open("w") as log:
                return run_steam(home, steam, Path(runtime), log)


if __name__ == "__main__":
    try:
        signal.signal(signal.SIGTERM, lambda *_: signal.raise_signal(signal.SIGINT))
        raise SystemExit(main())
    except KeyboardInterrupt:
        raise SystemExit(130) from None
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Steam: {error}") from None
