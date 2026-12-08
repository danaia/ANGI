SUMMARY = "ANGI Agent and its OpenCode and Herdr runtimes"
LICENSE = "MIT & Apache-2.0"
LIC_FILES_CHKSUM = "file://apps/opencode/LICENSE.upstream;md5=dee43922ce0c22d1d7fe54716d493f5f \
                    file://apps/agent/LICENSE.herdr;md5=86d3f3a95c324c9479bd8986968f4327"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../..:"
SRC_URI = "file://apps/agent file://apps/opencode file://brand/pebble-line file://angi-chromium \
           file://angi-chromium-sandbox.service \
           file://crates/agx-gui/ui/fonts \
           https://github.com/anomalyco/opencode/releases/download/v1.19.6/opencode-linux-arm64.tar.gz;name=opencode;downloadfilename=opencode-linux-arm64-1.19.6.tar.gz \
           https://github.com/herdrdev/herdr/releases/download/v0.9.5/herdr-linux-aarch64;name=herdr;downloadfilename=herdr-linux-aarch64-0.9.5"
SRC_URI[opencode.sha256sum] = "5b68c1f4c5e75b4134e664cc8f36d634d64208d4fcfe5bcf3b48bab699c2dbac"
SRC_URI[herdr.sha256sum] = "17d7536f2da50859523680ef279dffcac8e4a235f4e46fe8da6c2ec44141897c"
S = "${UNPACKDIR}"

COMPATIBLE_HOST = "aarch64.*-linux"
INHIBIT_PACKAGE_STRIP = "1"
INHIBIT_PACKAGE_DEBUG_SPLIT = "1"
RDEPENDS:${PN} = "agx-whisper apparmor bash ca-certificates git python3-modules python3-websocket-client ripgrep util-linux-mountpoint"

inherit systemd
SYSTEMD_SERVICE:${PN} = "angi-chromium-sandbox.service"

do_install() {
    agent="${S}/apps/agent"
    install -Dm0755 "$agent/agent.sh" "${D}${bindir}/agent"
    install -Dm0755 "$agent/angi-build.sh" "${D}${bindir}/angi-build"
    install -Dm0755 "$agent/angi-update.sh" "${D}${bindir}/angi-update"
    install -Dm0755 "${S}/apps/opencode/launch.sh" "${D}${bindir}/opencode"
    install -Dm0755 "${S}/opencode" "${D}${libexecdir}/opencode/opencode"
    install -Dm0755 "${S}/herdr-linux-aarch64-0.9.5" "${D}${bindir}/herdr"
    install -d "${D}${libexecdir}/agx-agent" "${D}${datadir}/agx/agent"
    install -m0644 "$agent/"*.py "${D}${libexecdir}/agx-agent/"
    install -m0644 "$agent/herdr.toml" "$agent/sdk-env.sh" "$agent/apps.json" "${D}${datadir}/agx/agent/"
    install -Dm0644 "${UNPACKDIR}/angi-chromium" "${D}${sysconfdir}/apparmor.d/angi-chromium"
    install -Dm0644 "${UNPACKDIR}/angi-chromium-sandbox.service" \
        "${D}${systemd_system_unitdir}/angi-chromium-sandbox.service"
    cp -RL "$agent/profiles" "$agent/skills" "${D}${datadir}/agx/agent/"
}

FILES:${PN} += "${libexecdir}/agx-agent ${libexecdir}/opencode ${datadir}/agx/agent"
