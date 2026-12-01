# ANGI Raspberry Pi 4 next-build manifest

Use the `rpi4` target for Raspberry Pi 4, 400, and CM4. The standard artifact is
`output-rpi4/images/sdcard.img`. Record the source revision and verified image
checksum here when the build is packaged. Follow the
[Pi 4 provisioning guide](pi4-provisioning.md) for the build and first boot.

## Image contents

| Item | Source status | Required in the next image |
| --- | --- | --- |
| Agent Angi welcome animation | Tested on Pi 4 and committed in `e2dec57` | Include the [timer fix](../crates/agx-gui/ui/agent-bug.slint). The logo plays once per trigger and stops requesting redraws when it settles. |
| Tailscale | Settings controls and a supervised runtime exist. Default image packaging is pending. | Bundle the checksum-pinned ARM64 CLI and daemon, service runner, and LM Studio relay. Start the daemon at boot so a fresh install can sign in under **Settings → Preferences → Network**. |
| SD card capacity | The [Pi 4 image](../buildroot/board/agx/rpi4/genimage.cfg) has a 128 MiB boot partition and a fixed-size root. The current Pi 4 uses a 4 GiB root on a 58 GiB card, leaving about 54 GiB unallocated. | Keep the 4 GiB starting root in the image and automatically expand the root partition and ext4 filesystem to use the available space on first boot. |
| First-boot Wi-Fi | Country picker and automatic scan retry are in the working tree. | Keep US as the default country, start the scan automatically, and retry once when the wireless control socket is still starting. |

## Tailscale packaging and first boot

- Install `tailscale` and `tailscaled` on the system partition, with the
  existing [service and relay files](../apps/tailscale/). Include the BusyBox
  `inetd` applet used by the loopback-only LM Studio relay.
- Make the service usable on an SD-only Pi 4. The current runner waits for a
  mounted external data volume. Provide persistent local state for SD-only
  installs and preserve existing node state when an already configured data
  volume is reattached.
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

- [ ] Run `make check-image BOARD=rpi4` and verify `sdcard.img.sha256`.
  Inspect the packed image for the 4 GiB starting root, Tailscale binaries and service
  files, and the updated desktop.
- [ ] Boot fresh cards of two capacities. Confirm the partition and ext4
  filesystem both grow, reboot cleanly, and report the expected capacity in
  Memory and storage. Verify an already expanded card is skipped and an
  existing partition after root is preserved.
- [ ] Boot on Pi 4 with only the SD card. Confirm the Wi-Fi country picker,
  automatic scan, and network connection during setup.
- [ ] Sign in as the provisioned administrator. Confirm Tailscale starts
  signed out, opens browser sign-in from Settings, and reconnects after
  reboot. Reattach a configured data volume and verify that its node state
  is retained.
- [ ] Test LM Studio model discovery over the loopback relay and confirm
  direct Ethernet SSH and Wi-Fi still work.
- [ ] Open Agent Angi on HDMI, replay the welcome animation and confirm
  the redraw rate drops when it settles.
