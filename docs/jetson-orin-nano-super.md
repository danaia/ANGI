# ANGI on Jetson Orin Nano Super

The development target is the 8 GB P3767-0005 Orin Nano module on the P3768
Developer Kit carrier. The port starts from ANGI revision
`64df362082a692e1e129f73d56a285ef94036889`. Its OE4T Wrynose checkout
pins Jetson Linux R39.2.1, NVIDIA's kernel, UEFI, device trees, firmware and
userspace libraries. The pin and its layer revisions are recorded alongside
the generated recovery bundle.

## Build

Use an unprivileged x86-64 Linux account with the [Yocto host
dependencies](https://docs.yoctoproject.org/6.0/ref-manual/system-requirements.html),
Git, rsync, zstd and the repository's Rust 1.97.1 toolchain. NVIDIA documents
native Ubuntu 24.04 for recovery flashing. Build output and shared caches can
take hundreds of gigabytes. [NVIDIA's Yocto quick start](https://www.jetson-ai-lab.com/tutorials/yocto-on-jetson/)

```sh
BOARD=orin-nano-super ./scripts/build.sh prepare
BOARD=orin-nano-super ./scripts/build.sh dependencies
BOARD=orin-nano-super ./scripts/build.sh build
make check-image BOARD=orin-nano-super
```

The default target uses USB root storage. Set `AGX_JETSON_STORAGE=nvme`
for the separate OE4T NVMe configuration. The recovery tarball, package
manifest and checksums go under `output-orin-nano-super/<storage>/tmp/deploy/images/`.
Both configurations use a locked root account and the existing ANGI source
and Cargo locks. BitBake compiles against its own target sysroot. The native
Rust recipe supplies the compiler version required by ANGI.
An explicitly selected ext4 data volume mounts at `/var/lib/agx-data`
using the existing ANGI UUID configuration in `/etc/agx/data-volume.uuid`.

## Choose the boot media and check firmware

Use `orin-nano-super` for the P3767-0005 module on the P3768 Developer Kit
carrier. This USB image can go on a USB flash drive or on a microSD card in a
USB reader. Write the media while it is connected to the workstation and
keep the card in the USB reader when you move it to the Jetson. The carrier
board's built-in microSD slot and a Jetson NVMe SSD use their own target
configurations. [NVIDIA Jetson Linux R39.2.1 Quick Start](https://docs.nvidia.com/jetson/archives/r39.2.1/DeveloperGuide/IN/QuickStart.html)

The Jetson must already have compatible QSPI boot firmware. Record the
firmware version from the board's UEFI screen or a known prior install.
For older factory firmware, follow NVIDIA's JetPack 6.x firmware update path
before attempting a boot with this R39.2.1 bundle. Force Recovery detection
establishes the USB connection and leaves the installed firmware version
unverified. [NVIDIA firmware prerequisites](https://docs.nvidia.com/jetson/orin-nano-devkit/user-guide/setup_bsp.html#bsp-installation)

## Enter Force Recovery for a board-side firmware operation

1. Power off the Jetson and unplug its DC power supply. Connect a USB data
   cable from the Jetson carrier's USB-C port directly to the workstation.
2. On the P3768 Developer Kit carrier, use the board diagram to locate J14
   beneath the module. Bridge pins **9 and 10** for Force Recovery and
   ground, then reconnect DC power. On hardware with a dedicated Force
   Recovery button, hold it while powering on and release it after detection.
3. On the workstation, run `lsusb -d 0955:7523`. The expected result shows
   `0955:7523 NVIDIA Corp. APX`. If it is absent, power down, check the
   jumper and try a known data cable and a direct workstation port.
4. For an authorized QSPI-only operation, verify the exact board and matching
   recovery bundle, extract it into an empty directory, and follow the
   OE4T procedure with `./initrd-flash --qspi-only` from that directory.
   The unqualified `./initrd-flash` also writes target storage. Authorization
   to erase workstation USB media covers that media only.

[NVIDIA Force Recovery procedure](https://docs.nvidia.com/jetson/orin-nano-devkit/user-guide/setup_bsp.html#force-recovery-mode) · [OE4T recovery flashing](https://oe4t.github.io/wrynose/Flashing.html#the-initrd-based-flashing-process)

### Install to the internal NVMe

Build and verify the `AGX_JETSON_STORAGE=nvme` bundle. Identify the NVMe by
model, serial and capacity from the currently running system and obtain erase
approval for that drive. With compatible QSPI firmware already installed, enter
Force Recovery, unpack the verified bundle into a private directory and use its
`initrd-flash --external-only --erase-nvme` command. Keep the USB installation
available for recovery. After writing, verify the new installation boots with
`/dev/nvme0n1p1` as its root filesystem.

## Write and verify USB storage on the workstation

Host-side media preparation and writing can run with the Jetson powered off.
Run these commands from the repository root on the Linux workstation.
Install the host tools named by the scripts, including `sgdisk` from
GPT fdisk and `dtc` from the device tree compiler package. Reuse the
verified recovery bundle when available. Its manifest and SHA-256 sidecar
belong beside it.

1. Verify the bundle. The check inspects the packed ARM64 binaries, NVIDIA
   graphics libraries and first-boot SSH defaults in the ext4 image.

   ```sh
   bundle="$PWD/output-orin-nano-super/usb/tmp/deploy/images/angi-orin-nano-super-usb/angi-image-minimal-angi-orin-nano-super-usb.rootfs.tegraflash-tar.zst"
   ./scripts/flash-jetson.sh --check "$bundle"
   ./scripts/flash-sd.sh --list
   ```

2. Set `device` to the actual whole USB disk path from the list. Inspect it
   and show the operator the model, serial, capacity and current contents.
   Get erase approval for that exact drive and copy its full reported
   `Identity` value into `identity`. Reinspect after any disconnect.

   ```sh
   device=/dev/sdX
   ./scripts/flash-sd.sh --device "$device" --inspect
   ```

3. Prepare the raw image and run the read-only check. The generator takes the
   exact capacity in 512-byte sectors, so the backup GPT lands at the end
   of this drive. The destination must be a new regular image file.

   ```sh
   identity='paste the full Identity value from --inspect'
   image="$PWD/.cache/yocto/media/angi-orin-nano-super-usb.img"
   mkdir -p "$(dirname "$image")"
   test "$(lsblk -dnro LOG-SEC "$device")" = 512 &&
     sectors=$(cat "/sys/class/block/${device##*/}/size") &&
     ./scripts/flash-jetson.sh --prepare-usb "$bundle" "$sectors" "$image" &&
     ./scripts/flash-sd.sh --board orin-nano-super --jetson-usb --image "$image" \
       --device "$device" --expect-identity "$identity" --check
   ```

4. After the check passes and the operator approves the inspected drive, run
   the writer in a local terminal. The operator enters the workstation
   password at the sudo prompt. If it times out before writing, reuse the
   verified image and retry when the operator is present.

   ```sh
   ./scripts/flash-sd.sh --board orin-nano-super --jetson-usb --image "$image" \
     --device "$device" --expect-identity "$identity" --confirm-erase "$device"
   ```

   The write progress measures bytes sent to the drive. Wait for the writer's
   final confirmation after the full byte-for-byte readback and ejection
   before removing the media. This operation writes the drive attached to
   the workstation. The Jetson's QSPI and internal storage are separate
   operations. For an IDE-assisted install, keep the flash terminal open and
   monitor that same writer through readback. If a terminal log is available,
   use the writer's `written, verified and ejected` message as the completion
   checkpoint.

## Boot ANGI from USB

Power off the Jetson, remove the Force Recovery jumper or release the
button, and plug the flashed drive or reader into a Jetson USB host port.
Attach a display and keyboard, then power on. If the board starts from a
different device, press **Esc** at the NVIDIA logo and choose the USB device
in **Boot Manager**. If the reader is missing from that menu, try another
USB host port and check the firmware version before considering a firmware
write. [NVIDIA UEFI boot menu](https://docs.nvidia.com/jetson/archives/r39.2.1/DeveloperGuide/SD/Bootloader/UEFI.html)

At the ANGI setup screen, complete Wi-Fi and administrator provisioning.
Confirm the running system and its root device from the Jetson console.
Match the root device or its parent to the prepared USB media.

```sh
cat /etc/os-release
uname -r
findmnt -n -o SOURCE /
lsblk -o NAME,TRAN,SIZE,FSTYPE,PARTLABEL,MOUNTPOINTS
agx graphics status --json
```

### If boot stops at the `#` prompt

When `Waiting for APP partition` is followed by a mount failure for
`/dev/sda1`, the kernel has reached the initial RAM filesystem and it has
failed to mount the ANGI root filesystem. Collect these read-only checks
from that console before rebooting.

```sh
cat /proc/cmdline
cat /proc/partitions
blkid
dmesg | grep -Ei 'xusb|xhci|usb-storage|uas|scsi|\[sd[a-z]\]' | tail -n 35
```

- If the card appears as `mmcblk*`, check whether it is in the built-in
  microSD slot. This image expects the card in a USB reader on a Jetson
  USB host port.
- If `blkid` shows `PARTLABEL="APP"` on a different `sd*` device,
  record that device and which other USB storage is connected. The current
  initramfs probes `/dev/sda` for the root partition.
- If the USB drive or reader produces no disk entry in `/proc/partitions`,
  preserve the XUSB and USB storage messages and retry with it connected
  directly to another USB-A port. Use the console output to distinguish a
  USB detection or enumeration issue from an unexpected disk name.

On the first USB image, the SanDisk appeared in the kernel log but its disk
and partitions appeared only after `modprobe -v uas` in the recovery shell.
On that image, load the module and confirm that the SanDisk's `APP`
partition is visible before retrying the initramfs boot in the same session.

```sh
modprobe -v uas
cat /proc/partitions
blkid /dev/sda1
```

If `/dev/sda1` is the SanDisk's `APP` partition, run `exec /init`. The
updated USB build loads `uas` before probing the root partition.
For the first SanDisk install, we replaced `/boot/initrd` on both USB boot
slots, saved the original files as `initrd.before-uas`, compared the new
files with the rebuilt initramfs and unmounted both slots before handoff.

## Startup and graphics

Systemd starts NVIDIA's hardware services and the ANGI supervisor. The
supervisor uses its existing `--supervise` mode while vendor startup ordering
is validated. Run the desktop on LinuxKMS and FemtoVG with NVIDIA EGL, GLES
and GBM. The existing Slint desktop supplies Pebble Line and both themes.
ANGI Web builds against the same pinned WPE WebKit release as the other
targets, with its own sandbox and GPU buffer path.
Full Desktop uses the same 13 ANGI Weston patches as the Buildroot build.
All 13 apply to Weston 15.0.1. The Jetson configuration uses the GL
renderer and DRM backend, with VNC bound to loopback by the ANGI session
launcher. Native and Full Desktop still require physical testing. The
device tree selects NVIDIA Super mode. Keep the vendor fan and thermal
controls active.

Sound and volume controls use the existing ANGI PulseAudio client and
local permissions. On Jetson, udev handles wired audio discovery and BlueZ
supplies Bluetooth audio. Default ALSA capture follows the PulseAudio input
selected in ANGI, including a Bluetooth hands-free microphone.

The image includes the Tailscale installer and its ARM64 payload. In the
launcher, open **Install**, choose **Tailscale**, and select **Install**. Then
open **Settings → Network** and choose **Sign in to Tailscale**. ANGI opens the
sign-in page in Web. The same panel shows the connection state and provides
disconnect and sign-out controls. Tailscale uses userspace networking with
incoming connections blocked, and the LM Studio relay listens on loopback.

On first boot Dropbear generates a per-device Ed25519 key. The ANGI security
service manages exposure by link, with the existing closed defaults.
Check the fingerprint locally before trusting a new SSH connection.

`agx graphics status --json` reports the kernel's DRM device and connector
inventory, Tegra GPU frequency and utilization, and the EMC clock when the
kernel makes it readable. The advertised display modes are available through
`agx graphics displays`. Use `kmscube` on a physical output to verify the
OpenGL ES renderer. [NVIDIA Orin frequency and GPU load interfaces](https://docs.nvidia.com/jetson/archives/r39.2/DeveloperGuide/SD/PlatformPowerAndPerformance/JetsonOrinNanoSeriesJetsonOrinNxSeriesAndJetsonAgxOrinSeries.html#getting-and-setting-frequencies)

### Ethernet updates on the development nano

Connect nano to the workstation directly by Ethernet. The workstation uses
`10.78.0.1/24` on `enp1s0` and nano uses `10.78.0.3/24` on `eth0`. The development
address is configured on nano’s current installation. Keep Ethernet SSH open
in ANGI Settings → Security during an update.

The workstation keeps a dedicated development key and a pinned copy of nano’s
host key under `.cache/yocto/nano/`. Dropbear accepts the development key for
administrator commands and keeps root password authentication disabled. The
key is provisioned on this device only and is kept out of images.

```sh
ip route get 10.78.0.3
work="$PWD/.cache/yocto/nano"
ssh -i "$work/ethernet-update-ed25519" \
    -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=yes \
    -o UserKnownHostsFile="$work/ethernet-known-hosts" \
    -o BindAddress=10.78.0.1 \
    root@10.78.0.3 'hostname; uname -m; id -u'
```

Confirm the route uses `enp1s0` and the command reports `nano`, `aarch64`, and `0`.
For an application or service update, keep a copy of the installed files, replace
the affected files on the running root filesystem, restart the affected service,
and verify the new behavior. After reinstalling ANGI or changing its host key,
verify the new fingerprint on nano before updating the workstation pin.

### Local Chat

**Applications → Apps → Local Chat** talks to the models stored on this device. Choose a model at the top
left; each reply shows the tokens per second that llama.cpp measured. The first message loads the model,
which takes several seconds. Closing the window frees its memory.

The desktop looks for `.gguf` files in `/var/lib/agx-data/models` and its immediate folders, and starts
`/var/lib/agx-data/llama/llama-server`. Install that launcher from `apps/local-chat/llama-server.sh`; it sets
the CUDA library path for the llama.cpp build in `/var/lib/agx-data/llama.cpp/build-cuda`. Files whose names
start with `mtp-` use their built-in draft head. `AGX_LOCAL_MODELS` and `AGX_LLAMA_SERVER` override both
paths. The server log is `~/.cache/agx/local-chat.log`. The Chat and
Action switch beside the model decides whether the model answers or changes ANGI's settings; changes can be undone. The models, the launcher and the llama.cpp build are
on the data volume and are not part of the image.

### Boot logo

The ANGI image uses PSplash to show the Bug from `brand/brand-bug.svg` when
NVIDIA's framebuffer becomes available. The screen holds the logo until the
graphical sign-in starts. Linux displays fewer messages on the monitor and
the journal and serial console keep the boot diagnostics. The firmware screen
before Linux starts is controlled by Jetson UEFI.

The splash PNG in the PSplash recipe is a 192-pixel-wide rasterization of the
SVG on the Pebble Line dark background. To update it after a logo change, run
`rsvg-convert --width 192 --background-color '#141414' brand/brand-bug.svg -o yocto/meta-angi/recipes-core/psplash/files/psplash-angi.png`.

### Native development SDK

Agent Angi's OS tab uses the source checkout at `/var/lib/agx-data/angi-dev`.
Prepare its Jetson SDK on the workstation from the Yocto build that produced
the installed image. The SDK contains native ARM64 tools, Rust 1.97.1 and the
desktop recipe's target sysroot. Native builds run as the desktop account and
read the root-owned SDK. The image installs `angi-root` on the system
partition for authorized administrator commands by members of `agx-admin`.

Run `AGX_JETSON_STORAGE=nvme ./scripts/build-yocto.sh agent-sdk` for the NVMe
target, or use `AGX_JETSON_STORAGE=usb` for the USB target. The command builds
the tooling and assembles the SDK in that target's `agent-sdk` directory.
Install the prepared directory as
`/var/lib/agx-data/angi-sdk`, root-owned, and place the matching Git checkout at
`/var/lib/agx-data/angi-dev`, owned by the desktop account. Keep the build cache
on the same volume. Run `angi-build cli` and `angi-build gui-test` as that
account to verify the native build path. Record the installed desktop's source
before promoting a locally built desktop with the guarded updater.

For live desktop iteration on the development Nano, run
`./scripts/update-jetson-desktop.sh` on the workstation. It checks the Nano's
release record and builds the desktop from its exact source using the cached
NVMe toolchain. With a build server configured, the compile runs there and takes
about a minute and a half; `scripts/build-jetson-desktop-server.sh` copies the
toolchain and source over SSH and checks the returned binary. Name the server's
SSH host in `.cache/yocto/build-server` or `AGX_BUILD_SERVER`. It needs x86-64
Linux, the same absolute checkout path, and 11 GB of free memory. If it cannot be
used, the script says why and builds on the workstation; `--local` skips it.
Add `--install` to install through the release guard, which
checks that the device source and current release still match. Refresh the
desktop after installation. If the same checkout was already built for review,
use `--reuse --install` to verify and install that artifact without compiling
again. Use `angi-update gui` for a native build when working away from the
workstation. Run one build for a live edit.

**Builds started on the Nano.** `angi-build gui`, `gui-check` and `gui-test`, and so
`angi-update gui`, compile on the build server when `~/.config/agx/build-server` holds
its address (`host`), a build-only key (`key`) and its pinned host key
(`.ssh/known_hosts`). Tests are compiled there and run on the Nano. If the server does
not answer or has less than 11 GB of memory free, the Nano compiles itself, using
`desktop-vendor` in the account's Cargo folder when it exists. Simultaneous builds queue;
`ANGI_BUILD_LOCAL=1` forces that. Use the server's LAN address: Tailscale SSH on a
tailnet address ignores the key's restriction.

`scripts/nano-build-server/install.sh [KEY.pub]` installs the service from the
workstation. The key can only run `serve.sh`, which compiles the submitted source in a
container with no network and no access to the server account's files. New or changed
libraries need one workstation build first, because the container is offline. To
withdraw access, delete the `angi-nano-build` line from the server's `authorized_keys`.

For workstation iteration, `AGX_JETSON_STORAGE=nvme ./scripts/build-yocto.sh
desktop` builds only the desktop package against the cached target toolchain.
The output under `output-orin-nano-super/nvme/desktop/` contains the ARM64 binary,
source tree identifier, and checksums. Compare the identifier against the Nano
checkout before installing through the guarded release path. Installation and
desktop refresh are separate from this build command.

## First hardware checks

1. Boot the matching NVIDIA reference image on a dedicated test drive, then
   capture the boot firmware version, physical display mode, EGL renderer,
   kernel, Ethernet status and a baseline CUDA result.
2. After ANGI boots, check first-run Wi-Fi and administrator creation, sign-in,
   SSH identity, Bluetooth and input, display and audio, NVMe, and a CUDA
   calculation. Measure frame pacing on the physical display. Verify a clean reboot.

The [window drag procedure](benchmarks/google-news-window-drag.md) records
DRM framebuffer changes. Supply the connected Orin display's DRM card and,
if the card drives several outputs, its CRTC ID with `--crtc`. Keep raw
samples for native and Full Desktop sessions. The tool reports p50, p95,
and p99 intervals and estimates missed refreshes when polling is fast
enough. Use physical measurement for input-to-display latency.

The registry keeps this target in development until the recovery artifacts and
these hardware checks have passed.

## What we verified on the first build

The Yocto build passed. The workstation detected the developer kit in Force
Recovery as NVIDIA APX. We verified the recovery bundle, packed ARM64 root
filesystem and the capacity-matched USB image with an 8 GiB root filesystem.
After local administrator authentication, the workstation started writing
the approved SanDisk USB flash drive. The writer confirmed a full byte-for-byte readback
and ejection. The workstation remounted two partitions afterward, so we
unmounted them again before removing the reader. The Jetson boot test
remains pending.

## Public release

The ANGI image uses the GPL-2.0-only Linux kernel and carries NVIDIA firmware
and userspace components under separate terms. For a public Jetson release,
check the final package manifest and the recovery archive. NVIDIA's
R39.2.1 driver agreement permits distribution with an OSI-licensed kernel
when the proprietary files are unmodified and recipients receive the
agreement. Use the CUDA terms for the CUDA components. The local
development build does not establish that every file in a recovery archive
can be redistributed. [Jetson Linux R39.2.1 driver agreement](https://developer.download.nvidia.com/embedded/L4T/r39_Release_v2.1/release/Tegra_Software_License_Agreement-Tegra-Linux.txt) · [JetPack CUDA terms](https://docs.nvidia.com/jetson/jetpack/eula/#cuda)
