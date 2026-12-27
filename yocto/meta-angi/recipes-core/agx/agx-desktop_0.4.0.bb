SUMMARY = "ANGI Slint desktop for native KMS and Wayland"

require agx-cargo.inc
DEPENDS += "fontconfig libdrm libinput libxkbcommon udev virtual/egl virtual/libgbm wayland"
RDEPENDS:${PN} += "agx-runtime fontconfig libgbm tegra-libraries-eglcore tegra-libraries-glescore"
SRC_URI += "file://agx-desktop.service file://71-agx-display.rules file://99-z-agx-jetson-gpu.rules"
# Slint's renderer and generated UI can use several GiB per compiler process.
PARALLEL_MAKE = "-j 3"

inherit systemd

SYSTEMD_SERVICE:${PN} = "agx-desktop.service"

do_compile() {
    # The deterministic source archive normalizes mtimes. Refresh first-party
    # inputs when this task runs so Cargo cannot reuse code from an older tree.
    # Leave the separately vendored registry sources warm.
    find "${S}/crates" "${S}/brand" "${S}/apps/agent" -type f -exec touch {} +
    touch "${S}/Cargo.toml" "${S}/Cargo.lock"
    agx_cargo_build --manifest-path crates/agx-gui/Cargo.toml \
        --no-default-features --features kms,wayland
}

do_install() {
    install -Dm0755 "${B}/target/aarch64-unknown-linux-gnu/release/agx-gui" "${D}${bindir}/agx-gui"
    install -Dm0644 "${S}/crates/agx-gui/ui/fonts/JetBrainsMonoNerdFont-Regular.ttf" \
        "${D}${datadir}/fonts/JetBrainsMonoNerdFont-Regular.ttf"
    ln -s agx-gui "${D}${bindir}/open"
    install -Dm0644 "${UNPACKDIR}/agx-desktop.service" "${D}${systemd_system_unitdir}/agx-desktop.service"
    install -Dm0644 "${UNPACKDIR}/71-agx-display.rules" "${D}${nonarch_base_libdir}/udev/rules.d/71-agx-display.rules"
    install -Dm0644 "${UNPACKDIR}/99-z-agx-jetson-gpu.rules" "${D}${nonarch_base_libdir}/udev/rules.d/99-z-agx-jetson-gpu.rules"
}

FILES:${PN} += " \
    ${datadir}/fonts \
    ${nonarch_base_libdir}/udev/rules.d/71-agx-display.rules \
    ${nonarch_base_libdir}/udev/rules.d/99-z-agx-jetson-gpu.rules \
"
