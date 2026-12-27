"""Resolve the ANGI OpenAI credential for harnesses that use their own clients."""
import base64
import fcntl
import json
import os
from pathlib import Path
import sys
import time
import urllib.parse
import urllib.request

from models import atomic_write

SIGN_IN = "Connect OpenAI in ANGI AI providers, then try again."
REFRESH_URL = "https://auth.openai.com/oauth/token"
# The existing ANGI browser sign-in is issued to OpenCode's Codex OAuth client.
CLIENT_ID = "app_EMoamEEZ73f0CkXaXp7hrann"


def auth_path():
    return Path(os.environ["XDG_DATA_HOME"]) / "opencode/auth.json"


def read_store():
    try:
        store = json.loads(auth_path().read_text())
        if isinstance(store, dict):
            return store
    except (OSError, ValueError):
        pass
    return {}


def credential(store, kind=None):
    entry = store.get("openai")
    if isinstance(entry, dict) and (kind is None or entry.get("type") == kind):
        if entry.get("type") == "api" and entry.get("key"):
            return entry
        if entry.get("type") == "oauth" and entry.get("refresh"):
            return entry
    raise RuntimeError(SIGN_IN)


def account_id(entry):
    if entry.get("accountId"):
        return entry["accountId"]
    try:
        payload = entry["access"].split(".")[1]
        claims = json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))
        return claims.get("https://api.openai.com/auth", {}).get("chatgpt_account_id", "")
    except (KeyError, IndexError, ValueError, AttributeError):
        return ""


def current_access(entry):
    return entry.get("access") if entry.get("expires", 0) > time.time() * 1000 else None


def refresh(entry):
    data = urllib.parse.urlencode({
        "grant_type": "refresh_token", "refresh_token": entry["refresh"], "client_id": CLIENT_ID,
    }).encode()
    request = urllib.request.Request(REFRESH_URL, data=data)
    with urllib.request.urlopen(request, timeout=8) as response:
        result = json.load(response)
    updated = {**entry, "access": result["access_token"],
               "refresh": result.get("refresh_token") or entry["refresh"],
               "expires": int(time.time() * 1000) + 1000 * result.get("expires_in", 3600)}
    if identifier := account_id({**updated, "accountId": ""}):
        updated["accountId"] = identifier
    return updated


def token(kind):
    entry = credential(read_store(), kind)
    if kind == "api":
        return entry["key"]
    if access := current_access(entry):
        return access
    # All alternate harnesses share a refresh lock and the same private store.
    # Re-read after the network call to avoid overwriting a new browser sign-in.
    lock_path = auth_path().with_suffix(".angi.lock")
    with lock_path.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        entry = credential(read_store(), kind)
        if access := current_access(entry):
            return access
        try:
            updated = refresh(entry)
        except (OSError, ValueError, KeyError):
            if access := current_access(credential(read_store(), kind)):
                return access
            raise RuntimeError("OpenAI sign-in could not be renewed. " + SIGN_IN) from None
        store = read_store()
        latest = credential(store, kind)
        if latest == entry:
            atomic_write(auth_path(), {**store, "openai": updated})
            return updated["access"]
        if access := current_access(latest):
            return access
        raise RuntimeError(SIGN_IN)


if __name__ == "__main__":
    try:
        print(token(sys.argv[1]))
    except (OSError, RuntimeError) as error:
        sys.exit(str(error))
