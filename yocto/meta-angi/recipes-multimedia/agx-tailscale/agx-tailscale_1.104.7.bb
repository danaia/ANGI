SUMMARY = "Optional ANGI Tailscale service and LM Studio relay"
LICENSE = "CLOSED"

inherit systemd
FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../apps/tailscale:"
SRC_URI = "https://pkgs.tailscale.com/stable/tailscale_${PV}_arm64.tgz \
           file://run.sh file://connect.sh file://install \
           file://agx-tailscale.service file://agx-tailscale-install.socket \
           file://agx-tailscale-install@.service file://agx-tailscale-relay.socket \
           file://agx-tailscale-relay@.service"
SRC_URI[sha256sum] = "d6bed2720310b328b861f943d7b4016c5358a9bad60575eb51e8143b79068484"
S = "${UNPACKDIR}/tailscale_${PV}_arm64"

COMPATIBLE_HOST = "aarch64.*-linux"
INHIBIT_PACKAGE_STRIP = "1"
INHIBIT_PACKAGE_DEBUG_SPLIT = "1"
RDEPENDS:${PN} = "agx-runtime ca-certificates util-linux-mountpoint"
SYSTEMD_SERVICE:${PN} = "agx-tailscale-install.socket agx-tailscale.service"

do_install() {
    base="${D}${libexecdir}/agx-tailscale"
    install -Dm0755 "${S}/tailscale" "$base/tailscale"
    install -Dm0755 "${S}/tailscaled" "$base/tailscaled"
    install -m0755 "${UNPACKDIR}/run.sh" "$base/run"
    install -m0755 "${UNPACKDIR}/connect.sh" "$base/connect"
    install -m0755 "${UNPACKDIR}/install" "$base/install"
    printf '%s\n' '${PV}' > "$base/version"
    install -d "${D}${systemd_system_unitdir}"
    install -m0644 "${UNPACKDIR}"/agx-tailscale*.service "${UNPACKDIR}"/agx-tailscale*.socket "${D}${systemd_system_unitdir}/"
}

FILES:${PN} += "${libexecdir}/agx-tailscale ${systemd_system_unitdir}/agx-tailscale-relay*"
