SUMMARY = "CLIamp terminal radio player for ANGI"
HOMEPAGE = "https://github.com/bjarneo/cliamp"
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://CLIamp.LICENSE;md5=a01a04c379310dfcd2277f3b955aa501"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../apps/sound:"
SRC_URI = "https://github.com/bjarneo/cliamp/releases/download/v${PV}/cliamp-linux-arm64 \
           file://CLIamp.LICENSE file://cliamp.sh file://asound.conf \
           file://stations.m3u file://radio-paradise.m3u"
SRC_URI[sha256sum] = "f4e591542bb834fdff2ca21a85101e9b41a1dd35e28756eccfa1a42c265babb3"
S = "${UNPACKDIR}"

COMPATIBLE_HOST = "aarch64.*-linux"
INHIBIT_PACKAGE_STRIP = "1"
INHIBIT_PACKAGE_DEBUG_SPLIT = "1"
DEPENDS = "alsa-lib"
RDEPENDS:${PN} = "agx-sound ca-certificates libasound-module-pcm-pulse libasound-module-ctl-pulse"

do_install() {
    install -Dm0755 "${S}/cliamp-linux-arm64" "${D}${libexecdir}/agx-sound/cliamp"
    install -Dm0755 "${S}/cliamp.sh" "${D}${bindir}/cliamp"
    install -Dm0644 "${S}/asound.conf" "${D}${datadir}/agx/sound/cliamp-alsa.conf"
    install -Dm0644 "${S}/stations.m3u" "${D}${datadir}/agx/sound/stations.m3u"
    install -Dm0644 "${S}/radio-paradise.m3u" "${D}${datadir}/agx/sound/radio-paradise.m3u"
}

FILES:${PN} += "${libexecdir}/agx-sound/cliamp ${datadir}/agx/sound"
