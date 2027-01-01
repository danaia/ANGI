#!/bin/bash
set -euo pipefail
# A build must never starve the desktop it runs beside: run at the lowest priority and leave one core free.
if [[ -z ${ANGI_BUILD_NICE:-} ]]; then
    export ANGI_BUILD_NICE=1
    if command -v nice >/dev/null; then
        exec nice -n 19 "$0" "$@"
    fi
    exec /usr/bin/python3 -I -c 'import os, sys; os.nice(19); os.execv(sys.argv[1], sys.argv[1:])' "$0" "$@"
fi
source /usr/share/agx/agent/sdk-env.sh
cores=$(nproc 2>/dev/null || echo 2)
export CARGO_BUILD_JOBS=${AGX_NATIVE_SDK_JOBS:-$(( cores > 1 ? cores - 1 : 1 ))}
umask 077
build_store=${CARGO_HOME%/cargo}
mkdir -m700 -- "$build_store" 2>/dev/null || true
[[ -d $build_store && -O $build_store && ! -L $build_store ]] || { echo 'Unsafe ANGI build storage.' >&2; exit 1; }
chmod 700 "$build_store"
cd /var/lib/agx-data/angi-dev

publish_build_notice() {
    local stat token marker
    stat=$(cat "/proc/$$/stat") || return
    # Field 22 is the process start time. Strip the parenthesized command first.
    token=$(awk '{print $20}' <<< "${stat##*) }") || return
    [[ "$token" =~ ^[0-9]+$ ]] || return
    mkdir -p -- "$build_store/build-notices" || return
    notice="$build_store/build-notices/$$"
    marker=$(mktemp "$build_store/build-notices/.notice.XXXXXX") || return
    if ! { printf '%s\n' "$token" > "$marker" && mv -f -- "$marker" "$notice"; }; then
        rm -f -- "$marker"
        return 1
    fi
    trap 'rm -f -- "$notice"' EXIT
}

export CARGO_INCREMENTAL=1

# A matching stamp means a prior build succeeded with these inputs. A missing
# stamp does not imply that Cargo has to rebuild all the dependencies.
warm_stamp=$CARGO_TARGET_DIR/release/.angi-gui-deps
warm_key=
if [[ ${1:-} == gui ]]; then
    warm_key=$( { cat crates/agx-gui/Cargo.lock crates/agx-gui/Cargo.toml; rustc -V; } 2>/dev/null | sha256sum | cut -c1-16)
    if [[ $(cat "$warm_stamp" 2>/dev/null || true) != "$warm_key" ]]; then
        echo 'angi-build: no recent desktop build matches this manifest and compiler. Cargo will reuse any compatible artifacts.' >&2
    fi
fi
if [[ ${1:-} == gui || ${1:-} == cli ]] && [[ -z ${ANGI_BUILD_WARM_CACHE:-} ]]; then
    publish_build_notice || true
fi
# A device with a build server configured compiles the desktop there: ~/.config/agx/build-server holds the
# address (`host`), a build-only key (`key`) and the pinned host key (`.ssh/known_hosts`).
# Writes the result to $2. Returns 3 when the server cannot be used, so the caller compiles here instead.
server_build() {
    local home server host status result=$2
    home=$(getent passwd "$(id -u)" 2>/dev/null | cut -d: -f6) || home=
    server=${home:-$HOME}/.config/agx/build-server
    [[ -z ${ANGI_BUILD_LOCAL:-} && -r $server/host && -r $server/key ]] && command -v dbclient >/dev/null || return 3
    read -r host < "$server/host"
    [[ $host =~ ^[a-z0-9_-]+@[A-Za-z0-9.-]+$ ]] || return 3
    /usr/bin/python3 -I -c 'import socket, sys; socket.create_connection((sys.argv[1], 22), 4).close()' "${host#*@}" 2>/dev/null || {
        echo 'angi-build: the build server did not answer. Building on this device.' >&2
        return 3
    }
    echo 'angi-build: building on the build server. Set ANGI_BUILD_LOCAL=1 to build on this device.' >&2
    status=0
    tar -czf - --exclude target Cargo.toml Cargo.lock rust-toolchain.toml crates brand apps/agent/apps.json \
        apps/agent/skills/angi-os/manifest.json buildroot/board/agx/rootfs-overlay/etc/agx/dhcp-usb.conf |
        HOME=$server dbclient -T -K 15 -i "$server/key" "$host" "$1" > "$result" || status=$?
    if (( status == 3 || status == 255 )); then
        echo 'angi-build: the build server could not take this build. Building on this device.' >&2
        return 3
    fi
    return "$status"
}

offloaded=3
server_result=$CARGO_TARGET_DIR/release/.server-result
case "${1:-}" in
    gui|gui-check) mkdir -p "${server_result%/*}"
        offloaded=0; server_build "$1" "$server_result" || offloaded=$? ;;
    gui-test)
        mode=gui-test; filters=()
        for argument in "${@:2}"; do
            case $argument in
                --release) mode=gui-test-release ;;
                --) ;;
                *) filters+=("$argument") ;;
            esac
        done
        mkdir -p "${server_result%/*}"
        offloaded=0; server_build "$mode" "$server_result" || offloaded=$? ;;
esac
if (( offloaded != 3 )); then
    (( offloaded == 0 )) || { rm -f -- "$server_result"; exit "$offloaded"; }
    [[ $1 == gui-check ]] && { rm -f -- "$server_result"; exit 0; }
    # Unpacking checks that the transfer is complete; then require a 64-bit ARM program.
    mv -f -- "$server_result" "$server_result.gz"
    gzip -df "$server_result.gz" && /usr/bin/python3 -I -c '
import sys
head = open(sys.argv[1], "rb").read(20)
sys.exit(not (head[:5] == b"\x7fELF\x02" and head[18:20] == b"\xb7\x00"))' "$server_result" || {
        rm -f -- "$server_result" "$server_result.gz"; echo 'angi-build: the build server returned an invalid file.' >&2; exit 1; }
    chmod 755 "$server_result"
    if [[ $1 == gui ]]; then
        mv -f -- "$server_result" "$CARGO_TARGET_DIR/release/agx-gui"
        exit 0
    fi
    mv -f -- "$server_result" "$CARGO_TARGET_DIR/release/.server-test"
    cd crates/agx-gui
    "$CARGO_TARGET_DIR/release/.server-test" "${filters[@]}"
    exit
fi
# Libraries added since the SDK was installed are in the account's own vendor folder, which links to the rest.
libraries=()
if [[ -d $CARGO_HOME/desktop-vendor ]]; then
    libraries=(--config "source.vendored-sources.directory=\"$CARGO_HOME/desktop-vendor\"")
fi
case "${1:-}" in
    cli) cargo build "${libraries[@]}" --locked --release -p agx-cli ;;
    gui) cargo build "${libraries[@]}" --locked --release --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland
         [[ -n $warm_key ]] && printf '%s\n' "$warm_key" > "$warm_stamp" ;;
    gui-check) cargo check "${libraries[@]}" --offline --locked --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland ;;
    test) cargo test "${libraries[@]}" --locked --workspace -- --test-threads=1 ;;
    gui-test) shift; cargo test "${libraries[@]}" --locked --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland "$@" ;;
    env) echo /usr/share/agx/agent/sdk-env.sh ;;
    *) echo 'Usage: angi-build {cli|gui|gui-check|test|gui-test [FILTER]|env}' >&2; exit 2 ;;
esac
