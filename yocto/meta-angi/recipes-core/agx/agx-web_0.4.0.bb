SUMMARY = "ANGI Web embedding host and offline start page"
LICENSE = "CLOSED"
FILESEXTRAPATHS:prepend := "${TOPDIR}/generated:"
SRC_URI = "file://agx-web-source.tar.zst;subdir=source"
SRC_URI += "file://agx-web-sandbox.service"
SRC_URI += "https://gitlab.com/apparmor/apparmor/-/raw/v4.0.3/profiles/apparmor/profiles/extras/bwrap-userns-restrict;name=bwrap-policy"
SRC_URI[bwrap-policy.sha256sum] = "a964037f6cf0df1099f14226b037eaedde6237c86e715188e93eb460b30be859"
S = "${UNPACKDIR}/source"

inherit pkgconfig systemd
DEPENDS = "wpewebkit libdrm"
RDEPENDS:${PN} += "apparmor ttf-dejavu-sans"
SYSTEMD_SERVICE:${PN} = "agx-web-sandbox.service"

do_compile() {
    web_flags=$(pkg-config --cflags --libs wpe-webkit-2.0 libdrm) ||
        bbfatal "Missing WPE WebKit or libdrm build flags"
    ${CC} ${CFLAGS} -std=gnu11 -Wall -Wextra -DAGX_WEB_APPLIANCE=1 -DAGX_WEB_SD_STORAGE=1 \
        host.c tabs.c platform.c protocol.c dialogs.c downloads.c storage.c gpu.c \
        $web_flags \
        ${LDFLAGS} -o agx-web
    ${CC} ${CFLAGS} -std=gnu11 -Wall -Wextra smoke.c \
        $(pkg-config --cflags --libs wpe-webkit-2.0) ${LDFLAGS} -o agx-web-smoke
}

do_install() {
    install -Dm0755 agx-web "${D}${libexecdir}/agx-web"
    install -Dm0755 agx-web-smoke "${D}${libexecdir}/agx-web-smoke"
    install -Dm0644 start.html "${D}${datadir}/agx/web/start.html"
    install -Dm0644 "${UNPACKDIR}/bwrap-userns-restrict" "${D}${datadir}/agx/web/bwrap-userns-restrict"
    install -Dm0644 "${UNPACKDIR}/agx-web-sandbox.service" "${D}${systemd_system_unitdir}/agx-web-sandbox.service"
}

FILES:${PN} += "${libexecdir}/agx-web ${libexecdir}/agx-web-smoke ${datadir}/agx/web"
