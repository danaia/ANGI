"""Tailscale state, sign-in and the LM Studio relay target (userspace mode; see apps/tailscale)."""
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

TAILSCALE = "/usr/bin/tailscale"
SOCKET = "/run/tailscale/tailscaled.sock"
# A loopback relay (agx-tailscale) carries this port to the LM Studio address chosen below.
RELAY = "http://127.0.0.1:1234/v1"
TARGET = Path("/var/lib/agx-data/tailscale/config/lmstudio-target")
STORAGE = Path("/run/tailscale/storage")
LOGIN = re.compile(r"https://login\.tailscale\.com/\S+")
# Preferences this device must always have. `tailscale up` resets any preference it is not given, so
# every `up` repeats them. Shields up is the one that matters: in userspace mode, incoming tailnet
# connections would otherwise reach this device's loopback services, such as the password-less VNC.
SAFE = ("--shields-up=true", "--accept-dns=false", "--accept-routes=false", "--hostname=agx")


def run(*arguments, timeout=15):
    return subprocess.run([TAILSCALE, "--socket", SOCKET, *arguments], capture_output=True, text=True, timeout=timeout)


def shielded():
    """True once incoming tailnet connections are blocked, re-applying the preference if it was lost."""
    try:
        if json.loads(run("debug", "prefs", timeout=8).stdout).get("ShieldsUp") is True:
            return True
        run("set", *SAFE, timeout=8)
        return json.loads(run("debug", "prefs", timeout=8).stdout).get("ShieldsUp") is True
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return False


def state(*, target_host=None):
    """What the settings panel shows: whether LM Studio can be reached, and whether sign-in is offered."""
    if not Path(TAILSCALE).exists():
        return {"backend": "Missing", "ready": False, "login": False, "text": "Tailscale is not installed on this device. Run scripts/deploy-tailscale.sh from the ANGI source."}
    try:
        data = json.loads(run("status", "--json", timeout=8).stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return {"backend": "Unavailable", "ready": False, "login": False, "text": "Tailscale is unavailable."}
    backend = data.get("BackendState")
    if backend == "Running":
        if not shielded():
            return {"backend": backend, "ready": False, "login": False, "text": "Tailscale could not be locked down against incoming connections, so ANGI will not use it."}
        node = data.get("Self") or {}
        name = (node.get("DNSName") or "").rstrip(".")
        if target_host and local_target(target_host, node, name):
            raise ValueError("This is ANGI’s own address. Enter the Tailscale address of the computer running LM Studio.")
        return {"backend": backend, "ready": True, "login": False, "text": f"Connected to Tailscale as {name or 'this device'}."}
    if backend == "NeedsMachineAuth":
        return {"backend": backend, "ready": False, "login": False,
                "text": "Waiting for a Tailscale administrator to approve this device."}
    pending = login_url(data) is not None
    if backend == "NeedsLogin" or pending:
        return {"backend": backend, "ready": False, "login": True, "pending": pending,
                "text": "Sign in to Tailscale so ANGI can reach LM Studio privately."}
    if backend == "Stopped":
        return {"backend": backend, "ready": False, "login": True, "text": "Tailscale is turned off. Turn it on to reach LM Studio."}
    if backend in ("Starting", "NoState"):
        return {"backend": backend, "ready": False, "login": True, "text": "Tailscale is starting…"}
    return {"backend": backend or "", "ready": False, "login": False, "text": "Tailscale status is unavailable."}


def local_target(host, node, name):
    hostname = host.lower().rstrip(".")
    try:
        if ipaddress.ip_address(hostname).is_loopback:
            return True
    except ValueError:
        pass
    dns = name.lower()
    aliases = {dns, dns.split(".")[0], "localhost", *(node.get("TailscaleIPs") or ())}
    if not dns and node.get("HostName"):
        aliases.add(node["HostName"].lower())
    return hostname in aliases


def login_url(status):
    url = status.get("AuthURL")
    return url if isinstance(url, str) and LOGIN.fullmatch(url) else None


def login():
    """Start sign-in as the desktop user. Returns the page to approve it on, or None if no sign-in is needed."""
    try:
        result = run("up", *SAFE, "--timeout=10s", timeout=25)
    except subprocess.TimeoutExpired:
        raise RuntimeError("Tailscale did not respond. Try again.")
    except OSError:
        raise RuntimeError("Tailscale is not installed on this device.")
    found = LOGIN.search(result.stdout + result.stderr)
    if found:
        return found.group(0)
    try:
        status = json.loads(run("status", "--json", timeout=8).stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        status = {}
    if auth := login_url(status):
        return auth
    if result.returncode and status.get("BackendState") not in ("Running", "NeedsMachineAuth"):
        raise RuntimeError("Tailscale could not open sign-in. Check your internet connection and try again.")
    return None


def target_path():
    """Use the state directory selected by the daemon, or the legacy data volume."""
    try:
        storage = STORAGE.read_text().strip()
    except OSError:
        return TARGET
    if storage in ("/var/lib/agx-tailscale", "/var/lib/agx-data/tailscale"):
        return Path(storage) / "config/lmstudio-target"
    return TARGET


def target():
    """The saved LM Studio host and port, or None."""
    try:
        host, port = target_path().read_text().split()
        return host, int(port)
    except (OSError, ValueError):
        return None


def set_target(host, port):
    """Replace the relay target atomically; the relay re-reads it for every connection."""
    path = target_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(prefix=".target.", dir=path.parent)
    try:
        with os.fdopen(descriptor, "w") as output:
            output.write(f"{host} {port}\n")
        os.chmod(temporary, 0o664)
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def settings(action):
    """Manage the same local Tailscale session from ANGI Settings."""
    result = {}
    if action == "login":
        url = login()
        if url:
            result["url"] = url
    elif action in {"down", "logout"}:
        operation = run(action)
        if operation.returncode:
            raise RuntimeError("Tailscale could not complete the request. Try again.")
    elif action != "status":
        raise ValueError("Unknown Tailscale action.")
    result.update(state())
    if result.get("url") or result.get("pending"):
        result["text"] = "Approve the sign-in in your browser."
    return result


if __name__ == "__main__":
    import sys

    try:
        if len(sys.argv) != 2:
            raise ValueError("Choose a Tailscale action.")
        print(json.dumps(settings(sys.argv[1])))
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
        print(json.dumps({"error": str(error)}))
