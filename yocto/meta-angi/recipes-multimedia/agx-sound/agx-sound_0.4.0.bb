SUMMARY = "ANGI audio routing and volume control"
LICENSE = "CLOSED"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../apps/sound:"
SRC_URI = "file://run.sh file://system.pa file://system-udev.pa \
           file://client.conf file://agx-sound.service"
S = "${UNPACKDIR}"

inherit systemd
SYSTEMD_SERVICE:${PN} = "agx-sound.service"

RDEPENDS:${PN} = "agx-runtime alsa-utils-aplay libasound-module-pcm-pulse libasound-module-ctl-pulse \
                   pulseaudio-server pulseaudio-misc pulseaudio-module-bluetooth-discover \
                   pulseaudio-module-bluez5-discover pulseaudio-module-bluez5-device"

do_install() {
    install -Dm0755 "${S}/run.sh" "${D}${libexecdir}/agx-sound/run"
    install -Dm0644 "${S}/system.pa" "${D}${sysconfdir}/pulse/agx-system.pa"
    install -Dm0644 "${S}/system-udev.pa" "${D}${sysconfdir}/pulse/agx-system-udev.pa"
    install -Dm0644 "${S}/client.conf" "${D}${sysconfdir}/pulse/client.conf.d/10-angi.conf"
    install -Dm0644 "${S}/agx-sound.service" "${D}${systemd_system_unitdir}/agx-sound.service"
}

FILES:${PN} += "${libexecdir}/agx-sound"
