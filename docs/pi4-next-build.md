# ANGI Raspberry Pi 4 next-build manifest

Use the `rpi4` target for Raspberry Pi 4, 400, and CM4. The standard artifact is
`output-rpi4/images/sdcard.img`. Follow the
[Pi 4 provisioning guide](pi4-provisioning.md) for the build and first boot.

## December 1, 2026 build

- Source base `c097eb5` with local working-tree changes.
- Build artifact `output-rpi4-iso.b6KV5l/images/sdcard.img`.
- Generic image SHA-256 `015f5763152d8dfd4e9ee526fc703eae9a9604b0bc35c81bda78e7387f9cc73a`.
- Image inspection confirmed the 128 MiB boot partition, 4 GiB starting root,
  SD expansion tools, Tailscale 1.104.7 and the desktop. The ARM64 partition
  tools passed 16 GiB and 58 GiB disk-image tests. The hardware checks below
  cover first boot and sign-in.
- The 58 GiB card expanded to a 57.8 GiB root partition. The updated Wi-Fi
  discovery desktop was copied to that card and verified byte for byte.
  The generic image checksum above applies to the original packaged image.

## Image contents

| Item | Source status | Required in the next image |
| --- | --- | --- |
| Agent Angi welcome animation | Tested on Pi 4 and committed in `e2dec57` | Include the [timer fix](../crates/agx-gui/ui/agent-bug.slint). The logo plays once per trigger and stops requesting redraws when it settles. |
| Tailscale | Pi 4 selects the [pinned ARM64 package](../buildroot/package/agx-tailscale/). | Bundle the CLI, daemon, service runner and LM Studio relay. Start the daemon at boot so a fresh install can sign in under **Settings → Preferences → Network**. |
| SD card capacity | The [Pi 4 image](../buildroot/board/agx/rpi4/genimage.cfg) starts with a 128 MiB boot partition and a 4 GiB root. Previously a 58 GiB card left about 54 GiB unallocated. | The [boot helper](../buildroot/board/agx/pi-sd-overlay/usr/libexec/agx-grow-sd-root) expands the root partition and ext4 filesystem into the adjacent free space. |
| First-boot Wi-Fi | The December 1 image used a single retry. The updated desktop keeps discovering networks until a usable result arrives. | Default to US, preselect the strongest compatible hotspot, and show signal quality. Keep temporary discovery failures off the setup screen. |

## Tailscale packaging and first boot

- Install `tailscale` and `tailscaled` on the system partition, with the
  existing [service and relay files](../apps/tailscale/). Include the BusyBox
  `inetd` applet used by the loopback-only LM Studio relay.
- Keep persistent state on the system filesystem on an SD-only Pi 4. Reuse
  the configured node state from an attached ANGI data volume when present.
- Start fresh installs signed out. Let the provisioned administrator open
  and complete browser sign-in from Settings. Keep userspace networking and
  shields-up mode enabled. Keep automatic DNS and route acceptance disabled.
  [Existing Tailscale behavior](tailscale.md)

## SD card expansion

- Detect the card backing the mounted root and expand into contiguous
  unallocated space after it. Preserve the boot partition, the root
  partition's start and boot identity, and any existing partitions and data.
- Make expansion safe to resume after an interruption. Verify the kernel sees
  the larger partition before growing ext4. On later boots, skip completed
  expansion. Leave the system bootable if expansion cannot run safely.
- Report the physical card capacity and the usable root filesystem capacity
  with clear labels. Root is the system filesystem on the SD card.

## Release checks

- [x] Run `make check-image BOARD=rpi4` and verify `sdcard.img.sha256`.
  Inspect the packed image for the 4 GiB starting root, Tailscale binaries and service
  files, and the updated desktop.
- [ ] Boot fresh cards of two capacities. Confirm the partition and ext4
  filesystem both grow, reboot cleanly, and report the expected capacity in
  Memory and storage. Verify an already expanded card is skipped and an
  existing partition after root is preserved.
- [ ] Boot on Pi 4 with only the SD card. Confirm the Wi-Fi country picker,
  automatic discovery and signal ranking, and network connection during setup.
- [ ] Sign in as the provisioned administrator. Confirm Tailscale starts
  signed out, opens browser sign-in from Settings, and reconnects after
  reboot. Reattach a configured data volume and verify that its node state
  is retained.
- [ ] Test LM Studio model discovery over the loopback relay and confirm
  direct Ethernet SSH and Wi-Fi still work.
- [ ] Open Agent Angi on HDMI, replay the welcome animation and confirm
  the redraw rate drops when it settles.
