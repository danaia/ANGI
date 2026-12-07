SUMMARY = "ANGI core runtime and administration tools"

require agx-cargo.inc
DEPENDS += "dbus"
RDEPENDS:${PN} += "bluez5 busybox-udhcpc dropbear iproute2 iw kmod wpa-supplicant \
                   util-linux-blkid util-linux-mount util-linux-mountpoint util-linux-umount"
AGX_ROOTFS_OVERLAY := "${THISDIR}/../../../../buildroot/board/agx/rootfs-overlay"
FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../apps/agent:${AGX_ROOTFS_OVERLAY}/etc/agx:${AGX_ROOTFS_OVERLAY}/etc/init.d:"
SRC_URI += "file://agx-runtime.service file://agx-bluetooth.service file://80-agx-ethernet.network \
            file://agx-dropbear.service file://agx-dropbear-key file://agx-security.service file://security.conf \
            file://agx-data.service file://S12agx-data file://60-angi-timesync.conf file://angi-root.c"

inherit systemd useradd

SYSTEMD_SERVICE:${PN} = "agx-runtime.service agx-bluetooth.service agx-dropbear.service agx-security.service agx-data.service"
USERADD_PACKAGES = "${PN}"
GROUPADD_PARAM:${PN} = "--system agx-admin"

do_compile() {
    agx_cargo_build --workspace
    ${CC} ${CFLAGS} ${LDFLAGS} -Os -Wall -Wextra -Werror "${UNPACKDIR}/angi-root.c" -o "${B}/angi-root"
}

do_install() {
    binaries="${B}/target/aarch64-unknown-linux-gnu/release"
    install -d "${D}${bindir}" "${D}${sbindir}" "${D}${libexecdir}"
    install -m 0755 "$binaries/agx" "${D}${bindir}/"
    install -m 0750 "${B}/angi-root" "${D}${bindir}/angi-root"
    chown root:agx-admin "${D}${bindir}/angi-root"
    chmod 4750 "${D}${bindir}/angi-root"
    install -m 0755 "$binaries/agx-display-devices" "${D}${libexecdir}/"
    for binary in agx-init agx-netd agx-dhcp agx-bluetoothd agx-securityd; do
        install -m 0755 "$binaries/$binary" "${D}${sbindir}/"
    done
    install -Dm0600 "${S}/config/wpa_supplicant.conf" "${D}${sysconfdir}/agx/wpa_supplicant.conf"
    install -Dm0644 "${UNPACKDIR}/security.conf" "${D}${sysconfdir}/agx/security.conf"
    install -Dm0755 "${UNPACKDIR}/S12agx-data" "${D}${sysconfdir}/init.d/S12agx-data"
    install -Dm0755 "${UNPACKDIR}/agx-dropbear-key" "${D}${libexecdir}/agx-dropbear-key"
    install -d "${D}${systemd_system_unitdir}"
    for unit in agx-runtime agx-bluetooth agx-dropbear agx-security agx-data; do
        install -m 0644 "${UNPACKDIR}/$unit.service" "${D}${systemd_system_unitdir}/"
    done
    install -Dm0644 "${UNPACKDIR}/80-agx-ethernet.network" \
        "${D}${systemd_unitdir}/network/80-agx-ethernet.network"
    install -Dm0644 "${UNPACKDIR}/60-angi-timesync.conf" \
        "${D}${systemd_unitdir}/timesyncd.conf.d/60-angi-timesync.conf"
}

CONFFILES:${PN} += "${sysconfdir}/agx/wpa_supplicant.conf ${sysconfdir}/agx/security.conf"
FILES:${PN} += "${libexecdir}/agx-display-devices ${libexecdir}/agx-dropbear-key \
                ${systemd_unitdir}/network/80-agx-ethernet.network \
                ${systemd_unitdir}/timesyncd.conf.d/60-angi-timesync.conf"
