"""Qualify catalogue apps against the running ANGI device."""
import os
import platform
from pathlib import Path

import app_native
import app_tailscale
from app_store import AppError

ARCHITECTURES = {'aarch64': 'arm64', 'x86_64': 'amd64'}


def architecture():
    return ARCHITECTURES.get(platform.machine())


def steam_installed():
    client = Path(f'/var/lib/agx-data/agx-opencode-users/{os.getuid()}/steam-beta')
    return all(path.is_file() and os.access(path, os.X_OK) for path in (
        Path('/usr/bin/steam'), client / '.local/share/Steam/steamrtarm64/steam',
    ))


def unavailable(app):
    if app.id == 'tailscale':
        return app_tailscale.unavailable()
    if app.id == 'steam':
        return '' if steam_installed() else 'Steam Beta is unavailable for this account.'
    if not app.native:
        return '' if architecture() == 'arm64' else 'This release is built for 64-bit ARM Linux.'
    try:
        app_native.resolve(app.id)
    except app_native.MissingPackage as error:
        return {
            'blender': 'No Blender Wayland package for this ANGI build.',
            'chromium': 'No Chromium Wayland package for this ANGI build.',
            'vscode': 'No ANGI Buildroot package for the VS Code desktop runtime.',
            'vlc': 'No VLC Wayland package for this ANGI build.',
        }.get(app.id, str(error))
    except AppError as error:
        return str(error)
    return ''
