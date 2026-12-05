# A USB stick can enumerate after the one-time modalias scan in /init.
# Register its storage driver before platform-preboot starts probing APP.
do_install:append:angi-orin-nano-super-usb() {
    sed -i '1i modprobe -v uas || echo "ANGI: unable to load the uas driver" >&2' \
        "${D}${sysconfdir}/platform-preboot"
}
