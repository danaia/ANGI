"""Discover LM Studio models and check the relay before starting an agent."""
import http.client
import json
import time
import urllib.error
import urllib.request

from models import atomic_write
import tailnet


def ensure_ready():
    """Check the real OpenCode endpoint without sending a prompt or loading a model."""
    network = tailnet.state()
    if not network["ready"]:
        raise RuntimeError(f'{network["text"]} Check Tailscale in Settings → Preferences → Network, then retry.')
    if not tailnet.target():
        raise RuntimeError("Set the LM Studio address in AI providers and choose Test and connect.")

    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    endpoint = tailnet.RELAY + "/models"
    for attempt in range(2):
        try:
            with opener.open(endpoint, timeout=4) as response:
                payload = json.load(response)
            if isinstance(payload, dict) and isinstance(payload.get("data"), list):
                return
        except urllib.error.HTTPError as error:
            with error:
                if error.code in (401, 403):
                    raise RuntimeError("LM Studio requires authentication. Check its API access settings.") from error
        except (OSError, ValueError, http.client.HTTPException):
            pass
        if attempt == 0:
            time.sleep(1)
    raise RuntimeError("LM Studio did not return a model list. Check that its server is running, then choose Test and connect in AI providers.")


def discover():
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    origin = tailnet.RELAY.removesuffix("/v1")
    for path, parse in (("/api/v1/models", native_models),
                        ("/api/v0/models", legacy_models),
                        ("/v1/models", compatible_models)):
        try:
            with opener.open(origin + path, timeout=20) as response:
                payload = json.load(response)
        except urllib.error.HTTPError as error:
            with error:
                if error.code in (404, 405, 501):
                    continue
                if error.code in (401, 403):
                    raise ValueError("LM Studio requires authentication. Check the server's API access settings.") from error
                raise
        except ValueError:
            continue
        if isinstance(payload, dict):
            models = parse(payload)
            if models is not None:
                return dict(sorted(models.items(), key=lambda item: (item[1] != "loaded", item[0].casefold())))
    raise ValueError("LM Studio did not return a model catalog.")


def native_models(payload):
    records = payload.get("models")
    if not isinstance(records, list):
        return None
    models = {}
    for item in records:
        if not isinstance(item, dict) or item.get("type") not in ("llm", "vlm"):
            continue
        key = item.get("key")
        if not isinstance(key, str) or not key:
            continue
        instances = item.get("loaded_instances")
        if not isinstance(instances, list):
            models.setdefault(key, "unknown")
            continue
        models.setdefault(key, "available")
        for instance in instances:
            alias = instance.get("id") if isinstance(instance, dict) else None
            if isinstance(alias, str) and alias:
                models[key] = models[alias] = "loaded"
    return models


def legacy_models(payload):
    records = payload.get("data")
    if not isinstance(records, list) or any(
        not isinstance(item, dict) or "type" not in item for item in records
    ):
        return None
    states = {"loaded": "loaded", "not-loaded": "available"}
    return {item["id"]: states.get(str(item.get("state")), "unknown") for item in records
            if item.get("type") in ("llm", "vlm") and isinstance(item.get("id"), str) and item["id"]}


def compatible_models(payload):
    records = payload.get("data")
    if not isinstance(records, list):
        return None
    return {item["id"]: "unknown" for item in records
            if isinstance(item, dict) and isinstance(item.get("id"), str) and item["id"]
            and "embed" not in item["id"].lower()}


def connect(host, port, config_path):
    if not tailnet.state(target_host=host)["ready"]:
        raise ValueError("Sign in to Tailscale first.")
    previous = tailnet.target()
    if previous != (host, port):
        tailnet.set_target(host, port)
    try:
        try:
            states = discover()
        except (OSError, http.client.HTTPException) as error:
            raise ValueError(f"Could not reach LM Studio at {host}:{port} over Tailscale. Start its server and turn on Serve on local network, then check the address.") from error
        if not states:
            raise ValueError("LM Studio returned no chat models. Download a chat model in LM Studio and try again.")
        config = {"npm": "@ai-sdk/openai-compatible", "name": "LM Studio",
                  "options": {"baseURL": tailnet.RELAY},
                  "models": {key: {"name": key} for key in states}}
        atomic_write(config_path, {**config, "angi_model_states": states})
        return config
    except Exception:
        if previous != (host, port):
            if previous:
                tailnet.set_target(*previous)
            else:
                tailnet.TARGET.unlink(missing_ok=True)
        raise
