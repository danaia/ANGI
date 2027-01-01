#!/usr/bin/env bash
# Build the development Nano desktop from its current source on the build server, or on this workstation.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

install=false
reuse=false
local_build=false
while (( $# )); do
    case "$1" in
        --install) install=true ;;
        --reuse) reuse=true ;;
        --local) local_build=true ;;
        *) echo "Usage: $0 [--install] [--reuse] [--local]" >&2; exit 2 ;;
    esac
    shift
done

credentials="$root/.cache/yocto/nano"
destination=root@10.78.0.3
ssh_options=(
    -i "$credentials/ethernet-update-ed25519" -o IdentitiesOnly=yes
    -o UserKnownHostsFile="$credentials/ethernet-known-hosts" -o StrictHostKeyChecking=yes
    -o BatchMode=yes -o BindAddress=10.78.0.1 -o ConnectTimeout=5
)
route=$(ip -o route get 10.78.0.3)
[[ " $route " == *" dev enp1s0 "* && " $route " == *" src 10.78.0.1 "* ]] || {
    echo 'The Nano Ethernet route is unavailable.' >&2
    exit 1
}
identity=$(ssh "${ssh_options[@]}" "$destination" 'printf "%s %s\n" "$(hostname)" "$(uname -m)"')
[[ "$identity" == 'nano aarch64' ]] || { echo "Unexpected Nano identity $identity." >&2; exit 1; }

snapshot=$(ssh "${ssh_options[@]}" "$destination" 'su -s /bin/bash dana -c "cd /var/lib/agx-data/angi-dev && PYTHONPATH=/usr/libexec/agx-agent python3 - '"$install"'"' <<'PY'
import contextlib, sys
import releases
# Only an install needs the update slot; a build for review can run beside another update.
with releases.update_lock() if sys.argv[1] == "true" else contextlib.nullcontext():
    reason = releases.guard()
    if reason:
        raise SystemExit(reason)
    print(releases.installed(), releases.tree_hash())
PY
)
read -r previous tree extra <<< "$snapshot"
[[ "$previous" =~ ^agx-gui\.[0-9a-f]{16}$ && "$tree" =~ ^[0-9a-f]{40}$ && -z "$extra" ]] || {
    echo 'The Nano did not return a verified desktop source snapshot.' >&2
    exit 1
}

stage=$(mktemp -d "$credentials/desktop-source.XXXXXX")
remote_stage=
cleanup() {
    if [[ -n "$remote_stage" ]]; then
        ssh "${ssh_options[@]}" "$destination" "rm -f -- '$remote_stage/agx-gui' '$remote_stage/source.tar'; rmdir -- '$remote_stage'" || true
    fi
    rm -rf -- "$stage"
}
trap cleanup EXIT
ssh "${ssh_options[@]}" "$destination" "git -c safe.directory=/var/lib/agx-data/angi-dev -C /var/lib/agx-data/angi-dev archive --format=tar '$tree'" > "$stage/source.tar"
mkdir "$stage/source"
PYTHONPATH="$root/apps/agent" python3 - "$stage" "$tree" <<'PY'
from pathlib import Path
import sys
import gui_deploy, releases
stage = Path(sys.argv[1])
source = stage / "source"
gui_deploy.extract_source(stage / "source.tar", source)
releases.git("init", "-q", source=source)
if releases.tree_hash(source) != sys.argv[2]:
    raise SystemExit("The workstation source did not match the Nano snapshot.")
PY

output=$(realpath -m -- "${AGX_BUILD_OUTPUT:-"$root/output-orin-nano-super"}")
artifact="$output/nvme/desktop/$tree"
verify_artifact() {
    local -a checksums
    [[ -f "$artifact/source-tree" && $(cat "$artifact/source-tree") == "$tree" &&
       -f "$artifact/SHA256SUMS" ]] || return 1
    mapfile -t checksums < "$artifact/SHA256SUMS"
    [[ ${#checksums[@]} == 2 &&
       ${checksums[0]} =~ ^[0-9a-f]{64}[[:space:]]+agx-gui$ &&
       ${checksums[1]} =~ ^[0-9a-f]{64}[[:space:]]+source-tree$ ]] || return 1
    (cd "$artifact" && sha256sum --strict -c SHA256SUMS)
}
if $reuse && verify_artifact; then
    printf 'Reusing the verified desktop for Nano source %s.\n' "$tree"
else
    started=$SECONDS
    status=3
    if ! $local_build; then
        status=0
        "$root/scripts/build-jetson-desktop-server.sh" "$stage/source" "$tree" "$artifact" || status=$?
    fi
    if (( status == 3 )); then
        BOARD=orin-nano-super AGX_JETSON_STORAGE=nvme AGX_DESKTOP_SOURCE="$stage/source" \
            "$root/scripts/build-yocto.sh" desktop
    elif (( status )); then
        exit "$status"
    fi
    verify_artifact || { echo 'The desktop artifact could not be verified.' >&2; exit 1; }
    printf 'Desktop build and verification took %s seconds.\n' "$((SECONDS - started))"
fi
if ! $install; then
    exit 0
fi

digest=$(sha256sum "$artifact/agx-gui" | cut -d ' ' -f 1)
remote_stage=$(ssh "${ssh_options[@]}" "$destination" 'mktemp -d /var/lib/agx-data/agx-gui/.desk-workstation.XXXXXX')
[[ "$remote_stage" =~ ^/var/lib/agx-data/agx-gui/\.desk-workstation\.[a-zA-Z0-9]+$ ]] || {
    remote_stage=
    echo 'The Nano returned an invalid desktop staging directory.' >&2
    exit 1
}
scp -O "${ssh_options[@]}" "$artifact/agx-gui" "$stage/source.tar" "$destination:$remote_stage/"
ssh "${ssh_options[@]}" "$destination" \
    "/usr/bin/python3 /usr/libexec/agx-agent/update.py deploy-gui '$remote_stage' '$digest' '$tree' '$previous' --same-checkout"
