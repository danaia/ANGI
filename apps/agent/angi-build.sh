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
case "${1:-}" in
    cli) cargo build --locked --release -p agx-cli ;;
    gui) cargo build --locked --release --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland
         [[ -n $warm_key ]] && printf '%s\n' "$warm_key" > "$warm_stamp" ;;
    gui-check) cargo check --offline --locked --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland ;;
    test) cargo test --locked --workspace -- --test-threads=1 ;;
    gui-test) shift; cargo test --locked --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland "$@" ;;
    env) echo /usr/share/agx/agent/sdk-env.sh ;;
    *) echo 'Usage: angi-build {cli|gui|gui-check|test|gui-test [FILTER]|env}' >&2; exit 2 ;;
esac
