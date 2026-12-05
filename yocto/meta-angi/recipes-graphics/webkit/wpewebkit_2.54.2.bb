SUMMARY = "Sandboxed WPE WebKit engine for the ANGI desktop"
HOMEPAGE = "https://wpewebkit.org/"
LICENSE = "BSD-2-Clause & LGPL-2.1-or-later"
LIC_FILES_CHKSUM = "file://Source/WebCore/LICENSE-APPLE;md5=4646f90082c40bcf298c285f8bab0b12 \
                    file://Source/WebCore/LICENSE-LGPL-2.1;md5=a778a33ef338abbaf8b8a7c36b6eec80"
SRC_URI = "https://wpewebkit.org/releases/${BP}.tar.xz"
SRC_URI += "file://wpe-libpas-cxx-atomics.patch"
SRC_URI[sha256sum] = "f3284e19e47fcb5ac8c63c2e1c113dbd65b2423eb8a545f5b345707829004f56"

inherit cmake pkgconfig python3native perlnative features_check
REQUIRED_DISTRO_FEATURES = "opengl"
DEPENDS = " \
    gperf-native ruby-native unifdef-native glib-2.0-native \
    fontconfig freetype harfbuzz icu jpeg libepoxy libgcrypt \
    glib-2.0 libsoup libtasn1 libxml2 libpng sqlite3 libwebp woff2 \
    libdrm libinput libxkbcommon udev libseccomp virtual/egl virtual/libgles2 virtual/libgbm \
"
RDEPENDS:${PN} += "bubblewrap ca-certificates glib-networking shared-mime-info xdg-dbus-proxy"

OECMAKE_BUILDTYPE = "Release"
# Bound WebCore and JavaScriptCore compilation to limit peak memory use.
PARALLEL_MAKE = "-j 5"
EXTRA_OECMAKE = " \
    -DPORT=WPE -DUSER_AGENT_BRANDING=ANGI \
    -DENABLE_WPE_PLATFORM=ON -DENABLE_WPE_PLATFORM_HEADLESS=ON \
    -DENABLE_WPE_PLATFORM_DRM=ON -DENABLE_WPE_PLATFORM_WAYLAND=OFF \
    -DENABLE_WPE_LEGACY_API=OFF -DENABLE_WPE_QT_API=OFF -DENABLE_COG=OFF \
    -DENABLE_BUBBLEWRAP_SANDBOX=ON \
    -DBWRAP_EXECUTABLE=${bindir}/bwrap -DDBUS_PROXY_EXECUTABLE=${bindir}/xdg-dbus-proxy \
    -DENABLE_API_TESTS=OFF -DENABLE_DOCUMENTATION=OFF -DENABLE_INTROSPECTION=OFF \
    -DENABLE_XSLT=OFF -DENABLE_MINIBROWSER=OFF -DENABLE_WEBDRIVER=OFF -DENABLE_GAMEPAD=OFF \
    -DENABLE_VIDEO=OFF -DENABLE_WEB_AUDIO=OFF -DENABLE_WEB_CODECS=OFF \
    -DENABLE_MEDIA_STREAM=OFF -DENABLE_WEB_RTC=OFF -DENABLE_WEBXR=OFF \
    -DENABLE_SPEECH_SYNTHESIS=OFF -DENABLE_SPELLCHECK=OFF -DENABLE_JOURNALD_LOG=OFF \
    -DUSE_ATK=OFF -DUSE_LIBHYPHEN=OFF -DUSE_AVIF=OFF -DUSE_JPEGXL=OFF \
    -DUSE_LCMS=OFF -DUSE_LIBBACKTRACE=OFF -DUSE_SYSPROF_CAPTURE=OFF \
    -DUSE_GSTREAMER=OFF -DUSE_GSTREAMER_GL=OFF -DUSE_VULKAN=OFF -DUSE_WOFF2=ON \
    -DUSE_SKIA=ON -DUSE_LIBDRM=ON -DUSE_GBM=ON \
"
CXXFLAGS:append = " -DEGL_NO_X11=1"
# The combined WebKit DWARF exceeds the ARM64 linker's 32-bit debug
# relocations. Keep the compiler objects and omit DWARF at the final link.
LDFLAGS:append = " -Wl,--strip-debug"
EXTRA_OECMAKE:append = " '-DCMAKE_SHARED_LINKER_FLAGS=${LDFLAGS}'"
do_configure[cleandirs] = ""
FILES:${PN} += "${libexecdir}/wpe-webkit-2.0 ${libdir}/wpe-webkit-2.0 ${datadir}/wpe-webkit-2.0"

# Apply the shared branding fix after CMake setup so it only rebuilds the
# affected translation unit.
ANGI_BRANDING_PATCH := "${THISDIR}/../../../../buildroot/package/agx-webkit/0001-stringify-product-branding.patch"
ANGI_JETSON_SANDBOX_PATCH := "${THISDIR}/files/wpe-jetson-gpu-devices.patch"
do_compile[file-checksums] += "${ANGI_BRANDING_PATCH}:True ${ANGI_JETSON_SANDBOX_PATCH}:True"
do_compile:prepend() {
    if ! patch -d "${S}" -p1 -R -f --dry-run --silent < "${ANGI_BRANDING_PATCH}" >/dev/null 2>&1; then
        patch -d "${S}" -p1 --forward --batch < "${ANGI_BRANDING_PATCH}"
    fi
    if ! patch -d "${S}" -p1 -R -f --dry-run --silent < "${ANGI_JETSON_SANDBOX_PATCH}" >/dev/null 2>&1; then
        patch -d "${S}" -p1 --forward --batch < "${ANGI_JETSON_SANDBOX_PATCH}"
    fi
}
