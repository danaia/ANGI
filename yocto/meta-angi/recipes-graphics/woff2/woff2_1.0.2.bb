SUMMARY = "Web Open Font Format 2 decoder and encoder"
HOMEPAGE = "https://github.com/google/woff2"
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://LICENSE;md5=027c71da9e4664fdf192e6ec615f4d18"
SRC_URI = "git://github.com/google/woff2.git;protocol=https;nobranch=1"
SRC_URI += "file://woff2-cmake4.patch file://woff2-gcc15.patch"
SRCREV = "1bccf208bca986e53a647dfe4811322adb06ecf8"

DEPENDS = "brotli"
inherit cmake pkgconfig

EXTRA_OECMAKE = "-DNOISY_LOGGING=OFF"
