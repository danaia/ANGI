SUMMARY = "Pinned Rust compiler and ARM64 standard library for ANGI"
LICENSE = "MIT | Apache-2.0"
LIC_FILES_CHKSUM = "file://LICENSE-MIT;md5=8a95ea02f2dd8c2953432d0ddd7cdd91 \
                    file://LICENSE-APACHE;md5=22a53954e4e0ec258dfce4391e905dac"

SRC_URI = "https://static.rust-lang.org/dist/rust-${PV}-x86_64-unknown-linux-gnu.tar.xz;name=rust \
           https://static.rust-lang.org/dist/rust-std-${PV}-aarch64-unknown-linux-gnu.tar.xz;name=arm64"
SRC_URI[rust.sha256sum] = "88f28fa9af20594179f85d6df67078dfd6fa93e2f6da5e1e9b0ac4997988ca4f"
SRC_URI[arm64.sha256sum] = "46aed8e63186350004d8ec6afca798811e6530b514352e5a8a26f3dc4939b3be"
S = "${UNPACKDIR}/rust-${PV}-x86_64-unknown-linux-gnu"

inherit native

# This native toolchain also carries ARM64 ELF libraries. Preserve the vendor
# files instead of processing the target libraries with the host strip tool.
INHIBIT_SYSROOT_STRIP = "1"

do_configure[noexec] = "1"
do_compile[noexec] = "1"

do_install() {
    prefix="${D}${libexecdir}/agx-rust"
    "${S}/install.sh" --prefix="$prefix" --disable-ldconfig \
        --components=rustc,cargo,rust-std-x86_64-unknown-linux-gnu
    "${UNPACKDIR}/rust-std-${PV}-aarch64-unknown-linux-gnu/install.sh" \
        --prefix="$prefix" --disable-ldconfig
}
