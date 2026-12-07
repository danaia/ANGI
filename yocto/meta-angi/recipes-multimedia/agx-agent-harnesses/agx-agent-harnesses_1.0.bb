SUMMARY = "Pi and Hermes runtimes for Agent Angi"
LICENSE = "MIT & PSF-2.0 & Apache-2.0 & BSD-2-Clause & BSD-3-Clause & MPL-2.0 & MIT-CMU"
LIC_FILES_CHKSUM = "file://usr/libexec/agx-harnesses/pi/LICENSE;md5=d3ee96047b1369c0afe5e75cdc868afb \
                    file://usr/libexec/agx-harnesses/hermes/source/LICENSE;md5=1864e6648a4c302b984b2efd215c7918 \
                    file://usr/libexec/agx-harnesses/hermes/python/lib/python3.12/LICENSE.txt;md5=fcf6b249c2641540219a727f35d8d2c2"

FILESEXTRAPATHS:prepend := "${TOPDIR}/generated:"
SRC_URI = "file://agx-harnesses-arm64.tar.gz;subdir=harnesses"
S = "${UNPACKDIR}/harnesses"
COMPATIBLE_HOST = "aarch64.*-linux"
INHIBIT_PACKAGE_STRIP = "1"
INHIBIT_PACKAGE_DEBUG_SPLIT = "1"
RDEPENDS:${PN} = "bash ca-certificates git ripgrep zlib libxcb"
# Upstream wheel ELFs have their own link flags and private, hashed Pillow
# libraries. The RPM file scanner cannot pair their versioned symbols with
# providers, so declare their system dependencies above.
INSANE_SKIP:${PN} += "ldflags file-rdeps"

do_install() {
    install -d "${D}${libexecdir}" "${D}${bindir}"
    cp -a --no-preserve=ownership "${S}/usr/libexec/agx-harnesses" "${D}${libexecdir}/"
    cp -P "${S}/usr/bin/pi" "${D}${bindir}/pi"
    install -m0755 "${S}/usr/bin/hermes" "${D}${bindir}/hermes"
}

FILES:${PN} += "${libexecdir}/agx-harnesses"
