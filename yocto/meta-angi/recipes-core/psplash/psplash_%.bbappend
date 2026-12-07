FILESEXTRAPATHS:prepend := "${THISDIR}/files:"

SPLASH_IMAGES:tegrademo:remove = "file://psplash-OE4T-img.h;outsuffix=default"
SPLASH_IMAGES:tegrademo:append = " file://psplash-angi.png;outsuffix=default"
SRC_URI += "file://angi-fb.rules file://angi-psplash-start@.service"
PACKAGECONFIG:remove = "progress-bar"
EXTRA_OECONF += "--disable-startup-msg"

do_configure:prepend() {
    # Pebble Line's dark background, also used in the rasterized Bug.
    sed -i 's/^#define PSPLASH_BACKGROUND_COLOR .*/#define PSPLASH_BACKGROUND_COLOR 0x14,0x14,0x14/' \
        "${S}/psplash-colors.h"
}

do_install:append() {
    install -m0644 "${UNPACKDIR}/angi-fb.rules" "${D}${sysconfdir}/udev/rules.d/fb.rules"
    install -m0644 "${UNPACKDIR}/angi-psplash-start@.service" \
        "${D}${systemd_system_unitdir}/psplash-start@.service"
}
