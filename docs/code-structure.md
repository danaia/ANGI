# Code structure and file-size review

Codex reads the repository's `AGENTS.md`; Claude is directed to the same instructions by `CLAUDE.md`. These rules apply to work in this repository, including IDE sessions.

## Review thresholds

Line counts are review signals, not architectural goals. Use roughly 500 lines to trigger an evaluation and roughly 750 lines to trigger segmentation when a file contains separable responsibilities. Library entry points should normally stay below 150 lines. Evaluate large executable entry points too: they should wire modules together rather than own UI state, rendering, and input handling.

Before extending a file at these thresholds, identify what it owns and which responsibilities can be moved behind a stable interface. A cohesive algorithm, generated file, protocol definition, or self-contained test fixture can justify a larger file. Record that reasoning in the change summary; do not split tightly coupled logic into arbitrary pieces just to reduce its line count. Generated/vendor/build outputs are not hand-refactoring targets.

Existing large files should be evaluated when touched, rather than forcing unrelated cleanup into every change. `python3 scripts/check-file-sizes.py` reports the current review backlog without failing a build merely because existing files are large.

## How to segment

1. Separate actual responsibilities: public models, parsing/validation, transport, application state, rendering, input dispatch, terminal/platform lifecycle, and background collection.
2. Keep `lib.rs` as a small public facade with explicit re-exports. Preserve existing public paths and signatures unless the task requests an API change.
3. Use child modules for related implementation that shares private state. Limit visibility to the parent or crate as needed; avoid widening the public API to make a move compile.
4. Import dependencies explicitly. Do not rely on a parent module's incidental private imports or introduce circular dependencies between modules.
5. Keep focused tests near their domain, or use a dedicated test module for cross-module behavior. Retain behavior assertions rather than replacing them with file-layout checks.
6. Separate refactoring from behavior changes. Preserve existing input, rendering, authentication, shutdown, and recovery behavior, including changes already present in the working tree.

## Current library boundaries

The Jetson build dispatches from `scripts/build.sh` to `scripts/build-yocto.sh`.
`yocto/meta-angi` owns the Jetson machine configuration, systemd integration,
and packaging for the shared Cargo workspaces. Its `agx-whisper` recipe builds
the local speech executable for `agx-agent`. Voice model downloads belong to
the desktop account. Existing boards use Buildroot.
Both image builders use `scripts/prepare-agent-harnesses.sh` to assemble the
pinned ARM64 Pi and Hermes runtimes for Jetson and Raspberry Pi.
See the [Jetson development guide](jetson-orin-nano-super.md).

`agx-core/src/graphics.rs` reads DRM inventory and optional Tegra telemetry.
`agx-cli/src/graphics.rs` formats that snapshot for the graphics subcommands.

| Crate | Responsibilities |
| --- | --- |
| `agx-core` | `models.rs` owns snapshots and counters; `parsers.rs` owns pure counter parsing; `sampler.rs` owns Linux collection; `vnc.rs` observes VNC TCP sockets and GUI resident memory without connecting or controlling services. |
| `agx-net` | `protocol.rs` owns wire models, `client.rs` owns socket requests, `ssid.rs` owns byte encoding and scan parsing, `credentials.rs` owns validation and PSK derivation, `service.rs` owns the network service, and `service/clock.rs` saves network-synchronized time to the hardware clock. `setup/` owns the USB-only first-boot listener, its board-specific DHCP subnet, HTTP transport and claim workflow. |
| `agx-gui` (standalone) | `graphics/detection.rs` discovers connected physical outputs at startup and rejects kernel-forced connections without monitor EDID. `graphics/pacing.rs` applies only benchmarked, device-specific GPU floors from the privileged KMS greeter; `graphics.rs` resolves automatic or explicit renderer selection before threads start. `graphics/kms_input.rs` batches consecutive LinuxKMS mouse motion for the next frame, preserves pointer ordering around discrete input, and forwards native scroll and physical Super keys to the current login or desktop window. `graphics/virtual_display.rs` owns the optional resizable VNC-only software platform and its event loop. `remote/` owns optional VNC access: `rfb.rs` is the pure wire protocol, `resize.rs` validates single-screen resize requests and encodes layout replies, `frame.rs` captured pixels and change detection, `input.rs` key/pointer translation into Slint events, `server.rs` shared state, listeners and client lifecycle, `server/session.rs` established sessions, framebuffer streaming and message dispatch, `server/tests.rs` live socket and request scheduling tests, `handoff.rs` passing the listener and viewers from the login screen to the desktop across the exec, `mod.rs` configuration, UI-thread capture and resize callbacks. `wm.rs` and `login.rs` retain their existing composition and authentication responsibilities. |
| `agx-security` | `protocol.rs` owns the wire models, `policy.rs` the per-link SSH policy and its persistence, `paths.rs` file locations, `links.rs` interface discovery, `identity.rs` the device's public keys, `fingerprint.rs` SHA-256 fingerprints and `client.rs` the socket client. The `agx-securityd` binary owns `server.rs` (control socket and authorization), `gate.rs` (per-interface SSH listeners and relay) and `peer.rs` (reading and pinning the connected computer's host key). `vnc.rs` edits the `AGX_GUI_VNC` line of `gui.env`. In the desktop, `security/suggest.rs` writes the "How to connect" sentences. The desktop's `security/` module mirrors its state into Settings and first-boot setup. |
| `agx-tui` | `app/mod.rs` owns state/navigation; `app/render.rs` owns chrome/composition; `app/screens.rs` owns built-in read-only screens; `runtime.rs` owns the event loop; `terminal.rs` owns terminal cleanup/signals and suspend/resume; `shell.rs` owns foreground process groups, shell/tmux launch and restoring terminal ownership/modes; `app/shell.rs` renders the Terminal launch screen; `worker.rs` owns sampling; `palette.rs` owns shared styling; `remote_access.rs` composes the shared VNC status panel on Network and Services. Feature screens retain their own modules. |

The desktop greeter uses `ui/login.slint` for sign-in and `ui/first-boot.slint` for first-run setup. `login/setup.rs` gates setup on the administrator account and completion marker and schedules Wi-Fi discovery until the picker has results. `network/wifi.rs` supplies the country picker from `network/iso3166.tab`, checks radio readiness, and ranks compatible hotspots by signal. Discovery runs off the UI thread, and the picker shows the selected network’s signal quality. `drivers/inventory.rs` supplies hardware and kernel driver inventory to both Settings and setup. `drivers/provision/mod.rs` prepares local drivers and reports readiness, `catalog.rs` verifies and selects online bundles, and `files.rs` validates and installs the payload. `scripts/build-driver-feed.py` packages those bundles and signs the catalog for a release kernel. `scripts/check-driver-feed.py` verifies the hosted catalog and every payload against the staged release. The x86 coldplug script loads kernel aliases before the network and desktop start. `graphics/provisioned.rs` probes the optional downloaded graphics libraries for the x86 bootstrap build. The greeter and desktop Settings share the Bluetooth page and socket client. The profile service records the completion marker when it creates an administrator, so the desktop, USB browser and TUI can all finish account setup.

Settings → Network renders in `ui/settings-network.slint`. The desktop
controller lives in `src/network/`. Its Wi-Fi client shares scan and connect
behavior with the greeter. Its Tailscale controls call `apps/agent/tailnet.py`,
which also serves the LM Studio provider. `apps/agent/network_vpn.py` reads
Linux tunnel interface state.

The shared Pi 4 and Pi 5 SD overlay supplies `usr/libexec/agx-grow-sd-root`. The boot
supervisor invokes it when present. It identifies the mounted MMC root,
extends the MBR partition into adjacent free space, then grows ext4 after
the kernel sees the new partition size. The desktop reads the parent card's
capacity separately from the root filesystem's reported capacity.

`buildroot/package/agx-tailscale` installs the pinned ARM64 tools and the
supervised userspace service. `apps/tailscale/run.sh` selects persistent
state and publishes the matching relay configuration location for
`connect.sh` and `apps/agent/tailnet.py`.

In the vendored LinuxKMS backend, `hwcursor.rs` owns cursor shape buffers and
fallback state. `hwcursor/atomic_plane.rs` discovers the DRM plane properties
and submits cursor-only commits on BCM2712. The desktop's KMS input hook
clamps the pointer hotspot and batches motion. `drmoutput/cursor_flip.rs`
can include queued cursor motion in the main framebuffer flip.

`drivers/retry.rs` connects the signed-in Drivers page to the administrator
control socket. `agx-init/src/driver_setup.rs` runs the fixed installer command
and owns its result. The supervisor excludes that child from orphan reaping
until the installer result is available.

The generic x86 image uses `buildroot/board/agx/uefi/wired-network` for
Ethernet DHCP discovery. `direct-ethernet` is its DHCP event hook for a direct
cable with no lease. `scripts/stage-x86-media-drivers.py` stages the standard
audio and USB Bluetooth driver bundles. The feed builder derives their
selectors from the compiled kernel modules. `scripts/x86_media_firmware.py`
lists the USB Bluetooth firmware those bundles carry; the Buildroot post-build
hook uses the same list for x86 images that include their drivers. `scripts/driver_release.py`
shares kernel identity calculation between the feed publisher and the
Buildroot post-build hook, which checks the image's feed configuration.
`scripts/stage-amd-graphics.py` stages the Renoir and Lucienne graphics
bundle. `scripts/stage-pi-drivers.py` stages optional USB Bluetooth firmware
for Raspberry Pi feeds without removing first-boot modules from the image.
`buildroot/board/agx/uefi/x86-hardware.fragment` holds the broad Intel and AMD
hardware coverage; `x86.fragment` keeps the desktop and graphics options.

The `x86-desktop` image includes its graphics, sound and Bluetooth drivers;
`uefi_image.py` checks that they are packed. On provisioned-graphics builds
(`x86-amd`), `post-build.sh` puts the WebKit software
Mesa libraries in a private browser directory. `browser/engine.rs` selects
that directory for the Web subprocess until the system GPU runtime is present.

The sign-in form and keyboard-accessible session selector live in
`agx-gui/ui/login.slint`. `agx-gui/src/graphics.rs` checks the available display,
Weston and seatd. `agx-gui/src/login.rs` carries the selected mode across
authentication and privilege drop. `agx-cli/src/start.rs` owns child launch,
console recovery and the existing TUI loop. The Wayland launcher manages Weston
and forwards its exit status to the CLI. Desktop refresh re-execs the current
shell, preserving the selected graphics session.

The GUI launcher uses `ui/launcher.slint` for search, tabs, grid navigation and result lists. `ui/launcher-tile.slint` renders individual Apps tiles and their actions. In Rust, `src/launcher.rs` owns the Apps, Commands, Settings, and Install tabs, search ranking, secondary commands and model updates; `src/launcher/apps.rs` loads and validates the index of desktop apps, command-line tools, and servers from `apps/agent/apps.json` (the same file the installer reads), `src/launcher/packages.rs` turns each install state into a row, groups the featured entries in Install and owns choosing, launching and removing an app through `Cmd::Package`, `src/launcher/user_apps.rs` lists the person's own apps from `~/.local/share/applications/*.desktop` and opens them through `Cmd::UserApp` without a shell, and `src/launcher/tests.rs` holds the search and row-state tests; `src/library/` owns installs: `mod.rs` is the shared live state (installed versions, jobs, outcomes) and the UI timer, `worker.rs` runs `angi-update app …` on a worker thread and publishes jobs and compatibility, and `tests.rs` checks the transitions including a real stand-in process. `ui/launcher.slint` owns the responsive overlay, keyboard navigation and scrolling; `ui/icons/apps/` contains its embedded vector icons. `main.rs` calls the launcher methods without owning their implementation.

Local Chat lives in `agx-gui/src/local_chat/`. `mod.rs` keeps the conversation and applies worker events to the window, `models.rs` finds GGUF files and estimates whether one fits in free memory, `server.rs` owns the llama.cpp process, and `stream.rs` is the HTTP client for streamed replies. `guide.rs` adds a short description of ANGI and the matching topics of the shared `apps/agent/skills/angi-os` manifest to each question; that skill is also installed for Agent Angi, and its `SKILL.md` says how to maintain it. `ui/local-chat.slint` owns the window and `ui/local-chat-mode.slint` its Chat and Action switch.

In Action mode, `acting.rs` asks the model for changes and `actions/` decides which are allowed: `mod.rs` holds the tools offered to the model and checks every value, `colors.rs` turns a named color into readable shades for both themes, `desktop.rs` reads and applies settings through the same paths as the Settings window, and `journal.rs` records what each change replaced in `~/.config/agx/local-chat-changes.json` before it is applied, so it can be undone. The model never runs commands or edits files, and the confirmation is worded by the code, not the model. A change it can't make is offered to Agent Angi: the button puts the request in the OS composer, unsent. `ui/visible-items.slint` lists the parts of the desktop that can be hidden. To offer another setting, add it to `tools()`, `one()` and `desktop.rs`, with a test, and try it on the real models. The server listens on a free loopback port, runs as the signed-in account, and stops when the window closes, after ten idle minutes, or when the desktop exits for any reason. Setup on the Nano is in [the Jetson guide](jetson-orin-nano-super.md#local-chat).

Desktop gestures live in `src/input.rs`, including keyboard routing, drag lifecycle and title-bar double-click recognition. `ui/header-controls.slint` owns top-bar pointer handling, and `ui/header-menu.slint` renders both top-bar and title-bar context menus. `src/app/header_menu.rs` supplies actions and routes selections to desktop commands. `wm/workspaces.rs` owns workspace growth, navigation and window transfers. `wm.rs` retains the desktop model, workspace membership and scene composition; `wm/startup.rs` owns the initial panel composition and windowed layout defaults; `wm/tiling.rs` owns split-tree algorithms, `wm/scene.rs` spatial queries and hit testing, `wm/windowed.rs` floating geometry, collapse/restore and layout transitions, and `wm/tests.rs` the model behavior suite. `wm.rs` remains on the review backlog for its existing composition/model role; desktop state and startup wiring now have the named boundaries documented below.

`src/key_bindings/pointer.rs` routes LinuxKMS, VNC and Wayland pointer input to the desktop's saved mouse bindings. Its Wayland window event filter forwards unhandled events to Slint for normal widget input and shortcut recording.

`buildroot/package/agx-wayland/angi-mouse.c` applies saved device preferences in
Weston's libinput backend when the account settings change and when devices
connect. Slint owns the preferences UI and saves the shared settings file.

`src/graphics/wayland_workspaces.rs` sends workspace changes over a private session socket. The Weston desktop shell's `buildroot/package/agx-wayland/angi-workspaces.c` owns native window membership and visibility. Weston retains the live window views, including their position and size, across switches.

`src/graphics.rs` selects the signed-in session backend from display availability,
the account preference, and the greeter's VNC handoff. The Wayland shell sends the
desktop bar heights and outer gap over the session socket at startup.
`wayland_workspaces.rs` marks the main Slint window opaque once winit maps it,
allowing Weston to cull the background underneath it.
`buildroot/package/agx-wayland/angi-panels.c` applies those insets to native
toplevel placement and tiling. The desktop surface and fullscreen clients use
the full output.

`src/graphics/native_tiles.rs` connects the Slint desktop to Weston's native
toplevels, maps window IDs to the shared scene, and saves app placement in
`native-tiles.json`. `src/wm/native.rs` inserts those windows into the existing
split tree and restores their floating bounds or tile size. The compositor's
`angi-tiles.c` tracks native window lifetime, focus, and shortcuts.
`angi-tile-geometry.c` applies slot geometry and clip regions to the live views,
including an interim scale while a client draws its resized buffer. A reader thread blocks on the
compositor socket and wakes the UI loop only when events arrive; window
snapshots and native-app shortcuts are no longer delayed by a polling timer.
A 500 ms timer handles shortcut registration and saving placements.

`ui/fullscreen-actions.slint` renders the top-edge controls for both ANGI panels and native Wayland windows. Weston's `buildroot/package/agx-wayland/angi-fullscreen.c` decides when to show the native control surface and positions it on the fullscreen window's output. The session socket carries control actions back to Weston.

The desktop calendar uses `ui/calendar.slint` for the resizable overlay, daily agenda, event editor, and time zone picker, `ui/calendar-grid.slint` for the responsive month grid, and `ui/calendar-schedule.slint` for the event date and time controls. `src/calendar.rs` coordinates view state, time zone lookup, and clock formatting. `src/calendar/events.rs` owns event validation and the stored event model, `src/calendar/picker.rs` builds the date and time options, and `src/calendar/holidays.rs` computes recurring U.S. federal holidays and observances. The top bar opens the overlay through `ui/header-controls.slint`.

Some feature/service files remain large and are candidates for later focused passes. This library refactor does not claim to have segmented the entire repository.

`scripts/trace-gui.py` owns workstation-side diagnostic collection, bounded log storage, SSH reconnection, and collector cleanup. It reads the Pi's existing logs and process state without changing GUI or system configuration.

`scripts/install-source.py` preflights the local build environment and runs the
board-selected build and verification stages. `scripts/flash-sd.sh` owns
removable-device identity, approval, locked writes, read-back and ejection.
`scripts/check-image.py` validates Pi build artifacts and delegates GPT and EFI
checks to `scripts/uefi_image.py`. The existing ISO assembler and provisioner
remain available for the Pi 4 release format.

`scripts/net_bootstrap.py` assembles a RAM-only bootstrap from local build output.
`scripts/net-install.py` owns the dedicated host link, temporary server and
strict SSH handoff. The RAM installer owns target disk inspection and the
approved write and read-back.

`scripts/sync-install-prompt.py` renders one website prompt template, target
profiles, and Pi first-boot guides from `docs/install-prompts/` and
`scripts/boards.json`. It reads available sessions from the Buildroot defconfigs
at the commit pinned in `website/source-commit.txt`. `website/install.js` uses
the generated profiles for the target, deployment method and included sessions.
Both website branches consume the same generated sources.

The Zero 2 W defconfig selects the GUI's `headless` feature and the existing
software VNC platform. Its board overlay owns the gadget address, Wi-Fi module
options and compressed swap script. The common data-volume startup invokes
the swap script on images that ship it. Image validation checks the board's
boot files and the shared desktop binary packed into the root filesystem.

`scripts/provision-sd.py` creates the private Pi and UEFI boot artifacts and their SSH trust
record from validated Buildroot output. `scripts/ssh_provisioning.py` owns
workstation identity selection and creation, plus offline SSH key installation
and verification for both SD and ISO provisioning.

`agx-init/src/boot_ssh.rs` verifies the Dropbear endpoint configured by the supervisor. The first-boot check works while the public SSH gate is closed.

`agx-init/src/device_events.rs` owns desktop device permissions and the kernel-to-libudev-zero input lifecycle relay. Its `bin/agx-display-devices.rs` entry point only starts that service. The existing supervised `agx-display-access` wrapper executes it when installed, retaining the permission-only fallback for older images. Device arrival notifications are forwarded after group access is ready; keystroke data never enters this relay.

## Validation

Run the affected crates' existing tests. For moves across these shared library boundaries, use `scripts/cargo.sh test --workspace --locked -- --test-threads=1` and `scripts/cargo.sh test --manifest-path crates/agx-gui/Cargo.toml --locked`. The GUI is a standalone workspace and is not covered by the root workspace command. Review the diff for altered signatures, visibility, initialization order, and discarded working-tree edits. A pure structural refactor should not require deploying new binaries to the Pi to change product behavior.

The embedded Web app lives in `apps/web/`: `host.c` owns the WPE lifecycle, settings and user data, `platform.c` owns offscreen display/view and bounded frame presentation, `gpu.c` sends bounded DMA-BUF descriptors, `protocol.c` owns the private control channel, `dialogs.c` owns form menus, script dialogs and new-window navigation policy, `downloads.c` owns the download destination (`~/Downloads`), naming and status notices, and `storage.c` owns private NVMe cache/data selection. In the GUI, `browser/protocol.rs` owns validation/encoding and key conversion, `browser/engine.rs` owns process isolation and off-thread frame/IPC transport, `browser/input.rs` maps desktop input, `browser/storage.rs` prepares protected per-user NVMe stores from the root greeter, and `browser/mod.rs` composes lifecycle, geometry and native chrome state. `browser/bookmarks.rs` owns the bookmark bar data (Chrome `Bookmarks` JSON and Google HTML export import, the saved bar in `~/.config/agx/bookmarks.json`) and `browser/bookmarks_ui.rs` publishes it to the chrome. `ui/browser.slint` owns browser chrome and frame display; `ui/browser-popup.slint` owns native option and script popups. `app.rs` owns browser state and close-command coordination; `runtime.rs` installs its callbacks and timer. `wm.rs` only adds a window kind.

The native Web presentation bridge is isolated under `browser/gpu/`: `transport.rs` validates descriptor messages and owns received file descriptors; `egl.rs` imports DMA-BUF images and manages EGL fences; `renderer.rs` owns reusable GL textures and frame completion; `completion.rs` waits for exported native fences off the UI thread; `mod.rs` wires Slint rendering callbacks and CPU fallback diagnostics. Software/VNC presentation retains the shared-memory path. GPU resources are created and destroyed only with the Slint GL context current.

The GUI entry point now owns startup and signal handling. `app.rs` owns desktop state, command/session dispatch and layout synchronization; `runtime.rs` wires windows, feature callbacks, timers and sampling; `system_ui.rs` formats system snapshots and the optional preview palette; `pointer_tests.rs` retains the existing desktop interaction checks. `wm.rs` keeps its existing composition/model responsibilities; the terminal addition only extends its window-kind catalogue.

`cpu_temperature.rs` reads the CPU thermal sensor on the existing sampling
thread. `network_safety.rs` reads the local TCP and UDP socket tables and
ranks exposure by bind address and conventional management ports. VNC listeners bound to an assigned Tailscale interface address are scored separately from LAN and wildcard VNC listeners.
`ui/panels.slint` displays the network exposure score and its reason below
the CPU readings.

Native Terminal is isolated under `src/terminal/`: `session.rs` owns Alacritty's PTY/parser threads, shell startup, resize and child cleanup; `frame.rs` captures Alacritty damage and prepares styled rows on a shared worker; `keys.rs` encodes xterm keys and bracketed paste; `render.rs` styles cells and publishes only changed rows to Slint; `input.rs` handles selection, mouse reports, scrolling, terminal shortcuts and chrome hits. Pointer motion samples terminal state without waiting for the PTY parser, while presses and releases retain their order. `mod.rs` composes sessions, tabs, search and model updates. `ui/terminal.slint` owns its native chrome and glyph presentation. `scripts/build-terminal.sh`, `package-terminal-runtime.py` and `deploy-terminal.sh` build and stage the bounded CLI runtime and locale data without replacing boot libraries.

OpenCode's vendor executable is pinned in `buildroot/package/agx-opencode/`; `apps/opencode/launch.sh` owns its private NVMe environment and preserves the caller's working directory. `scripts/build-opencode.sh`, `package-opencode-runtime.py` and `deploy-opencode.sh` handle its verified binary and Git/search runtime. The packager preserves Git's hard links and leaves OpenCode's embedded runtime unstripped. GUI launch uses a Terminal session directly; the TUI reuses its existing foreground-process handoff. The data-volume mount script prepares the sticky per-account storage parent after mounting.

The development swarm lives in `apps/agent/`: `agent.sh` owns private runtime
environment setup; `main.py` dispatches commands; `ui.py` owns the build-brief
form; `session.py` owns Herdr lifecycle, queued delivery, and review feedback; `messaging.py`
owns durable peer mail. `swarm_checks.py` records revision-bound build and
verification evidence and hands the checked preview to `work_history.py`
for human review. `check_failures.py` tracks repeated outcomes in the durable
mail store and queues an escalation to the orchestrator. `browser_smoke.py` serves scoped preview bundles and
selects the browser backend. `web_smoke.py` drives ANGI Web's sandboxed
viewport verifier in `apps/web/smoke.c`.
`acceptance_plan.py` validates the project plan that the runner snapshots at
launch and uses for independent fixed checks.
The shared OpenCode plugin `profiles/compaction-memory.js` calls
`compaction_memory.py` to recover session anchors and maintain one rolling
continuation checkpoint on the corresponding knowledge graph node.
Pi Dev's `profiles/pi-lookup-guard.mjs` bounds unproductive source inspection
and calls `pi_lookup_guard.py` to escalate once per role. Its
`profiles/pi-workflow-checkpoint.mjs` keeps the latest assignment, confirmed
edits, check evidence and timing across compactions. `pi_os_workflow.py` selects
entry points from the current OS checkout. `os_workflow.py` provides the shared
OS swarm build policy for all harnesses. For OS work, `swarm_checks.py` can
record one targeted check for review or run a submitted focused test against
the recorded source revision.
`angi-build.sh` runs component builds, on the build server when one is configured
(`scripts/nano-build-server/`) and natively otherwise. `scripts/update-jetson-desktop.sh`
builds the development Nano's source on the build server through
`scripts/build-jetson-desktop-server.sh`, or on the workstation. The Jetson desktop
recipe refreshes source mtimes before compiling an updated archive and keeps
vendored dependencies cached. `releases.py` owns the source and rollback records.
Buildroot and Yocto install the same role profiles and worker. The development
skill and role profiles are separate assets. `angi-root.c` is the small administrator execution boundary;
`sdk-env.sh` and `angi-build.sh` own native build configuration. SDK preparation,
provisioning and runtime deployment are separate scripts under `scripts/`.

`angi-build.sh` publishes per-process notices for interactive native builds.
`agx-gui/src/build_notice.rs` checks for active notices on Raspberry Pi hardware,
and `agx-gui/ui/build-notice.slint` displays the workstation build suggestion.

`scripts/deploy-gui-only.sh` selects the board's workstation toolchain and
transfers a prebuilt desktop and source snapshot. `apps/agent/gui_deploy.py`
verifies the transfer and uses `releases.py` for source adoption, serialization,
and release activation.

Desktop preferences live in `agx-gui/src/settings.rs`: validated per-account mouse settings, the shared atomic per-account file writer (`config_file`, `write_private`) that `appearance.rs` reuses, live libinput device configuration and hotplug reapplication. `ui/settings.slint` owns the responsive Settings tile content, mouse controls and test area; `ui/app.slint` hosts it in the regular window frame and exposes it through the session menu. `ui/desktop-input.slint` owns shared desktop pointer forwarding behind windows and above their read-only content, allowing native Settings controls to receive input within normal window stacking. `graphics/kms_input.rs` forwards device lifecycle events and applies the configured native scroll multiplier.

The desktop's look is the Pebble Line design system ([design-system.md](design-system.md)). `ui/pebble/` owns it for Slint: `tokens.slint` defines `Theme` (light and dark colour tokens switched by `Theme.dark`, plus space, radius, stroke, type and the chrome metrics mirrored from `wm.rs` and `main.rs`), `icons.slint` the outline icon registry over `ui/icons/pebble/`, `type.slint` the type scale and `Icon`, `actions.slint` buttons and the focus ring, `inputs.slint` text, choice and range controls, and `surfaces.slint` cards, badges, progress, menus and dialogs, `edit-target.slint` the right-click target for text (`EditMenuTarget`, `SelectableText`) and the `EditMenu` state that `ui/edit-menu.slint` draws once above every window; `pebble.slint` re-exports them for feature files. `data.slint` re-exports `Theme` for older imports. `agx-gui/src/appearance.rs` owns the per-account light or dark choice and night light preference (`~/.config/agx/appearance.conf`) and applies them to `Theme` and `NightLight`; `ui/settings-appearance.slint` is their Settings page, `agx-gui/src/night_light.rs` owns the colour-temperature gains (red, green and blue scaled separately, so blue falls furthest) and the software scaling of VNC frames on the VNC-only display, `night_light/gl.rs` is the GPU multiply pass drawn in Slint's single render hook (shared with the browser's hook in `browser/gpu/mod.rs`, or installed by itself in the desktop preview), and `ui/night-light.slint` holds the settings state plus an amber overlay that only shows when neither path is available. Token values originate in `brand/pebble-line/tokens.json`, which also feeds `tokens.css` and the web components in `brand/pebble-line/web/`.

`agx-gui/src/open_request.rs` owns the terminal `open` command: the private-socket listener inside the desktop, the client (the same binary run as `open`), and `resolve()`, the one place that decides which app opens which file. `agx-gui/src/session_refresh.rs` owns authenticated desktop restart and tracks asynchronous terminal/browser cleanup jobs so refresh can finish them before exec. Normal window closure remains asynchronous. `main.rs` invokes restart only after the desktop runtime has returned and released its UI state.

The GUI file-size heat map is isolated in `src/storage/`: `scan.rs` discovers mounted SD/NVMe filesystems through mountinfo and kernel device IDs, and bounds a personal-file walk without following symlinks or counting hard links twice; `policy.rs` limits cleanup to owned, removable files in personal storage and excludes system/configuration paths; `risk.rs` estimates and explains removal risk from location/type independently of size; `delete.rs` pins parent directories and verifies the confirmed file before removal; `worker.rs` runs scanning and deletion independently and publishes deletion completion before rescanning; `mod.rs` wires UI callbacks; `view.rs` owns persistent tile models, stable cleanup batches and explicit refresh epochs, preserving removed-path exclusions across manual refreshes for the desktop session, even if an app recreates them; `tests.rs` exercises mount discovery, file sizing and scan limits. `ui/storage.slint` owns the size-colored squares and file selection; `ui/storage-dialog.slint` owns details, keyboard navigation and the explicit delete confirmation. `ui/panels.slint` composes the fixed overview header, scrollbar-free drive-map viewport and fixed bottom-edge hover readout. The overview sits above the shared gesture layer so the maps receive hover events; title bars and borders retain desktop gestures.

Live desktop token overrides are read by `src/appearance/theme_overrides.rs`.
It validates the whole account file before publishing updates to the Slint
`Theme` on the UI thread. The header and shared badge consume these tokens
through their existing bindings.

Workspace 1's bulk cache cleanup uses `src/storage/cache.rs` for its bounded allowlist, system-drive filtering and SHA-512 verification, `cache_dialog.rs` for preview and confirmation state, and `ui/cache-dialog.slint` for the modal. Bulk cleanup does not use the file tile risk estimate to authorize removal.

Agent Angi’s workspace welcome and prompt live in `ui/agent.slint`; `runtime.rs` routes submissions to the native terminal, and `apps/agent/main.py` accepts the brief and launches the existing Herdr session. A swarm outlives the terminal tab that started it, so `agent_swarm.rs` watches `/proc` off the UI thread for the account's Herdr servers, `angi-*` agents and mail-delivery workers and publishes the counts that show the prompt's "Open Herdr" banner, whose Stop button (after a confirmation) ends all of them (SIGTERM, then SIGKILL for stragglers); `terminal/herdr.rs` handles the button by focusing a tab that is already a live Herdr client (`Session::runs_herdr`) or else starting one that runs `agent attach`, which `session.py` points at the newest swarm whose server is still up.

`ui/swarm-question.slint` owns the desktop question dialog. `swarm_question.rs` relays requests and replies through a persistent agent subprocess off the UI thread. `apps/agent/swarm_questions.py` pairs replies with live OpenCode requests in per-run state.

`apps/agent/harnesses.py` configures Pi and Hermes from the active ANGI provider and its role models. `openai_auth.py` resolves OpenAI credentials on demand from the existing private sign-in store. `session.py` records the harness for each Herdr workspace and starts its roles. `chat_alternate.py` stores Pi and Hermes transcripts for desktop Chat history.

`apps/agent/agent.sh` gives Herdr a short, private path to the account's configuration directory so its named Unix sockets fit the Linux path limit. Herdr session data and OpenCode configuration still live in the account's persistent store.

`terminal/windows.rs` owns independent terminal window contexts and per-window UI snapshots. The window manager assigns each added terminal a stable identity; workspace 3 seeds one full-height left terminal and two stacked right terminals. Terminal sessions, tabs, search and input state remain local to each window.

The window catalogue in `wm.rs` remains cohesive: dynamic terminal identities extend its existing model role. Terminal lifecycle and UI snapshots are kept in `terminal/windows.rs`; `ui/app.slint` only hosts the per-window terminal view.

Terminal `session.rs` also reads a live child shell’s directory through `/proc`, guarded by its pidfd lifetime. `terminal/windows.rs` captures the focused tab’s directory when opening a window; session creation applies it directly as the child working directory.

Agent provider setup lives in `agent_providers.rs` (off-thread private process transport and GUI status), `ui/agent-providers.slint` (provider selection drawer, connection setup and role selectors), `apps/agent/providers.py` (authenticated loopback OpenCode service, OAuth lifecycle, Apple discovery, LM Studio connection state and the card overview), `apps/agent/lmstudio.py` (native and compatible model discovery through the relay and the launch readiness check), `apps/agent/tailnet.py` (Tailscale state, sign-in and the LM Studio relay target), and `apps/agent/models.py` (the active service and durable role preferences stored separately for each provider, with the original model file as a fallback). `apps/agent/scope.py` decides what a run may touch (OS or one validated project folder) and supplies each role's scope text; the prompt's OS/Project/Chat switch is `ui/agent-scope.slint` with `agent_project.rs` connecting its folder choice to ANGI Files' picker overlay and relaying the runtime's validation result back to it. `apps/tailscale/` holds the supervised Tailscale and loopback relay scripts that `scripts/deploy-tailscale.sh` installs. The provider bridge saves the last submitted Apple address in per-account state and uses the existing OpenCode endpoint as a fallback. It updates the endpoint that runs use after a successful model lookup. While the provider drawer is open, the GUI worker checks the configured Apple endpoint's model list every five seconds. The bridge reports reachability independently of the selected provider and saved role models. Credentials stay in OpenCode’s private account store. `session.py` merges the active service's saved choices and local server configuration into new Herdr agent profiles. OS and Project share the composer’s Swarm and Single agent toggle. `session.py` starts the three Herdr roles for Swarm. `solo.py` starts a scoped OpenCode session with the separate Single agent model and resumes standalone sessions, including older OS runs. `update.py` (the `angi-update` command) installs desktop releases through `releases.py`, which owns the release ledger, the source snapshots and the guard that refuses to replace a newer release with an older checkout; `make deploy-gui` calls the same module to record workstation releases and sync their source. `apps/agent/applefit.py` keeps OpenCode's requests inside an Apple Intelligence server's 8,192-token context and size limits (leaner agent profiles plus a loopback guard that trims and retries, used for that service only). Chat mode does not use Herdr either: `chat.py` starts one `angi-chat` agent with Angi's persona (`skills/angi-chat`, `profiles/chat.md`) loaded directly into its prompt. It starts the same Apple request guard as OS and Project when Apple Intelligence is active. Chat has its own private folder and tracks its OpenCode session ID across messages. `agent chat-turn` answers one message as JSON. `history.py` reads Chat sessions from OpenCode’s database and OS and Project briefs from run manifests, restores Chat folder selections saved per session, and stores history titles and removed-entry markers in per-account state. The folder picker keeps separate Project and Chat selections. In Chat, `chat_files.py` serves the four local MCP file tools in the user's home folder or an explicitly selected folder, using directory descriptors and rejecting symlinks. In the desktop, `agent_chat.rs` owns conversation state, the worker and session tracking. `work_history.py` stores agent reports and looks up older run replies and folder links. `agent_history.rs` opens the selected conversation or work record, `ui/agent-history.slint` draws the history drawer, and `ui/agent-work-summary.slint` draws the work overview and its ANGI Files links. Dictation: the composer's microphone button is `ui/agent-voice.slint` (`AgentVoice` state, the dot-matrix waveform and the alert), `agent_voice.rs` runs it, `agent_voice/audio.rs` owns each `arecord` process through bounded PCM capture and cleanup, and measures loudness for the waveform, and `agent_voice/cloud.rs` runs the voice commands and cancels the transcription process group before the next capture. `apps/agent/voice.py` sends the WAV to OpenAI Whisper (`whisper-1`), retries temporary connection and server failures once, and owns the credentials: a voice API key saved in `~/.config/opencode/angi-voice.json` (mode 0600), never a ChatGPT sign-in, which lacks the audio permission. With nothing set up the microphone opens `ui/agent-voice-setup.slint` at once (a Pebble Dialog: On this device models with the recommended one badged, or an OpenAI key; `agent_voice/setup.rs` lists, downloads and saves the choice) instead of recording. On-device recognition is whisper.cpp (`scripts/build-whisper.sh`, installed by `deploy-agent.sh`) with models checked against pinned SHA-256 sums; `voice_local.py` keeps the encoder window at 15 seconds or more because tighter windows made Whisper repeat sentences. Audio stays in memory and is sent on standard input to the runtime and to whisper.cpp. The controller appends the result to the OS, Project or Chat draft that started the recording. `ui/agent-chat.slint` draws the transcript and `ui/agent-conversation.slint` owns the shared Chat, OS and Project layout, starter prompts and composer. `ui/agent-controls.slint` defines the shared Angi logo, text and buttons; `terminal/session.rs`'s `AgentRun` carries the OS or Project scope and the composer’s agent choice to `agent angi`. `apps/agent/refresh.py` loads an installed release into the running desktop by signalling it (`SIGUSR1`, handled in `session_refresh.rs`) and, through a detached watchdog, restores the previous release if the new desktop does not stay up.

ANGI's knowledge graph ([knowledge-graph.md](knowledge-graph.md)) is provider-independent and lives in `apps/agent/`: `graph.py` owns the per-account SQLite store (nodes, links, timelines, tombstones for forgotten items, the recall log, secret redaction and bounds), `graph_capture.py` turns chats, runs, releases and app changes into nodes without a model and never lets a failure reach the caller, `graph_recall.py` ranks memories and phrases the budgeted prompt text that `chat.py`, `solo.py` and `session.py` append to each agent's instructions, and `knowledge.py` is the `agent memory` command surface. Capture hooks sit in `chat.py`, `solo.py`, `session.py`, `work_history.py`, `releases.py` (`record`, which also covers workstation deploys) and `app_install.py`. In the desktop, `agent_knowledge.rs` runs the worker and rebuilds the models from what the runtime reads back, `ui/agent-knowledge.slint` holds the state and structs, `ui/agent-knowledge-view.slint` the list and panel, and `ui/agent-knowledge-detail.slint` the memory page, editor and sharing log. The header button lives in `ui/agent-conversation.slint`. `scripts/test-agent-knowledge.py` covers capture, recall and the commands.

Generated web previews use `agent_preview.py` for entry-page discovery, the last preview and work-report fallbacks. Chat's file tool requests a preview after a successful HTML save or when asked to show a project. The private `open` socket hands previews to `web_preview.rs`, which owns the local HTTP processes and opens Web to the right through `wm/preview.rs`. `preview_http.py` serves visible web assets from the entry page's directory over loopback. It uses a per-server session cookie and descriptor-relative reads. Running projects can supply a loopback URL directly.

Work review lives in `apps/agent/work_changes.py` (bounded before/after evidence
and checked working-copy saves), `work_history.py` (summaries and matching older
OpenCode records), `work_editor.py` (desktop-owned loopback bridge) and
`work-editor/` (the three-tile Monaco view). The desktop starts the bridge lazily
when history opens a Project or OS record. `ui/agent-work-view.slint` hosts
the review inside Agent Angi and returns to the same history list.
`src/work_editor.rs` owns the review lifecycle and routes Files and refresh
commands. `src/work_editor/view.rs` owns the input and frames for its dedicated
WPE surface. The surface uses an ephemeral network session and shares the
rendering transport with Web. The agent package installs pinned Monaco assets
through `scripts/stage-monaco.sh`.

ANGI Files lives in `agx-gui/src/files/`. The filesystem layer has no UI types, so agents can share the engine later: `entry.rs` classifies entries and formats their text; `listing.rs` reads folders, searches below them and owns natural, folders-first sorting; `ops.rs` performs copy, move, rename, create and delete without ever overwriting and records reversible actions for undo/redo; `trash.rs` implements the freedesktop Trash per volume so trashing is a rename, never a copy. The browser layer: `model.rs` is the lazily formatted Slint row model with selection (only visible rows are formatted, selection notifies only changed rows); `worker.rs` runs a scan thread (listing, search, change detection) and an operations thread so long copies never delay navigation; `pane.rs` holds one browser's state, history and prompt; `hub.rs` owns the commands, clipboard, undo history and worker replies for both browsers (the Files window and the folder picker); `keys.rs` owns keyboard navigation and type-ahead; `places.rs` builds the sidebar; `viewer.rs` opens pictures in the separately installed `aqiv` viewer; `mod.rs` wires Slint callbacks and an adaptive poll timer. `ui/files.slint` is the single browser component (toolbar, breadcrumbs, virtualized `ListView`, context menu, prompts) used by both the window panel and `ui/files-picker.slint`, the modal folder chooser that Agent Angi opens. `Kind::Files` in `wm.rs` only adds a window kind; terminal window identities now start after it.

`files/server.rs` owns session-scoped Python static HTTP servers: isolated process startup, loopback port selection/readiness, per-folder reuse and child cleanup on a worker thread. `files/mod.rs` polls results and opens Web through the existing desktop/browser APIs. `files/hub.rs` remains cohesive at about 500 lines as the shared browser command/state coordinator; server process logic stays outside it.

The memory process overlay uses `memory_processes.rs` for procfs snapshots, risk classification, and PID-safe signal delivery on a worker thread. `ui/memory-processes.slint` owns the sortable process list and termination confirmation. The desktop composition only opens and hosts the overlay.

Bluetooth is three small pieces around one service ([bluetooth.md](bluetooth.md)). `agx-bluetooth` is the shared, dependency-light crate: `protocol.rs` owns requests, replies and state, `address.rs` validation, `category.rs` device categories, and `client.rs` the socket client. `agx-bluetoothd` is the service: `backend.rs` is the stack boundary (`Backend`), `bluez.rs` its BlueR implementation with an event-driven device cache and the pairing agent, `prompts.rs` the one pending question for the person, `core.rs` state, authorization policy and dispatch, `peer.rs` who is asking, `rfkill.rs` the radio unblock, and `server.rs` the socket; `tests.rs` runs the policy against a fake stack. `agx-cli/src/bluetooth.rs` holds `agx bluetooth`, kept out of `main.rs`, which is already on the review backlog. In the desktop, `src/bluetooth/mod.rs` owns the worker thread and Status→UI mirroring, `view.rs` the pure wording and grouping, and `tests.rs` the checks that need the headless desktop (called from `pointer_tests.rs`, which owns the one-per-process test platform); `ui/bluetooth.slint` owns the page, and `ui/settings.slint` hosts it as a second page whose choice lives in `MouseSettings.page` because the desktop rebuilds the panel when its window moves. `apps/bluetooth/run.sh` supervises D-Bus, BlueZ and the service as one `agx-init` service.

Web tabs share a single sandboxed WPE context and network session. `apps/web/tabs.c` owns the views and active-tab metadata, `platform.c` tracks which view owns each frame until acknowledgement, and `browser/tabs.rs` owns the desktop tab commands and strip state. Workspace defaults stay in `wm/startup.rs`, which opens the dashboard on Workspace 1 and Agent Angi on Workspace 2.

Services and update UI lives in `agx-gui/src/services.rs` (off-thread updater
commands and model publication) and `ui/services.slint` (update-status dots,
aligned software/date/status columns, relative installation dates, keyboard-accessible
update buttons). `ui/service-controls.slint` owns their shared fixed-size, keyboard-accessible
controls; `ui/services-dialog.slint` owns the desktop-wide activation-impact review and
install confirmation. `ui/services-progress.slint` owns the live installation and
verified-result overlay; `src/services/progress.rs` owns NDJSON transport and progress
publication. `apps/agent/install_progress.py` streams real stage/build events and
persists receipts, while `releases.py` performs file/link/ledger verification before
reporting success. `apps/agent/system_updates.py`
owns the complete supervised-service inventory, update ordering and date formatting, local desktop
source comparison, and streaming validation of staged Buildroot image candidates.
`update_sources.py` owns fixed publisher endpoints, stable-version parsing and
installed-version probes; `update_checks.py` owns per-account persistent results,
request timestamps, boot-clock gating, bounded retries for transient network failures,
shared package ownership and background publisher checks.
`update_restart.py` owns activation-impact policy and compares this account’s running
desktop with the installed release to identify a real pending restart.
It never installs a kernel or root filesystem; those need a recovery-capable image
installer. `update.py` exposes inventory/check alongside the existing guarded GUI
installer. `ui/app.slint` remains the desktop composition boundary, hosting the
interactive Services view above the gesture layer just like Settings and Files.

Storage cleanup categories live in `storage/category.rs`. The personal-file policy
excludes app-managed cache and build trees. The Cache tab uses the existing
verified npm download plan and revalidates each selected tile before removal.
`ui/hover-tip.slint` owns tooltip appearance and hover timing for Agent Angi's
scope toggle and the Overview storage category icons. Each panel owns its tooltip
copy and placement. `storage/trash_panel.rs` owns the Trash tab's view state,
and the storage worker moves validated files into the same per-volume Trash
used by ANGI Files. `files/trash/inventory.rs` reads the per-volume records for
restore and explicit permanent deletion.

App installation lives in `apps/agent/`. `app_catalog.py` validates the app
index, and `app_platform.py` checks whether its releases are available on the
running device. `app_fetch.py` resolves GitHub releases, verifies publisher
downloads, and unpacks archives with size and path checks. `app_native.py`
validates staged Buildroot packages, supplies launchers, and reads the Microsoft
download pin for the separate VS Code archive. It also provides VS Code's
private `xdg-open` for web links on devices with Google Chrome.
The `scripts/package-native-*.py`
scripts package the Pi 5 artifacts.

`app_store.py` manages the per-account NVMe store, ledger, command symlinks,
and install lock. `app_install.py` combines the payload and runtime when
required and reports progress through `angi-update app` and `angi-update apps`.
`app_updates.py` builds Services rows from the shared `update_checks.py` cache.
`update_restart.py` records that app changes take effect on the next launch.
The Terminal prepends the account's apps `bin/` to `PATH` through
`library::terminal_path` in `terminal/session.rs`. `services.rs` uses the same
progress overlay for desktop and app updates, and `Services.operation-component`
names the item being updated.

The Overview drive picker in `ui/drive-mount.slint` owns data volume selection and NVMe erase confirmation. `storage/mount.rs` calls `apps/agent/data_volume.py` with administrator access off the UI thread. The helper lists existing ext4 partitions on internal SATA and NVMe drives, rechecks idle NVMe drives before formatting, and remembers the mounted filesystem UUID for `S12agx-data`.


The Sound page lives in `agx-gui/ui/settings-sound.slint`. `src/sound.rs` owns the
desktop worker and choice models, `sound/pulse.rs` queries and changes PulseAudio
routes and output volume, `sound/meter.rs` samples the selected microphone while
Sound is active, and `sound/tone.rs` generates the confirmation tone.
`sound/hud.rs` owns the volume overlay's hold timer and its Wayland window.
`ui/volume-hud.slint` shares the slide animation with the standalone desktop.
`ui/dictation-hud.slint` draws animated particles while the same overlay tracks
Voxtype’s recording and transcription state from the session runtime directory.
Weston's `angi-volume.c` forwards media keys through the desktop session socket
and positions the input-transparent overlay above native windows. The supervised
`apps/sound/run.sh` starts PulseAudio, reconciles wired ALSA endpoints and
registers Bluetooth audio profiles when the system bus is available.
`apps/sound/cliamp.sh` selects the Radio provider and starts the bundled
`stations.m3u` for a bare CLIamp launch. The list starts with Radio Paradise
and includes the channels from CLIamp’s published station manifest.

Desktop shortcut settings live in `agx-gui/src/key_bindings/`. The catalog
associates named desktop actions with editable defaults from `keymap.rs`.
The mapping model resolves overrides and persists keyboard and mouse assignments
per account. The editor owns recording, conflicts, and confirmation, while its
pointer bridge routes mapped clicks from KMS and VNC into the existing desktop
input engine. `ui/settings-key-bindings.slint` owns search and the keyboard and
mouse lists. `ui/key-binding-dialog.slint` owns the focused input recorder.
The Voxtype selector in `key_bindings/dictation.rs` saves the separate
hold-to-record key preference. On the development Nano,
`apps/voxtype/keyboard.py` applies that choice to connected HID keyboards
while supervising the installed Voxtype daemon.

Settings → Displays lives in `agx-gui/ui/settings-displays.slint`. `agx-gui/src/settings/displays.rs`
reads the monitor and its modes and owns saving. `settings/displays/live.rs` changes the mode in a
running Full Desktop session by writing a request that the compositor module
`buildroot/package/agx-wayland/angi-display.c` applies. It also handles a monitor swapped mid-session.

Settings → Drivers lives in `agx-gui/ui/settings-drivers.slint`. The worker in
`agx-gui/src/drivers/mod.rs` publishes the local scan and optional online results
independently. `drivers/inventory.rs` gathers Linux class endpoints, bus IDs,
Device Tree bindings and aliases from the running kernel's module metadata.
`drivers/online.rs` owns bounded HTTPS lookups by public device ID and reads
the upstream kernel source for supported Device Tree driver families. The
existing Slint OpenGL notifier records the desktop's actual renderer for the
page, independently of the GPU's kernel binding.

Pi Dev web access uses `profiles/pi-web.mjs` for the search and page-reading tools and `web_lookup.py` for bounded HTTP requests and text extraction. The harness installs the extension for Chat, OS and Project sessions.

Agent response Markdown is parsed in `agx-gui/src/agent_markdown.rs` and rendered by `ui/agent-markdown.slint`. Chat replies and saved OS and Project summaries share these blocks. The parser keeps fenced code verbatim for the clipboard and `agent_markdown/code.rs` applies syntax scopes to the displayed lines.

On the Nano, `app_platform.py` reports a system-provisioned Google Chrome installation to the app list. `apps/agent/google-chrome.sh` launches Google’s browser as a Wayland client with its private compatibility libraries. The executable lives at the path used by Google’s AppArmor profile so its renderer sandbox can create user namespaces.
