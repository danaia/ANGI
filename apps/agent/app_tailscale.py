"""Catalogue adapter for the administrator-owned Tailscale installer."""
from pathlib import Path
import socket

from app_store import AppError

INSTALL_SOCKET = Path('/run/agx-tailscale-install.sock')
CLIENT = Path('/usr/bin/tailscale')
INTEGRATION = Path('/usr/libexec/agx-tailscale/run')
VERSION = INTEGRATION.with_name('version')


def installed():
    if not CLIENT.is_file() or not INTEGRATION.is_file():
        return None
    try:
        version = VERSION.read_text().strip()
    except OSError:
        version = 'System package'
    return {'tag': version, 'version': version, 'bins': ['tailscale'], 'update': ''}


def unavailable():
    if not installed() and not INSTALL_SOCKET.is_socket():
        return 'Tailscale is unavailable on this ANGI image.'
    return ''


def install(report):
    report.phase('installing', 'Installing the Tailscale service…')
    try:
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(30)
            connection.connect(str(INSTALL_SOCKET))
            with connection.makefile('rb') as response:
                if response.readline(64) != b'ok\n':
                    raise AppError('Tailscale could not be installed. Try again.')
    except OSError as error:
        raise AppError('The Tailscale installer could not be reached.') from error
    report.done('Tailscale is installed. Open Settings → Network to sign in.')
