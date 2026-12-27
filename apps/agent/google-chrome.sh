#!/bin/sh
set -eu
root=/opt/google/chrome
export GDK_BACKEND=wayland
export CHROME_VERSION_EXTRA=stable
export LD_LIBRARY_PATH="$root/lib"
exec "$root/chrome" --ozone-platform=wayland --disable-setuid-sandbox "$@"
