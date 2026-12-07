SUMMARY = "On-device speech transcription for ANGI"
HOMEPAGE = "https://github.com/ggml-org/whisper.cpp"
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://LICENSE;md5=223b26b3c1143120c87e2b13111d3e99"

SRC_URI = "git://github.com/ggml-org/whisper.cpp;protocol=https;nobranch=1;destsuffix=whisper-source"
SRCREV = "96ec4d9823e9d0211944172da35f9f29134af990"
S = "${UNPACKDIR}/whisper-source"

COMPATIBLE_HOST = "aarch64.*-linux"
inherit cmake

OECMAKE_TARGET_COMPILE = "whisper-cli"
EXTRA_OECMAKE = " \
    -DBUILD_SHARED_LIBS=OFF \
    -DGGML_NATIVE=OFF -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16 -DGGML_OPENMP=OFF \
    -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF -DWHISPER_BUILD_EXAMPLES=ON \
    -DWHISPER_CURL=OFF -DWHISPER_SDL2=OFF \
"

do_install() {
    install -Dm0755 "${B}/bin/whisper-cli" "${D}${libexecdir}/agx-agent/whisper-cli"
}

FILES:${PN} += "${libexecdir}/agx-agent/whisper-cli"
