#!/usr/bin/env bash
# Make a common ARM64 payload for Jetson Yocto, Pi Buildroot, and development updates.
set -euo pipefail
if [[ $# != 1 ]]; then
    echo "Usage: $0 OUTPUT.tar.gz" >&2
    exit 2
fi
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
output=$(realpath -m -- "$1")
cache=${AGX_HARNESS_CACHE:-"$root/.cache/agent-harnesses"}
mkdir -p "$cache" "$(dirname -- "$output")"
cache=$(realpath -- "$cache")
exec 9>"$cache/build.lock"
flock 9
key=$(sha256sum "$0" | cut -c1-16)
bundle=$cache/agx-harnesses-arm64-$key.tar.gz

if [[ ! -s $bundle ]]; then
    scratch=$(mktemp -d "$cache/.assemble.XXXXXXXX")
    trap 'rm -rf -- "$scratch"' EXIT
    fetch() {
        local file=$1 url=$2 digest=$3
        if [[ ! -f $cache/$file ]] ||
            ! printf '%s  %s\n' "$digest" "$cache/$file" | sha256sum -c --status; then
            curl -fsSL --retry 2 "$url" -o "$scratch/$file"
            printf '%s  %s\n' "$digest" "$scratch/$file" | sha256sum -c --status
            mv -f "$scratch/$file" "$cache/$file"
        fi
    }
    pi=pi-linux-arm64.tar.gz
    hermes_rev=b6b53c69a6ed49cb099cf1bfe76b5e6edd718e5a
    hermes=hermes-agent-$hermes_rev.tar.gz
    python=cpython-3.12.16+20261124-aarch64-unknown-linux-gnu-install_only_stripped.tar.gz
    uv_version=0.13.8
    case $(uname -m) in
        x86_64) uv_hash=5acfd9177cfecf0bf87578f059728215ccc884388988f55f7a65041b57387d91 ;;
        aarch64) uv_hash=74f2f5c6024d397481db228db8fc25eed420db192243f88438c118e7e013e585 ;;
        *) echo 'Building ANGI harnesses requires Linux x86-64 or ARM64.' >&2; exit 1 ;;
    esac
    uv_target=uv-$(uname -m)-unknown-linux-gnu

    fetch "$pi" "https://github.com/earendil-works/pi/releases/download/v1.8.0/$pi" \
        028f26cc2d025091b994193660d5dc08ad50a71b4ec14928661ae3c9ab6e2f9e
    fetch pi-1.8.0-LICENSE https://raw.githubusercontent.com/earendil-works/pi/v1.8.0/LICENSE \
        4780a6e9d4b2213784027092b8f305d49059728495fab1ddb93f3c6fb8b283c7
    fetch "$hermes" "https://codeload.github.com/NousResearch/hermes-agent/tar.gz/$hermes_rev" \
        128d28a8717ab136ab8cd509b2166627f417c9a360e24850113ffae224f1a3bb
    fetch "$python" "https://github.com/astral-sh/python-build-standalone/releases/download/20261124/$python" \
        518e24b37e356775d82d5609cd9d48e27e211381a39ae416381ba696bf76c25c
    fetch "$uv_target-$uv_version.tar.gz" "https://github.com/astral-sh/uv/releases/download/$uv_version/$uv_target.tar.gz" \
        "$uv_hash"

    payload=$scratch/payload
    runtime=$payload/usr/libexec/agx-harnesses
    mkdir -p "$payload/usr/bin" "$runtime/hermes/"{source,site}
    tar -xzf "$cache/$pi" -C "$runtime"
    install -m644 "$cache/pi-1.8.0-LICENSE" "$runtime/pi/LICENSE"
    tar -xzf "$cache/$python" -C "$runtime/hermes"
    # The bundled interpreter is a runtime, with no C development files.
    find "$runtime/hermes/python" -type f -name '*.a' -delete
    find "$runtime/hermes/python/lib" -maxdepth 1 -type l -name 'libpython3.12.so' -delete
    find "$runtime/hermes/python/lib/python3.12/lib-dynload" -type f -name '_crypt.*.so' -delete
    tar -xzf "$cache/$uv_target-$uv_version.tar.gz" -C "$scratch" "$uv_target/uv"

    # Keep the upstream CLI, its assets and bundled plugins. Build and docs trees are separate.
    tar -xzf "$cache/$hermes" --strip-components=1 -C "$runtime/hermes/source" \
        --exclude='*/tests' --exclude='*/apps' --exclude='*/website' --exclude='*/evals' \
        --exclude='*/contributors' --exclude='*/.github' --exclude='*/optional-skills' --exclude='*/docker'
    uv=$scratch/$uv_target/uv
    "$uv" --no-config export --project "$runtime/hermes/source" --frozen --no-default-groups \
        --no-emit-project --format requirements-txt --no-header >"$scratch/requirements.txt"
    "$uv" --no-config --no-python-downloads pip install --python "$(command -v python3)" \
        --target "$runtime/hermes/site" --python-version 3.12 --python-platform aarch64-manylinux_2_28 \
        --link-mode copy --require-hashes --only-binary :all: -r "$scratch/requirements.txt"
    # These generated entry points refer to the build host's Python. ANGI supplies its own entry point.
    rm -rf -- "$runtime/hermes/site/bin"
    ln -s ../libexec/agx-harnesses/pi/pi "$payload/usr/bin/pi"
    cat >"$payload/usr/bin/hermes" <<'HERMES'
#!/bin/sh
runtime=/usr/libexec/agx-harnesses/hermes
export PYTHONPATH="$runtime/source:$runtime/site"
export PYTHONDONTWRITEBYTECODE=1 PYTHONSAFEPATH=1 PYTHONNOUSERSITE=1
# Herdr and Agent Angi can identify the named entry point after exec.
exec "$runtime/python/bin/python3.12" "$runtime/hermes" "$@"
HERMES
    cat >"$runtime/hermes/hermes" <<'PYTHON'
from hermes_cli.main import main

if __name__ == "__main__":
    raise SystemExit(main())
PYTHON
    chmod 755 "$payload/usr/bin/hermes"
    tar --sort=name --mtime=@0 --owner=0 --group=0 -C "$payload" -cf - usr |
        gzip -n -1 >"$scratch/bundle.tar.gz"
    mv "$scratch/bundle.tar.gz" "$bundle"
fi

if [[ ! -f $output ]] || ! cmp -s "$bundle" "$output"; then
    temporary=$(mktemp "$output.XXXXXXXX")
    cp "$bundle" "$temporary"
    mv -f "$temporary" "$output"
fi
