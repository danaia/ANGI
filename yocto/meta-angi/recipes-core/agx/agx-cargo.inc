LICENSE = "CLOSED"
FILESEXTRAPATHS:prepend := "${TOPDIR}/generated:"
SRC_URI += "file://agx-source.tar.zst;subdir=source"
S = "${UNPACKDIR}/source"
B = "${WORKDIR}/build"

DEPENDS = "agx-rust-native libxcrypt"
COMPATIBLE_HOST = "aarch64.*-linux"
inherit pkgconfig

do_configure() {
    cat > "${B}/target-cc" <<EOF
#!/bin/sh
exec ${CC} ${LDFLAGS} "\$@"
EOF
    cat > "${B}/host-cc" <<EOF
#!/bin/sh
exec ${BUILD_CC} ${BUILD_LDFLAGS} "\$@"
EOF
    chmod 0755 "${B}/target-cc" "${B}/host-cc"
}

agx_cargo_build() {
    export PATH="${STAGING_LIBEXECDIR_NATIVE}/agx-rust/bin:$PATH"
    export CARGO_HOME="${B}/cargo-home"
    export CARGO_TARGET_DIR="${B}/target"
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="${B}/target-cc"
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="${B}/host-cc"
    export HOST_CC="${BUILD_CC}"
    export CARGO_PROFILE_RELEASE_STRIP=false
    export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
    export RUSTFLAGS="--remap-path-prefix=${WORKDIR}=${TARGET_DBGSRC_DIR}"
    export PKG_CONFIG_ALLOW_CROSS=1

    cd "${S}"
    cargo build --release --offline --locked \
        --jobs ${@oe.utils.parallel_make(d) or 1} --target aarch64-unknown-linux-gnu "$@"
}
