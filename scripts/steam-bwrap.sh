#!/bin/sh
set -eu

bwrap=/usr/libexec/angi-steam-xwayland/bwrap
if [ -x "/run/host$bwrap" ]; then
    # The game runtime's bubblewrap probe uses the client runtime's linker and cache.
    exec "/run/host$bwrap" \
        --ro-bind /run/host/usr/lib /run/host/usr/lib \
        --ro-bind-try /var/pressure-vessel/ldso /var/pressure-vessel/ldso "$@"
fi
exec "$bwrap" "$@"
