#!/usr/bin/env bash
# Compile a Nano desktop source snapshot on a faster x86-64 Linux server.
# Usage: build-jetson-desktop-server.sh SOURCE TREE ARTIFACT
# The server is an SSH host name from AGX_BUILD_SERVER or .cache/yocto/build-server.
# Exit status 3 means the server cannot be used now; the caller may build locally instead.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
source_dir=$(realpath -e -- "$1") tree=$2 artifact=$3
[[ "$tree" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid source tree.' >&2; exit 2; }
unavailable() { echo "Build server not used: $*" >&2; exit 3; }

server=${AGX_BUILD_SERVER:-$(cat "$root/.cache/yocto/build-server" 2>/dev/null || true)}
[[ "$server" =~ ^[A-Za-z0-9][A-Za-z0-9._@-]*$ ]] || unavailable 'no server is configured.'
minimum_gb=11
ssh_command=(ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=6)
remote=("${ssh_command[@]}" "$server")

# The recipe's own compile script supplies the exact toolchain paths and flags.
output=$(realpath -m -- "${AGX_BUILD_OUTPUT:-"$root/output-orin-nano-super"}")
works=("$output"/nvme/tmp/work/*/agx-desktop/*/temp/run.do_compile)
[[ ${#works[@]} == 1 && -e ${works[0]} ]] || unavailable 'build the desktop once on this workstation first.'
work=${works[0]%/temp/run.do_compile}
state="$root/.cache/nano-server"
mkdir -p "$state"
exec 9> "$state/lock"
flock -n 9 || unavailable 'another server build is running.'
{
    grep -E '^export ' "${works[0]}"
    echo 'export PATH="$PATH:/usr/bin:/bin"'
    awk '/^agx_cargo_build\(\)/ {inside=1} inside && /^}/ {exit} inside && /^ +export / {print}' "${works[0]}"
} > "$state/environment"
grep -q CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER "$state/environment" || unavailable 'the recipe environment changed.'

facts=$("${remote[@]}" 'printf "%s %s %s\n" "$(uname -m)" "$(nproc)" "$(awk "/MemAvailable/ {print int(\$2/1048576)}" /proc/meminfo)"') \
    || unavailable "$server did not answer."
read -r machine threads memory <<< "$facts"
[[ "$machine" == x86_64 && "$threads" =~ ^[0-9]+$ && "$memory" =~ ^[0-9]+$ ]] || unavailable "unexpected answer from $server."
(( memory >= minimum_gb )) || unavailable "$server has $memory GB of memory free and the build needs $minimum_gb GB."

started=$SECONDS
AGX_RUST_PACKAGE_STAGE="$state/stage" AGX_RUST_PACKAGE_SOURCE="$source_dir" AGX_RUST_PACKAGE_REUSE_VENDOR=1 \
    "$root/scripts/prepare-rust-package.sh" --desktop > "$state/vendor.log" 2>&1 || { tail -n 20 "$state/vendor.log" >&2; exit 1; }
"${remote[@]}" "mkdir -p -- '$work/build' '$work/sources/source' ~/angi-build/nano-desktop"
rsync_shell="${ssh_command[*]}"
# Paths must match on both machines: the compiler wrappers and sysroots use absolute paths.
rsync -aH -e "$rsync_shell" "$work/recipe-sysroot" "$work/recipe-sysroot-native" "$server:$work/"
rsync -a --exclude=/target -e "$rsync_shell" "$work/build/" "$server:$work/build/"
# Compare contents and leave times alone, so Cargo rebuilds only what changed.
rsync -rlpc --delete --exclude=/config -e "$rsync_shell" "$state/stage/" "$server:$work/sources/source/"
rsync -a -e "$rsync_shell" "$state/environment" "$server:angi-build/nano-desktop/environment"
printf 'Source is on %s after %s seconds. Compiling with %s threads.\n' "$server" "$((SECONDS - started))" "$threads"

jobs=$(( threads > 24 ? 24 : threads ))
"${remote[@]}" "systemd-run --user --pipe --wait --quiet -p MemoryMax=20G -p Nice=5 bash -s" <<EOF
set -euo pipefail
source ~/angi-build/nano-desktop/environment
export CARGO_TARGET_DIR=~/angi-build/nano-desktop/target CARGO_INCREMENTAL=1
cd '$work/sources/source'
cargo build --release --offline --locked --jobs $jobs --target aarch64-unknown-linux-gnu \\
    --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland
aarch64-oe4t-linux-strip --remove-section=.comment --remove-section=.note \\
    -o ~/angi-build/nano-desktop/agx-gui "\$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/agx-gui"
EOF

expected=$("${remote[@]}" 'sha256sum < ~/angi-build/nano-desktop/agx-gui' | cut -d ' ' -f 1)
rsync -z -e "$rsync_shell" "$server:angi-build/nano-desktop/agx-gui" "$state/agx-gui"
[[ "$expected" =~ ^[0-9a-f]{64}$ && $(sha256sum "$state/agx-gui" | cut -d ' ' -f 1) == "$expected" ]] || {
    echo 'The desktop from the server did not arrive intact.' >&2; exit 1; }
file -b "$state/agx-gui" | grep -q 'ARM aarch64' || { echo 'The server did not produce an ARM64 desktop.' >&2; exit 1; }
install -Dm0755 "$state/agx-gui" "$artifact/agx-gui"
printf '%s\n' "$tree" > "$artifact/source-tree"
(cd "$artifact" && sha256sum agx-gui source-tree > SHA256SUMS)
printf 'Server build took %s seconds.\n' "$((SECONDS - started))"
