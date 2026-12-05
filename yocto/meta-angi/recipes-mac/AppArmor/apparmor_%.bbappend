# Resolve the documentation tools from the native sysroot.
EXTRA_OEMAKE:append = " POD2MAN=${STAGING_BINDIR_NATIVE}/pod2man POD2HTML=${STAGING_BINDIR_NATIVE}/pod2html"
