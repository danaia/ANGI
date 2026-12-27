#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
BOARD=${BOARD:-orin-nano-super}
ACTION=${1:-build}
case "$ACTION" in
    prepare|configure|dependencies|build|reference|check|agent-sdk|desktop) ;;
    *) echo "Usage: $0 {prepare|configure|dependencies|build|reference|check|agent-sdk|desktop}" >&2; exit 2 ;;
esac
if [[ "$BOARD" != orin-nano-super || $(uname -m) != x86_64 || $(id -u) == 0 ]]; then
    echo 'The Orin Nano Super build requires an unprivileged x86-64 Linux host.' >&2
    exit 2
fi
desktop_source=$ROOT
if [[ -n ${AGX_DESKTOP_SOURCE:-} ]]; then
    if [[ "$ACTION" != desktop ]]; then
        echo 'AGX_DESKTOP_SOURCE applies only to desktop builds.' >&2
        exit 2
    fi
    desktop_source=$(realpath -e -- "$AGX_DESKTOP_SOURCE")
    [[ $(git -C "$desktop_source" rev-parse --show-toplevel) == "$desktop_source" ]] || {
        echo 'AGX_DESKTOP_SOURCE must name the root of a Git checkout.' >&2
        exit 2
    }
fi

# The parent revision pins BitBake, OE-Core, meta-tegra and all other layers.
revision=114964005e09f3aa4545ff7a09c4763d006659a5
security_revision=3b3a25cf5d2dc252815b182daa0dbd6c9fb65d91
cache="$ROOT/.cache/yocto"
bsp="$cache/tegra-demo-distro"
security="$cache/meta-security"
mkdir -p -- "$cache"
if [[ -d "$cache/host-tools/usr/bin" ]]; then
    export PATH="$cache/host-tools/usr/bin:$PATH"
fi
(
    flock 9
    if [[ ! -d "$bsp/.git" ]]; then
        git init -q "$bsp"
        git -C "$bsp" remote add origin https://github.com/OE4T/tegra-demo-distro.git
    fi
    if [[ $(git -C "$bsp" rev-parse --verify HEAD 2>/dev/null || :) != "$revision" ]]; then
        git -C "$bsp" fetch --depth 1 origin "$revision"
        git -C "$bsp" checkout --detach "$revision"
    fi
    git -C "$bsp" submodule update --init --depth 1 --jobs 7
    if [[ "$ACTION" != reference && "$ACTION" != check ]]; then
        if [[ ! -d "$security/.git" ]]; then
            git init -q "$security"
            git -C "$security" remote add origin https://git.yoctoproject.org/meta-security
        fi
        if [[ $(git -C "$security" rev-parse --verify HEAD 2>/dev/null || :) != "$security_revision" ]]; then
            git -C "$security" fetch --depth 1 origin "$security_revision"
            git -C "$security" checkout --detach "$security_revision"
        fi
    fi
) 9>"$cache/bsp.lock"
[[ "$ACTION" == prepare ]] && exit 0

storage=${AGX_JETSON_STORAGE:-usb}
case "$storage" in
    usb) machine=angi-orin-nano-super-usb ;;
    nvme) machine=jetson-orin-nano-devkit-nvme ;;
    *) echo 'AGX_JETSON_STORAGE must be usb or nvme.' >&2; exit 2 ;;
esac
output=$(realpath -m -- "${AGX_BUILD_OUTPUT:-"$ROOT/output-$BOARD"}")
jobs=${JOBS:-6}
[[ "$jobs" =~ ^[1-9][0-9]*$ ]] || { echo 'JOBS must be a positive integer.' >&2; exit 2; }
recipe=angi-image-minimal
distro=tegrademo
builddir="$output/$storage"
if [[ "$ACTION" == reference ]]; then
    machine=jetson-orin-nano-devkit-nvme
    recipe=demo-image-reference
    distro=tegrademo-extended
    builddir="$output/reference"
fi
mkdir -p -- "$builddir"
exec 8>"$builddir/.angi-build.lock"
flock -n 8 || { echo "Another ANGI build is using $builddir." >&2; exit 1; }
deploy="$builddir/tmp/deploy/images/$machine"
bundle="$recipe-$machine.rootfs.tegraflash-tar.zst"
if [[ "$ACTION" == check ]]; then
    exec "$ROOT/scripts/flash-jetson.sh" --check "$deploy/$bundle"
fi
# Upstream setup uses unset variables as defaults and changes directory.
set +u
source "$bsp/setup-env" --machine jetson-orin-nano-devkit-nvme --distro "$distro" "$builddir"
set -u
{
    printf 'MACHINE = "%s"\n' "$machine"
    printf 'DL_DIR = "%s/downloads"\nSSTATE_DIR = "%s/sstate-cache"\n' "$cache" "$cache"
    printf '%s\n' 'BB_HASHSERVE_DB_DIR = "${SSTATE_DIR}"'
    printf 'BB_NUMBER_THREADS = "%s"\nPARALLEL_MAKE = "-j %s"\nBB_NUMBER_PARSE_THREADS = "4"\n' "$jobs" "$jobs"
    if [[ "$ACTION" == desktop ]]; then
        printf 'PARALLEL_MAKE:pn-agx-desktop = "-j %s"\n' "$jobs"
    fi
    if [[ "$recipe" == angi-image-minimal ]]; then
        printf '%s\n' 'EXTRA_IMAGE_FEATURES = ""'
        printf '%s\n' 'DISTRO_FEATURES:append = " alsa apparmor bluetooth ipv4 ipv6 opengl usbhost vfat wayland wifi"'
        printf '%s\n' 'PACKAGECONFIG:remove:pn-systemd = "apparmor"'
        printf '%s\n' 'SYSTEMD_AUTO_ENABLE:pn-apparmor = "disable"'
    fi
} > conf/auto.conf.tmp
if cmp -s conf/auto.conf.tmp conf/auto.conf; then
    rm conf/auto.conf.tmp
else
    mv -f conf/auto.conf.tmp conf/auto.conf
fi
if [[ "$recipe" == angi-image-minimal ]]; then
    for layer in "$security" "$ROOT/yocto/meta-angi"; do
        if ! grep -Fq "$layer" conf/bblayers.conf; then
            bitbake-layers add-layer "$layer"
        fi
    done
fi
if [[ "$recipe" == angi-image-minimal ]]; then
    # Cargo vendors both lockfiles before the network-isolated BitBake tasks run.
    if [[ "$ACTION" == desktop ]]; then
        desktop_tree() {
            PYTHONPATH="$ROOT/apps/agent" python3 -c 'import sys, releases; print(releases.tree_hash(sys.argv[1]))' "$desktop_source"
        }
        source_tree=$(desktop_tree)
    fi
    mkdir -p generated
    stage="$builddir/generated/source"
    AGX_RUST_PACKAGE_STAGE="$stage" AGX_RUST_PACKAGE_SOURCE="$desktop_source" \
        "$ROOT/scripts/prepare-rust-package.sh" --desktop > generated/vendor.log 2>&1 ||
        { tail -n 30 generated/vendor.log >&2; exit 1; }
    install -Dm0644 "$desktop_source/buildroot/board/agx/rootfs-overlay/etc/agx/wpa_supplicant.conf" \
        "$stage/config/wpa_supplicant.conf"
    tar --sort=name --mtime=@0 --owner=0 --group=0 -C "$stage" -cf - . |
        zstd -q -f -T0 -o generated/agx-source.tar.zst.tmp
    if cmp -s generated/agx-source.tar.zst.tmp generated/agx-source.tar.zst; then
        rm generated/agx-source.tar.zst.tmp
    else
        mv -f -- generated/agx-source.tar.zst.tmp generated/agx-source.tar.zst
    fi
    if [[ "$ACTION" != desktop ]]; then
        tar --sort=name --mtime=@0 --owner=0 --group=0 --exclude=tests \
            -C "$ROOT/apps/web" -cf - . | zstd -q -f -o generated/agx-web-source.tar.zst.tmp
        mv -f -- generated/agx-web-source.tar.zst.tmp generated/agx-web-source.tar.zst
    fi
    if [[ "$ACTION" == build || "$ACTION" == dependencies ]]; then
        "$ROOT/scripts/prepare-agent-harnesses.sh" "$builddir/generated/agx-harnesses-arm64.tar.gz"
    fi
fi

case "$ACTION" in
    configure) bitbake -p ;;
    dependencies) bitbake -g "$recipe" ;;
    desktop)
        bitbake -c package agx-desktop
        [[ $(desktop_tree) == "$source_tree" ]] || { echo 'The checkout changed during the desktop build. Run the build again.' >&2; exit 1; }
        packages=$(bitbake-getvar -q --value -r agx-desktop PKGDEST)
        artifact="$builddir/desktop/$source_tree"
        install -Dm0755 "$packages/agx-desktop/usr/bin/agx-gui" "$artifact/agx-gui"
        printf '%s\n' "$source_tree" > "$artifact/source-tree"
        (cd "$artifact" && sha256sum agx-gui source-tree > SHA256SUMS)
        printf 'Jetson desktop artifact: %s\n' "$artifact"
        ;;
    agent-sdk)
        bitbake agx-desktop gcc binutils pkgconf
        "$ROOT/scripts/prepare-jetson-agent-sdk.sh" "$builddir" "$builddir/agent-sdk"
        printf 'Jetson native agent SDK: %s/agent-sdk\n' "$builddir"
        ;;
    build|reference)
        # Finish independent work after a recipe fails so a retry can reuse it.
        bitbake -k "$recipe"
        test -s "$deploy/$bundle"
        (
            cd -- "$deploy"
            sha256sum -- "$bundle" > "$bundle.sha256"
            {
                git -C "$ROOT" rev-parse HEAD
                git -C "$bsp" rev-parse HEAD
                git -C "$bsp" submodule status
                if [[ "$recipe" == angi-image-minimal ]]; then
                    git -C "$security" rev-parse HEAD
                    sha256sum -- "$builddir/generated/agx-source.tar.zst" "$builddir/generated/agx-web-source.tar.zst" \
                        "$builddir/generated/agx-harnesses-arm64.tar.gz"
                fi
            } > "$bundle.revisions"
        )
        printf 'Jetson recovery bundle: %s/%s\n' "$deploy" "$bundle"
        ;;
esac
