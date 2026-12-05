#!/bin/sh
# Tailscale for ANGI, supervised by agx-init.
#
# Userspace networking only: the kernel has no TUN device, and nothing here changes routes, DNS
# or firewall rules, so SSH and the Pi's own networking are untouched. The node is logged in with
# shields up, so nothing on the tailnet can connect in (the desktop VNC listens on loopback
# without a password and must not become reachable). The only use is outbound: a loopback relay
# (see inetd.conf) carries Agent Angi's LM Studio traffic to its tailnet address.
socket=/run/tailscale/tailscaled.sock
relay_pid=/run/tailscale/relay.pid
local_base=/var/lib/agx-tailscale
data_base=/var/lib/agx-data/tailscale
base=$local_base
if mountpoint -q /var/lib/agx-data &&
    { [ -f "$data_base/state/tailscaled.state" ] || [ ! -f "$local_base/state/tailscaled.state" ]; }; then
    base=$data_base
fi
umask 077
for directory in "$base" "$base/state" "$base/config" /run/tailscale; do
    [ ! -L "$directory" ] || exit 1
done
mkdir -p "$base/state" "$base/config" /run/tailscale || exit 1
chown 0:0 "$base" "$base/state" && chmod 0755 "$base" && chmod 0700 "$base/state" || exit 1
# The operator needs to reach the socket after the boot supervisor starts it.
chown 0:agx-admin /run/tailscale "$base/config" &&
    chmod 0750 /run/tailscale && chmod 2770 "$base/config" || exit 1
printf '%s\n' "$base" > /run/tailscale/storage.new &&
    chmod 0640 /run/tailscale/storage.new && chgrp agx-admin /run/tailscale/storage.new &&
    mv -f /run/tailscale/storage.new /run/tailscale/storage || exit 1

relay=''
if [ "${AGX_TAILSCALE_SYSTEMD:-0}" != 1 ]; then
    [ -r "$relay_pid" ] && kill "$(cat "$relay_pid")" 2>/dev/null
    inetd -f /usr/libexec/agx-tailscale/inetd.conf &
    relay=$!
    echo "$relay" > "$relay_pid"
fi
/usr/sbin/tailscaled --tun=userspace-networking --state="$base/state/tailscaled.state" --socket="$socket" &
daemon=$!
# Setup may create the first administrator after the daemon has started.
(
    set_preferences() {
        /usr/bin/tailscale --socket="$socket" set --shields-up=true --accept-dns=false --accept-routes=false "$@"
    }
    while ! set_preferences 2>/dev/null; do sleep 1; done
    while :; do
        gid=$(awk -F: '$1 == "agx-admin" { print $3; exit }' /etc/group)
        operator=$(awk -F: -v gid="$gid" '$3 >= 1000 && $4 == gid { print $1; exit }' /etc/passwd)
        if [ -n "$operator" ] && set_preferences --operator="$operator" 2>/dev/null; then
            break
        fi
        sleep 1
    done
) &
configure=$!
trap 'kill "$daemon" "$configure" ${relay:+"$relay"} 2>/dev/null' TERM INT
wait "$daemon"
status=$?
kill "$configure" ${relay:+"$relay"} 2>/dev/null
exit "$status"
