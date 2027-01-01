# Build the same Weston source and shell as the Buildroot targets. Keep
# OpenEmbedded's dependency and package definitions for the Jetson sysroot.
PV = "15.0.1"
SRC_URI[sha256sum] = "551d039bfb0c837ba5a4d027cdb8ee16bded0eedb789821f8025d8a64b791f6d"
FILESEXTRAPATHS:prepend := "${THISDIR}/../../recipes-core/psplash/files:"
FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../buildroot/package/agx-wayland:${THISDIR}/files:"

# 15.0.1 includes the GL fix. Keep OpenEmbedded's AML 1 VNC patch.
SRC_URI:remove = " \
    file://0001-vulkan-renderer-guard-surface-output-creation-with-b.patch \
    file://0001-gl-shaders-Remove-asserts-relying-on-shader-compiler.patch \
"
SRC_URI:append = " \
    file://0001-Allow-libdisplay-info-0.4.0.patch \
    file://0002-Track-ANGI-workspaces.patch \
    file://0003-Reveal-fullscreen-controls-at-top-edge.patch \
    file://0004-Reserve-the-ANGI-native-panel-work-area.patch \
    file://0005-Propagate-watched-shell-exit-status.patch \
    file://0006-Keep-GPU-timeline-queries-nonblocking.patch \
    file://0007-Place-native-Wayland-windows-in-ANGI-tiles.patch \
    file://0008-Fit-Pi-5-DRM-plane-indices-in-plane-selection-mask.patch \
    file://0009-Apply-ANGI-mouse-preferences-in-Weston.patch \
    file://0010-Support-VNC-over-an-SSH-tunnel-without-PAM.patch \
    file://0011-Treat-Super-as-a-modifier-in-the-VNC-backend.patch \
    file://0012-Route-ANGI-volume-keys-and-layer-the-overlay.patch \
    file://0013-Keep-VNC-paint-nodes-on-the-primary-plane.patch \
    file://0014-Build-the-ANGI-display-mode-module.patch \
    file://angi-workspaces.c file://angi-fullscreen.c file://angi-panels.c \
    file://angi-tiles.c file://angi-tile-geometry.c file://angi-volume.c file://angi-display.c \
    file://angi-tiles.h file://angi-mouse.c file://angi-wayland \
    file://agx-wayland-shell file://weston.ini file://agx-seat.conf \
    file://install-cursors.sh file://psplash-angi.png \
    https://download.gnome.org/sources/adwaita-icon-theme/48/adwaita-icon-theme-48.1.tar.xz;name=cursor-theme \
"
SRC_URI[cursor-theme.sha256sum] = "cbfe9b86ebcd14b03ba838c49829f7e86a7b132873803b90ac10be7d318a6e12"
LICENSE:append = " & (LGPL-3.0-only | CC-BY-SA-3.0)"
LIC_FILES_CHKSUM:append = " file://${UNPACKDIR}/adwaita-icon-theme-48.1/COPYING;md5=c84cac88e46fc07647ea07e6c24eeb7c"

PACKAGECONFIG = "kms headless egl shell-desktop systemd vnc"
EXTRA_OEMESON:append = " -Dbackend-default=drm -Drenderer-vulkan=false -Ddoc=false"
RRECOMMENDS:${PN}:remove = "weston-init"
RDEPENDS:${PN}:append = " seatd agx-runtime"

python do_patch:append() {
    import shutil
    from pathlib import Path

    src = Path(d.getVar("UNPACKDIR"))
    dest = Path(d.getVar("S"))
    for name in (
        "angi-workspaces.c", "angi-fullscreen.c", "angi-panels.c",
        "angi-tiles.c", "angi-tile-geometry.c", "angi-volume.c", "angi-tiles.h",
        "angi-display.c",
    ):
        shutil.copyfile(src / name, dest / "desktop-shell" / name)
    shutil.copyfile(src / "angi-mouse.c", dest / "libweston" / "angi-mouse.c")
}

do_install:append() {
    install -Dm0755 "${UNPACKDIR}/angi-wayland" "${D}${bindir}/angi-wayland"
    install -Dm0755 "${UNPACKDIR}/agx-wayland-shell" "${D}${libexecdir}/agx-wayland-shell"
    ln -s agx-wayland-shell "${D}${libexecdir}/agx-gui-wayland"
    install -Dm0644 "${UNPACKDIR}/weston.ini" "${D}${datadir}/agx/wayland/weston.ini"
    install -Dm0644 "${UNPACKDIR}/psplash-angi.png" "${D}${datadir}/agx/wayland/angi-background.png"
    install -Dm0644 "${UNPACKDIR}/agx-seat.conf" "${D}${systemd_system_unitdir}/seatd.service.d/agx-seat.conf"
    sh "${UNPACKDIR}/install-cursors.sh" "${UNPACKDIR}/adwaita-icon-theme-48.1" "${D}"
}

FILES:${PN}:append = " ${bindir}/angi-wayland ${systemd_system_unitdir}/seatd.service.d/agx-seat.conf"
