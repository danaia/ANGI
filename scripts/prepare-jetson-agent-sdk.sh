#!/usr/bin/env bash
# Assemble an ARM64 native SDK from the same Yocto build as the installed image.
set -euo pipefail
shopt -s nullglob

if [[ $# != 2 || -e ${2:-} || -L ${2:-} ]]; then
    echo "Usage: $0 YOCTO_BUILD_DIRECTORY NEW_SDK_DIRECTORY" >&2
    exit 2
fi
build=$(realpath -e -- "$1")
destination=$(realpath -m -- "$2")
work=$build/tmp/work/aarch64-oe4t-linux
scratch=$(mktemp -d -- "$(dirname -- "$destination")/.angi-sdk.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
sdk=$scratch/sdk
mkdir -p "$sdk"/{bin,rust,sysroot,tools,tool-libs}

one_path() {
    if [[ $# != 1 || ! -e $1 ]]; then
        echo 'Missing or ambiguous Yocto SDK input. Build agx-desktop, gcc, binutils and pkgconf first.' >&2
        return 1
    fi
    printf '%s\n' "$1"
}

sysroot=$(one_path "$work"/agx-desktop/*/recipe-sysroot)
gcc_packages=$(one_path "$work"/gcc/*/packages-split)
binutils=$(one_path "$work"/binutils/*/packages-split/binutils)
binutils_lib=$(one_path "$work"/binutils/*/image/usr/lib)
pkgconf=$(one_path "$work"/pkgconf/*/image/usr)
cp -a "$sysroot/." "$sdk/sysroot/"
for package in gcc 'g++' cpp gcc-dev; do
    cp -a "$gcc_packages/$package/." "$sdk/tools/"
done
cp -a "$binutils/." "$sdk/tools/"
cp -a "$binutils_lib/"*.so* "$pkgconf/lib/"libpkgconf.so.* "$sdk/tool-libs/"
install -m755 "$pkgconf/bin/pkgconf" "$sdk/tools/usr/bin/pkgconf"
for dependency in libgmp10 libmpc3 libmpfr6; do
    package=$(one_path "$build"/tmp/deploy/rpm/aarch64/"$dependency"-[0-9]*.rpm)
    mkdir -p "$scratch/deps"
    bsdtar -xf "$package" -C "$scratch/deps"
done
cp -a "$scratch/deps/usr/lib/"*.so* "$sdk/tool-libs/"

while read -r component checksum; do
    distribution=$component-1.97.1-aarch64-unknown-linux-gnu
    archive=$distribution.tar.xz
    curl -fsSL --retry 2 "https://static.rust-lang.org/dist/$archive" -o "$scratch/$archive"
    printf '%s  %s\n' "$checksum" "$scratch/$archive" | sha256sum -c -
    tar -xf "$scratch/$archive" -C "$scratch"
    "$scratch/$distribution/install.sh" --prefix="$sdk/rust" --disable-ldconfig
done <<'RUST'
rustc b344b81f0cd4c2246c7da8b197fe7a339d7dd02bb15cb69b2524115d9c75224c
cargo 8f70bcaccea5ba4db187c3fd4d64e24592b4e16af513497201f5909d61691dbe
rust-std 46aed8e63186350004d8ec6afca798811e6530b514352e5a8a26f3dc4939b3be
RUST

for tool in as ld ar ranlib strip; do
    ln -s "aarch64-oe4t-linux-$tool" "$sdk/tools/usr/bin/$tool"
done
ln -s ../tools/usr/bin/ar "$sdk/bin/ar"
cat > "$sdk/bin/cc" <<'CC'
#!/bin/bash
set -euo pipefail
base=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
tools=$base/tools/usr/bin
sysroot=$base/sysroot
export PATH="$tools:$PATH"
export LD_LIBRARY_PATH="$base/tool-libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
if [[ ${0##*/} == c++ ]]; then
    version=$("$tools/aarch64-oe4t-linux-g++" -dumpfullversion)
    headers=$sysroot/usr/include/c++/$version
    exec "$tools/aarch64-oe4t-linux-g++" --sysroot="$sysroot" -B"$tools/" \
        -isystem "$headers" -isystem "$headers/aarch64-oe4t-linux" "$@"
fi
exec "$tools/aarch64-oe4t-linux-gcc" --sysroot="$sysroot" -B"$tools/" "$@"
CC
ln -s cc "$sdk/bin/c++"
cat > "$sdk/bin/pkg-config" <<'PKG'
#!/bin/bash
set -euo pipefail
base=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
export LD_LIBRARY_PATH="$base/tool-libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$base/tools/usr/bin/pkgconf" "$@"
PKG
chmod 755 "$sdk/bin/cc" "$sdk/bin/pkg-config"
mv -Tn -- "$sdk" "$destination"
[[ ! -e $sdk ]] || { echo 'The SDK destination appeared during preparation.' >&2; exit 1; }
