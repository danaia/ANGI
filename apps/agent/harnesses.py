"""Launch Pi and Hermes against the same local ANGI provider as OpenCode."""
import os
from pathlib import Path
import shutil
import subprocess

from models import active, active_selections, atomic_write

LABELS = {"opencode": "OpenCode", "pi": "Pi", "hermes": "Hermes"}


def selected():
    name = os.environ.get("AGX_AGENT_HARNESS", "opencode")
    if name not in LABELS:
        raise ValueError("Choose OpenCode, Pi or Hermes.")
    return name


def executable(name):
    return shutil.which(name, path=os.pathsep.join((os.environ.get("PATH", ""),
                                                   str(Path.home() / ".local/bin"))))


def prepare(name, directory, *, chat=False, herdr=False):
    from providers import lmstudio_config
    from session import prepare_provider

    binary = executable(name)
    if not binary:
        raise RuntimeError(f"{LABELS[name]} is not installed for this ANGI account.")
    if active() != "lmstudio":
        raise RuntimeError(f"Select LM Studio in AI providers to use {LABELS[name]}.")
    prepare_provider()
    provider = lmstudio_config()
    models = list(provider.get("models", {}))
    endpoint = provider.get("options", {}).get("baseURL")
    if not endpoint or not models:
        raise RuntimeError("Choose a model in the ANGI LM Studio settings.")
    if name == "pi":
        atomic_write(directory / "models.json", {"providers": {"angi": {
            "baseUrl": endpoint, "api": "openai-completions", "apiKey": "lm-studio",
            "models": [{"id": model, "name": model} for model in models],
        }}})
        env = {"PI_CODING_AGENT_DIR": str(directory), "PI_OFFLINE": "1"}
    else:
        config = {"model": {
            "default": models[0], "provider": "custom", "base_url": endpoint,
        }}
        if chat:
            config["platform_toolsets"] = {"cli": []}
            config["security"] = {"tirith_enabled": False}
        atomic_write(directory / "config.yaml", config)
        env = {"HERMES_HOME": str(directory), "HERMES_CONFIG_BACKEND": "file"}
    env["PATH"] = os.pathsep.join((str(Path(binary).parent), os.environ.get("PATH", "")))
    if herdr:
        if name == "pi":
            (directory / "extensions").mkdir(exist_ok=True)
        process = subprocess.run(["herdr", "integration", "install", name], env={**os.environ, **env},
                                 capture_output=True, text=True, timeout=10)
        if process.returncode:
            raise RuntimeError(process.stderr.strip() or f"Could not install the Herdr integration for {LABELS[name]}.")
    choices = active_selections()
    return env, {role: value if (value := choices.get(role, "").removeprefix("lmstudio/")) in models else models[0]
                 for role in ("orchestrator", "builder", "tester", "os", "single")}


def arguments(name, model, query, *, chat_id=None):
    if name == "pi":
        args = ["--model", f"angi/{model}", "--thinking", "off"]
        if chat_id:
            args += ["--print", "--no-tools", "--no-extensions", "--no-mcp", "--no-context-files",
                     "--session-id", chat_id]
        return [*args, "--", query]
    args = ["chat", "--provider", "custom", "--model", model, "--reasoning", "none"]
    if chat_id:
        args += ["--quiet", "--oneshot", "--ignore-rules",
                 "--continue", chat_id, "--create-if-missing"]
    return [*args, "--query", query]


def run_chat(name, directory, chat_id, query, timeout):
    env, models = prepare(name, directory, chat=True)
    result = subprocess.run([name, *arguments(name, models["os"], query, chat_id=chat_id)],
                            cwd=directory, env={**os.environ, **env}, capture_output=True,
                            stdin=subprocess.DEVNULL, text=True, timeout=timeout)
    if result.returncode or not result.stdout.strip():
        raise RuntimeError(f"{LABELS[name]} did not finish the reply. Check its connection to LM Studio.")
    return result.stdout.strip()
