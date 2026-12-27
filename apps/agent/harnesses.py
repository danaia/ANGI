"""Launch Pi and Hermes with the active ANGI provider and saved role models."""
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

from models import ALL_ROLES, active, atomic_write, selections

LABELS = {"opencode": "OpenCode", "pi": "Pi", "hermes": "Hermes"}


def selected():
    name = os.environ.get("AGX_AGENT_HARNESS", "opencode")
    if name not in LABELS:
        raise ValueError("Choose OpenCode, Pi or Hermes.")
    return name


def executable(name):
    return shutil.which(name, path=os.pathsep.join((os.environ.get("PATH", ""),
                                                   str(Path.home() / ".local/bin"))))


def install_hermes_turn_state(directory, assets):
    plugin = directory / "plugins/herdr-agent-state"
    source = assets / "profiles/hermes-turn-state.py"
    shutil.copyfile(source, plugin / "angi_turn_state.py")
    entry = plugin / "__init__.py"
    wrapper = """
_register_herdr = register

def register(ctx):
    _register_herdr(ctx)
    from .angi_turn_state import register_turn_state
    register_turn_state(ctx)
"""
    code = entry.read_text()
    if wrapper not in code:
        entry.write_text(code + wrapper)


def local_settings():
    from lmstudio import ensure_ready
    from providers import lmstudio_config

    provider = lmstudio_config()
    models = provider.get("models", {})
    endpoint = provider.get("options", {}).get("baseURL")
    if not endpoint or not models:
        raise RuntimeError("Choose a model in the ANGI LM Studio settings.")
    ensure_ready()
    return models, next(iter(models)), {"baseUrl": endpoint, "api": "openai-completions",
                                       "apiKey": "lm-studio"}, {}


def openai_settings():
    from openai_auth import account_id, credential, read_store
    from providers import Providers

    entry = credential(read_store())
    oauth = entry["type"] == "oauth"
    key_command = shlex.join((sys.executable, str(Path(__file__).with_name("openai_auth.py").resolve()),
                              entry["type"]))
    providers = Providers()
    try:
        models, default = providers.openai_models()
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        raise RuntimeError("Could not load OpenAI models from ANGI AI providers. Try again.") from error
    finally:
        providers.close()
    if not models:
        raise RuntimeError("No OpenAI models are available. Check the connection in ANGI AI providers.")
    pi_config = {"apiKey": "!" + key_command,
                 "baseUrl": "https://chatgpt.com/backend-api" if oauth else "https://api.openai.com/v1",
                 "api": "openai-codex-responses" if oauth else "openai-responses"}
    hermes_config = {"base_url": "https://chatgpt.com/backend-api/codex" if oauth else pi_config["baseUrl"],
                     "api_mode": "codex_responses", "key_cmd": key_command}
    if oauth and (identifier := account_id(entry)):
        hermes_config["extra_headers"] = {"ChatGPT-Account-ID": identifier}
    return models, default if default in models else next(iter(models)), pi_config, hermes_config


def pi_model(identifier, model):
    result = {"id": identifier, "name": model.get("name", identifier)}
    limits = model.get("limit", {})
    for source, target in (("context", "contextWindow"), ("output", "maxTokens")):
        if limits.get(source, 0) > 0:
            result[target] = limits[source]
    return result


def prepare(name, directory, *, chat=False, herdr=False):
    from session import ASSETS

    binary = executable(name)
    if not binary:
        raise RuntimeError(f"{LABELS[name]} is not installed for this ANGI account.")
    service = active()
    if service == "openai":
        models, fallback, pi_config, hermes_config = openai_settings()
    elif service == "lmstudio":
        models, fallback, pi_config, hermes_config = local_settings()
    else:
        raise RuntimeError(f"Choose OpenAI or LM Studio in ANGI AI providers to use {LABELS[name]}.")
    choices = selections(service)
    role_models = {role: identifier if (identifier := choices.get(role, "").partition("/")[2]) in models
                   else fallback for role in ALL_ROLES}
    if name == "pi":
        atomic_write(directory / "models.json", {"providers": {"angi": {
            **pi_config, "models": [pi_model(identifier, model) for identifier, model in models.items()],
        }}})
        extensions = directory / "extensions"
        extensions.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ASSETS / "profiles/pi-web.mjs", extensions / "angi-web.js")
        env = {"PI_CODING_AGENT_DIR": str(directory), "PI_OFFLINE": "1"}
    else:
        config = {"model": {"default": fallback, "provider": "custom"}}
        if hermes_config:
            config["model"]["provider"] = "custom:angi-openai"
            config["providers"] = {"angi-openai": hermes_config}
        else:
            config["model"]["base_url"] = pi_config["baseUrl"]
        if chat:
            config["platform_toolsets"] = {"cli": []}
            config["security"] = {"tirith_enabled": False}
        # Herdr appends its plugin entry as block YAML. Each value can use YAML's
        # flow syntax, while the top-level mapping has to stay open to new keys.
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=directory, delete=False) as config_file:
            for key, value in config.items():
                config_file.write(f"{key}: {json.dumps(value)}\n")
        os.replace(config_file.name, directory / "config.yaml")
        env = {"HERMES_HOME": str(directory), "HERMES_CONFIG_BACKEND": "file"}
    env["PATH"] = os.pathsep.join((str(Path(binary).parent), os.environ.get("PATH", "")))
    env["AGX_HARNESS_PROVIDER"] = service
    if herdr:
        if name == "pi":
            extensions = directory / "extensions"
            extensions.mkdir(exist_ok=True)
            shutil.copyfile(ASSETS / "profiles/pi-lookup-guard.mjs", extensions / "angi-lookup-guard.js")
            shutil.copyfile(ASSETS / "profiles/pi-workflow-checkpoint.mjs", extensions / "angi-workflow-checkpoint.js")
        process = subprocess.run(["herdr", "integration", "install", name], env={**os.environ, **env},
                                 capture_output=True, text=True, timeout=10)
        if process.returncode:
            raise RuntimeError(process.stderr.strip() or f"Could not install the Herdr integration for {LABELS[name]}.")
        if name == "hermes":
            install_hermes_turn_state(directory, ASSETS)
    return env, role_models


def arguments(name, model, query=None, *, chat_id=None):
    if name == "pi":
        args = ["--model", f"angi/{model}", "--thinking", "off"]
        if chat_id:
            args += ["--print", "--no-builtin-tools", "--no-extensions", "-e", "/usr/share/agx/agent/profiles/pi-web.mjs", "--no-mcp", "--no-context-files",
                     "--session-id", chat_id]
        return [*args, "--continue"] if query is None else [*args, "--", query]
    args = ["chat", "--model", model, "--reasoning", "none"]
    if query is None:
        return [*args, "--continue"]
    if chat_id:
        args += ["--quiet", "--oneshot", "--ignore-rules",
                 "--continue", chat_id, "--create-if-missing"]
    else:
        args.append("--cli")
    return [*args, "--query", query]


def run_chat(name, directory, chat_id, query, timeout):
    env, models = prepare(name, directory, chat=True)
    result = subprocess.run([name, *arguments(name, models["os"], query, chat_id=chat_id)],
                            cwd=directory, env={**os.environ, **env}, capture_output=True,
                            stdin=subprocess.DEVNULL, text=True, timeout=timeout)
    if result.returncode or not result.stdout.strip():
        provider = "OpenAI" if env["AGX_HARNESS_PROVIDER"] == "openai" else "LM Studio"
        raise RuntimeError(f"{LABELS[name]} did not finish the reply. Check the {provider} connection in ANGI AI providers.")
    return result.stdout.strip()
