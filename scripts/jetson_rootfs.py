#!/usr/bin/env python3
"""Read the packed Jetson root filesystem without mounting it."""
import argparse
from pathlib import Path
import posixpath
import re
import subprocess
import sys


def read_file(image, path, limit=None):
    command = ["debugfs", "-R", f"cat {path}", str(image)]
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
        if limit is None:
            data, _ = process.communicate()
        else:
            data = process.stdout.read(limit)
            # Close the pipe to avoid reading entire native binaries from ext4.
            process.stdout.close()
            process.wait()
    return data


def stat(image, path):
    command = ["debugfs", "-R", f"stat {path}", str(image)]
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True)
    return result.stdout


def resolve_file(image, path):
    """Resolve the short relative or absolute links used by runtime packages."""
    visited = set()
    while path not in visited and len(visited) < 16:
        visited.add(path)
        info = stat(image, path)
        if b"Type: symlink" not in info:
            return path
        target = re.search(rb'^Fast link dest: "([a-zA-Z0-9_./+-]+)"$', info, re.MULTILINE)
        if not target:
            raise ValueError(f"unsupported packed symlink at {path}")
        path = posixpath.normpath(posixpath.join(posixpath.dirname(path), target[1].decode("ascii")))
    raise ValueError(f"packed symlink resolution exceeded its limit at {path}")


def verify(image):
    programs = (
        "/usr/bin/agx",
        "/usr/bin/agx-gui",
        "/usr/bin/angi-root",
        "/usr/bin/pi",
        "/usr/libexec/agx-harnesses/hermes/python/bin/python3.12",
        "/usr/bin/kmscube",
        "/usr/bin/pactl",
        "/usr/bin/weston",
        "/usr/sbin/agx-init",
        "/usr/sbin/agx-netd",
        "/usr/sbin/agx-securityd",
        "/usr/sbin/agx-bluetoothd",
        "/usr/libexec/agx-web",
        "/usr/libexec/agx-web-smoke",
        "/usr/libexec/agx-agent/whisper-cli",
        "/usr/lib/libEGL_nvidia.so.0",
        "/usr/lib/libcuda.so.1",
        "/usr/lib/gbm/nvidia-drm_gbm.so",
        "/usr/lib/libweston-15/drm-backend.so",
        "/usr/lib/libweston-15/vnc-backend.so",
        "/usr/lib/weston/desktop-shell.so",
    )
    for path in programs:
        header = read_file(image, resolve_file(image, path), 20)
        if len(header) != 20 or header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\xb7\0":
            raise ValueError(f"expected a packed ARM64 ELF file at {path}")
    admin = re.search(rb"^agx-admin:[^:\n]*:([0-9]+):", read_file(image, "/etc/group"), re.MULTILINE)
    helper = stat(image, "/usr/bin/angi-root")
    if (admin is None or b"Type: regular" not in helper or not re.search(rb"\bMode:\s+0*4750\b", helper)
            or not re.search(rb"\bUser:\s+0\s+Group:\s+" + admin[1] + rb"\b", helper)):
        raise ValueError("angi-root must be a root-owned setuid executable for agx-admin")

    required = (
        "/boot/extlinux/extlinux.conf",
        "/etc/pulse/agx-system-udev.pa",
        "/usr/share/glvnd/egl_vendor.d/10-nvidia.json",
        "/usr/share/agx/wayland/weston.ini",
        "/usr/bin/hermes",
        "/usr/libexec/agx-harnesses/hermes/hermes",
        "/usr/libexec/agx-agent/swarm_checks.py",
        "/usr/libexec/agx-agent/browser_smoke.py",
        "/usr/libexec/agx-agent/acceptance_plan.py",
        "/usr/libexec/agx-agent/compaction_memory.py",
        "/usr/share/agx/agent/profiles/compaction-memory.js",
        "/usr/share/agx/agent/profiles/pi-lookup-guard.mjs",
        "/usr/share/agx/agent/profiles/pi-workflow-checkpoint.mjs",
        "/usr/libexec/agx-agent/os_workflow.py",
        "/usr/libexec/agx-agent/pi_os_workflow.py",
        "/usr/libexec/agx-agent/pi_lookup_guard.py",
        "/usr/share/agx/agent/profiles/builder-reasoning.js",
        "/usr/share/agx/agent/profiles/coordination-reasoning.js",
    )
    for path in required:
        if not read_file(image, path):
            raise ValueError(f"missing packed file {path}")

    for host_key in (
        "/etc/dropbear/dropbear_ed25519_host_key",
        "/etc/dropbear/dropbear_rsa_host_key",
        "/var/lib/dropbear/dropbear_ed25519_host_key",
        "/var/lib/dropbear/dropbear_rsa_host_key",
        "/etc/ssh/ssh_host_ed25519_key",
        "/etc/ssh/ssh_host_rsa_key",
    ):
        if stat(image, host_key).startswith(b"Inode:"):
            raise ValueError(f"public image contains an SSH host key at {host_key}")
    if stat(image, "/root/.ssh/authorized_keys").startswith(b"Inode:"):
        raise ValueError("public image contains root SSH login keys")
    shadow = read_file(image, "/etc/shadow").splitlines()
    if not any(line.startswith((b"root:!", b"root:*")) for line in shadow):
        raise ValueError("public image must have a locked root password")
    policy = read_file(image, "/etc/agx/security.conf").splitlines()
    if set(policy) != {b"ethernet=closed", b"usb=closed"}:
        raise ValueError("public image must start with wired SSH closed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    if not args.image.is_file():
        parser.error("expected the packed ANGI ext4 root filesystem")
    try:
        verify(args.image)
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        sys.exit(f"Jetson root filesystem verification failed: {error}")
    print("Verified packed ARM64 runtime, NVIDIA graphics and CUDA, and first-boot SSH defaults.")


if __name__ == "__main__":
    main()
