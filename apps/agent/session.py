"""Herdr session lifecycle and queued peer delivery."""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
from threading import Event, Thread
import time

from messaging import ROLES, current_run, database, enqueue
import graph_capture
import graph_recall
from models import active, active_selections
from scope import OS_SOURCE, scope_text, validate_project

SOURCE = OS_SOURCE
ASSETS = Path("/usr/share/agx/agent")


def herdr(session, *arguments, timeout=45):
    result = subprocess.run(["herdr", "--session", session, *arguments], capture_output=True, text=True, timeout=timeout)
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or result.stdout.strip())
    return json.loads(result.stdout)["result"]


def configure():
    config = Path(os.environ["HERDR_CONFIG_PATH"])
    config.parent.mkdir(parents=True, exist_ok=True)
    if not config.exists():
        config.write_text((ASSETS / "herdr.toml").read_text())
    # Herdr 0.9.5 hard-codes ~/.config/opencode for installation. Give only
    # that installer a private HOME pointing back to OpenCode's real XDG store.
    opencode_config = Path(os.environ["XDG_CONFIG_HOME"]).resolve() / "opencode"
    opencode_config.mkdir(parents=True, exist_ok=True)
    installer_home = Path(os.environ["TMPDIR"]) / "herdr-installer"
    (installer_home / ".config").mkdir(parents=True, exist_ok=True)
    link = installer_home / ".config/opencode"
    if not link.is_symlink():
        link.symlink_to(opencode_config, target_is_directory=True)
    result = subprocess.run(["herdr", "integration", "install", "opencode"], env={**os.environ, "HOME": str(installer_home)}, capture_output=True, text=True)
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or result.stdout.strip())
    install_skills()


def install_skills():
    """Copy the shipped skills into the account's OpenCode configuration."""
    for source in sorted((ASSETS / "skills").iterdir()):
        skill = Path(os.environ["XDG_CONFIG_HOME"]) / "opencode/skills" / source.name
        skill.mkdir(parents=True, exist_ok=True)
        (skill / "SKILL.md").write_text((source / "SKILL.md").read_text())


def start_server(name, run):
    try:
        herdr(name, "workspace", "list", timeout=3)
        return
    except (RuntimeError, subprocess.TimeoutExpired):
        pass
    with (run / "server.log").open("a") as log:
        subprocess.Popen(["herdr", "--session", name, "server"], stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
    for _ in range(100):
        try:
            herdr(name, "workspace", "list", timeout=2)
            return
        except (RuntimeError, subprocess.TimeoutExpired):
            time.sleep(.1)
    raise RuntimeError(f"Herdr did not start. Inspect {run / 'server.log'}")


def role_config(project=None, memory="", plan=None, *, opencode=True):
    """Agent profiles for a run: the operating system when project is None, else that project folder."""
    from os_workflow import INSTRUCTIONS
    from swarm_questions import desktop_available

    state = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "angi-swarm"
    desktop_questions = opencode and desktop_available(state)
    choices = active_selections()
    profiles = {}
    for role in ROLES:
        profiles[f"angi-{role}"] = {
            "description": f"ANGI {role}", "mode": "primary",
            "prompt": (ASSETS / f"profiles/{role}.md").read_text().replace(
                "ask_user", "ask_user" if desktop_questions else "question" if opencode else "agent report"
            ) + "\n" + scope_text(project)
            + ("\n\n" + memory if memory else ""),
            "permission": {"*": "allow", "task": "deny"},
        }
        if desktop_questions:
            profiles[f"angi-{role}"]["permission"]["question"] = "deny"
        if role in choices:
            profiles[f"angi-{role}"]["model"] = choices[role]
        if project is None:
            profiles[f"angi-{role}"]["prompt"] += "\n\n" + INSTRUCTIONS[role]
        if plan:
            instructions = {
                "orchestrator": "Dispatch the builder once and end your turn. The fixed acceptance plan owns verification.",
                "builder": f"Use the fixed command {shlex.join(['agent', 'check', 'build', '--', *plan['build']])}. "
                           "After a green build, end your turn. The runner executes acceptance and messages you on a concrete failure. "
                           "Skip the tester handoff described above.",
                "tester": "The runner owns fixed acceptance. Help diagnose the specific blocker that woke you, then end your turn.",
            }
            profiles[f"angi-{role}"]["prompt"] += "\n\nFixed acceptance plan. " + instructions[role]
    config = json.loads(opencode_config(profiles))
    if desktop_questions:
        config["plugin"].append((ASSETS / "profiles/swarm-question.js").as_uri())
    # Accounts used for the benchmark can already have this plugin under XDG.
    # Let that copy load automatically instead of running both hooks.
    installed = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "opencode/plugins/angi-builder-reasoning.js"
    if active() == "lmstudio":
        if not installed.is_file():
            config["plugin"].append((ASSETS / "profiles/builder-reasoning.js").as_uri())
        config["plugin"].append((ASSETS / "profiles/coordination-reasoning.js").as_uri())
    return json.dumps(config)


def opencode_config(profiles):
    """OpenCode configuration (JSON) for these agent profiles, with the active local provider if any."""
    from providers import apple_config, lmstudio_config
    config = {"agent": profiles, "share": "disabled", "autoupdate": False,
              "plugin": [(ASSETS / "profiles/compaction-memory.js").as_uri()]}
    service = active()
    if service:
        config["enabled_providers"] = [service]
    local = {"apple": apple_config, "lmstudio": lmstudio_config}.get(service)
    provider = local() if local else {}
    if provider:
        config["provider"] = {service: provider}
        if service == "apple":
            # Apple Intelligence servers refuse large requests: leaner agents, and a local guard that trims the rest.
            import applefit
            config["agent"] = {name: applefit.lean(profile) for name, profile in profiles.items()}
            fallback = applefit.default_model(config["agent"], provider)
            for profile in config["agent"].values():
                if fallback:
                    profile.setdefault("model", fallback)
            config["provider"] = {service: applefit.provider_config(provider)}
        elif service == "lmstudio" and provider.get("models"):
            available = ["lmstudio/" + key for key in provider["models"]]
            config["model"] = available[0]
            for profile in profiles.values():
                if profile.get("model") not in available:
                    profile["model"] = available[0]
    return json.dumps(config)


def start_size_guard():
    """Run the local request guard, only while Apple Intelligence is the active service and its server is configured.

    OpenAI and LM Studio runs never touch it; their provider settings and agent profiles are left as they are."""
    from providers import apple_config
    if active() == "apple" and apple_config():
        import applefit
        applefit.ensure()


def prepare_provider():
    """Verify an active LM Studio connection or start Apple's local request guard."""
    if active() == "lmstudio":
        import lmstudio
        lmstudio.ensure_ready()
    else:
        start_size_guard()


def launch(state, brief, project=None):
    from acceptance_plan import read_plan
    import harnesses

    if project is None:
        if not (SOURCE / "Cargo.toml").is_file():
            raise RuntimeError("Native source checkout is missing. Install the ANGI development SDK first.")
        workdir, label = SOURCE, "ANGI workshop"
    else:
        workdir = validate_project(project)
        label = f"Project: {workdir.name}"
    harness = harnesses.selected()
    plan = read_plan(workdir if project is not None else None)
    if harness == "opencode":
        prepare_provider()
    configure()
    name = "angi-" + time.strftime("%Y%m%d-%H%M%S") + f"-{os.getpid()}"
    run = state / name
    run.mkdir(mode=0o700)
    (run / "brief.txt").write_text(brief + "\n")
    memory = graph_recall.prompt_text(state, "os" if project is None else "project", brief, workdir if project is not None else None, shell=True)
    config = role_config(workdir if project is not None else None, memory, plan, opencode=harness == "opencode")
    if harness == "opencode":
        os.environ["OPENCODE_CONFIG_CONTENT"] = config
    else:
        env, models = harnesses.prepare(harness, run / harness, herdr=True)
        os.environ.update(env)
        profiles = json.loads(config)["agent"]
        if harness == "pi" and project is None:
            import pi_os_workflow

            profiles["angi-builder"]["prompt"] += pi_os_workflow.source_entries(workdir, brief)
        for role in ROLES:
            (run / f"{role}-profile.md").write_text(profiles[f"angi-{role}"]["prompt"])
    start_server(name, run)
    workspace = herdr(name, "workspace", "create", "--cwd", str(workdir), "--label", label, "--env", f"AGX_SWARM_RUN={run}", "--env", "AGX_SWARM_ROLE=orchestrator", "--env", "OPENCODE_CONFIG_CONTENT=" + config, "--no-focus")
    root = workspace["root_pane"]["pane_id"]
    # Split panes inherit the server environment, not their parent terminal's
    # overrides. Carry the run explicitly so every peer can address its mailbox.
    right = herdr(name, "pane", "split", root, "--direction", "right", "--ratio", "0.5", "--cwd", str(workdir), "--env", f"AGX_SWARM_RUN={run}", "--env", "AGX_SWARM_ROLE=builder", "--no-focus")["pane"]["pane_id"]
    bottom = herdr(name, "pane", "split", right, "--direction", "down", "--cwd", str(workdir), "--env", f"AGX_SWARM_RUN={run}", "--env", "AGX_SWARM_ROLE=tester", "--no-focus")["pane"]["pane_id"]
    launch_prompt = f"Read the user's build brief in {run / 'brief.txt'}. Dispatch the assignment and end your turn."
    manifest = {"session": name, "panes": dict(zip(ROLES, (root, right, bottom))), "brief": brief,
                "launch_prompt": launch_prompt, "mode": "os" if project is None else "project",
                "project": None if project is None else str(workdir), "defer_tester": True}
    if harness != "opencode":
        manifest.update(harness=harness, harness_models=models)
    if plan:
        manifest["acceptance"] = plan
    (run / "run.json").write_text(json.dumps(manifest, indent=2))
    graph_capture.run_started(state, name, manifest["mode"], brief, manifest["project"])
    from work_changes import begin
    begin(run, workdir)
    temporary = state / f"current.{os.getpid()}.new"
    temporary.write_text(name)
    temporary.replace(state / "current")
    # Save the run before starting agents, so startup/provider failures remain
    # visible and can be resumed without creating another set of processes.
    ensure_dispatcher(run)
    for role, pane in manifest["panes"].items():
        herdr(name, "pane", "rename", pane, role.title())
        if role == "tester":
            continue
        task = launch_prompt if role == "orchestrator" else "Wait for an assigned task. End this turn without sending readiness."
        print(f"Starting ANGI {role}…", flush=True)
        try:
            # OpenCode owns its startup submission; injecting terminal input
            # during its first paint can lose the brief on a cold Pi startup.
            start_for_run(run, manifest, role, pane, task)
        except (RuntimeError, subprocess.TimeoutExpired) as error:
            print(f"{role}: {error}", file=sys.stderr)
    herdr(name, "workspace", "focus", workspace["workspace"]["workspace_id"])
    os.execvp("herdr", ["herdr", "--session", name])


def start_role(name, role, pane, prompt):
    # Mini stays interactive without the full-screen renderer's terminal
    # handshake. Herdr's OpenCode integration reports its session state.
    herdr(name, "agent", "start", role, "--kind", "opencode", "--pane", pane, "--timeout", "60000",
          "--", "--mini", "--agent", f"angi-{role}", "--prompt", prompt, timeout=65)


def start_for_run(run, manifest, role, pane, prompt):
    from harnesses import arguments

    session = manifest["session"]
    harness = manifest.get("harness", "opencode")
    if harness == "opencode":
        return start_role(session, role, pane, prompt)
    profile = shlex.quote(str(run / (role + "-profile.md")))
    prompt = f"Read {profile} and follow that ANGI role for this session. {prompt}"
    args = arguments(harness, manifest["harness_models"][role], prompt)
    if harness == "pi" and manifest.get("mode") == "os":
        # Each OS swarm has a fresh Pi profile. The shipped role files are all
        # it needs; a trust dialog in the pane would block the launch prompt.
        args.insert(0, "--no-approve")
    return herdr(session, "agent", "start", role, "--kind", harness, "--pane", pane, "--timeout", "60000",
                "--", *args, timeout=65)


def selected(state):
    name = (state / "current").read_text().strip()
    if not name.startswith("angi-") or Path(name).name != name:
        raise RuntimeError("Invalid saved swarm.")
    return state / name


def resume(state):
    attach_run(selected(state))


def iterate(state, feedback):
    """Queue human review feedback for the current swarm's orchestrator."""
    run = current_run() if os.environ.get("AGX_SWARM_RUN") else selected(state)
    manifest = json.loads((run / "run.json").read_text())
    pane = manifest["panes"]["orchestrator"]
    live = herdr(manifest["session"], "agent", "list", timeout=3)
    if not any(agent["pane_id"] == pane for agent in live["agents"]):
        raise RuntimeError("The ANGI orchestrator is not running for this swarm.")
    identifier = enqueue(run, "user", "orchestrator", feedback)
    print(f"Queued review feedback {identifier} for the ANGI orchestrator in {run.name}.")


def chat_project_swarm(state, project=None):
    """Find the live project swarm targeted by desktop Chat."""
    try:
        current = selected(state)
    except FileNotFoundError:
        current = None
    candidates = [current] if current else []
    if project:
        candidates.extend(sorted((path.parent for path in state.glob("angi-*/run.json")
                                  if path.parent != current), reverse=True))
        project = str(Path(project).resolve())
    for run in candidates:
        try:
            manifest = json.loads((run / "run.json").read_text())
            folder = manifest.get("project")
            if not folder or manifest.get("solo") or (project and folder != project):
                continue
            pane = manifest["panes"]["orchestrator"]
            live = herdr(manifest["session"], "agent", "list", timeout=3)
        except (RuntimeError, OSError, ValueError, KeyError, subprocess.TimeoutExpired):
            continue
        if not any(agent["pane_id"] == pane for agent in live["agents"]):
            raise RuntimeError(f"The swarm for {Path(folder).name} has no active orchestrator.")
        return run, Path(folder).name
    return None


def live_runs(state):
    """Runs whose Herdr server is still up, newest first. Closing a terminal tab does not stop its swarm."""
    runs = []
    for manifest in state.glob("angi-*/run.json"):
        try:
            herdr(json.loads(manifest.read_text())["session"], "workspace", "list", timeout=3)
        except (RuntimeError, OSError, ValueError, KeyError, subprocess.TimeoutExpired):
            continue  # an OS run (no session), a stopped server, or an unreadable record
        runs.append(manifest.parent)
    # Run names start with a timestamp, so the name order is the start order.
    return sorted(runs, key=lambda run: run.name, reverse=True)


def attach(state):
    """Open Herdr on the newest swarm that is still running (the desktop's "Open Herdr" button)."""
    runs = live_runs(state)
    if not runs:
        raise RuntimeError("No Agent Angi swarm is running.")
    attach_run(runs[0])


def attach_run(run):
    configure()
    start_size_guard()
    manifest = json.loads((run / "run.json").read_text())
    # A resumed run keeps the scope it started with; runs from before project mode are OS runs.
    project = validate_project(manifest["project"]) if manifest.get("project") else None
    if manifest.get("harness", "opencode") == "opencode":
        os.environ["OPENCODE_CONFIG_CONTENT"] = role_config(project, plan=manifest.get("acceptance"))
    else:
        from harnesses import prepare
        env, _ = prepare(manifest["harness"], run / manifest["harness"], herdr=True)
        os.environ.update(env)
    name = manifest["session"]
    start_server(name, run)
    ensure_dispatcher(run)
    os.execvp("herdr", ["herdr", "--session", name])


def status():
    state = Path(os.environ["XDG_STATE_HOME"]) / "angi-swarm"
    run = selected(state)
    manifest = json.loads((run / "run.json").read_text())
    from swarm_checks import load, project, revision

    report = load(run / "report.json")
    browser = load(run / "browser-result.json")
    build = load(run / "builder-build.json")
    if report.get("verification") and report["verification"].get("revision") == build.get("revision") == revision(project(run)):
        outcome = "ready_for_review"
    elif build.get("preview_error") or browser.get("status") in {"failed", "unavailable", "stale"} or build.get("exit", 0) != 0 or (
            build.get("focused_test") and focused_test_failed(run, build)):
        outcome = "verification_blocked"
    else:
        outcome = "awaiting_verification"
    try:
        result = herdr(manifest["session"], "agent", "list", timeout=3)
        session_open = True
    except (RuntimeError, OSError, subprocess.TimeoutExpired):
        result = {"type": "agent_list", "agents": []}
        session_open = False
    print(json.dumps({**result, "harness": manifest.get("harness", "opencode"),
                      "run_status": outcome, "session_open": session_open}, indent=2))


def focused_test_failed(run, build):
    from swarm_checks import load

    test = load(run / "runner-test.json")
    return test.get("build_id") == build.get("id") and test.get("exit", 0) != 0


def ensure_dispatcher(run):
    # flock in dispatch is the authority; a resumed client can safely attempt
    # another worker without trusting a stale/reused PID.
    with (run / "delivery.log").open("a") as log:
        subprocess.Popen(["/usr/bin/python3", str(Path(__file__).with_name("main.py")), "_dispatch", str(run)], stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)


def dispatch(run):
    import fcntl
    from swarm_checks import watch
    lock = (run / "delivery.lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return
    manifest = json.loads((run / "run.json").read_text())
    stop = Event()
    Thread(target=watch, args=(run, stop), daemon=True).start()
    misses = 0
    try:
        while misses < 30:
            try:
                deliver_pending(run, manifest)
                misses = 0
            except (RuntimeError, OSError, subprocess.TimeoutExpired) as error:
                print(str(error), flush=True)
                misses += 1
            stop.wait(.5)
    finally:
        stop.set()


def deliver_pending(run, manifest):
    # Discover every role by its recorded pane. Never target the user's focus
    # or send text into a shell after its agent has exited. Also detects a
    # stopped server when there is no pending mail, so the worker can retire.
    name = manifest["session"]
    live = herdr(name, "agent", "list")
    agents = {item["pane_id"]: item for item in live["agents"]}
    with database(run) as connection:
        pending = connection.execute("SELECT id,sender,recipient,body FROM mail WHERE delivered=0 ORDER BY id").fetchall()
    if not pending:
        return
    from swarm_questions import live_requests

    waiting = {question["role"] for _, question in live_requests(run)}
    submitted = set()
    for identifier, sender, recipient, body in pending:
        if recipient in submitted or recipient in waiting:
            continue
        pane = manifest["panes"][recipient]
        record = agents.get(pane, {})
        heading = f"[ANGI message {identifier} from {sender}]"
        text = f"{heading} {body}"
        if recipient == "builder" and sender in ("orchestrator", "user") and body.startswith("[builder-low] "):
            text = f"[builder-low] {heading} {body.removeprefix('[builder-low] ')}"
        if recipient == "tester" and (manifest.get("defer_tester") or manifest.get("acceptance")) and not record:
            # Herdr encodes startup arguments for the shell. Read queued mail
            # by ID so multiline commands never enter those arguments.
            start_for_run(run, manifest, recipient, pane,
                          f"Read your assignment with agent inbox --message {identifier}. Then act on it.")
        elif record.get("state", record.get("agent_status")) in ("idle", "done"):
            herdr(name, "agent", "prompt", pane, text)
        else:
            continue
        with database(run) as connection:
            connection.execute("UPDATE mail SET delivered=1 WHERE id=?", (identifier,))
        submitted.add(recipient)
