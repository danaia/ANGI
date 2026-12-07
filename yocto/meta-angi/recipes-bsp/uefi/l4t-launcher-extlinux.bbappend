# Keep the serial console available while suppressing the display console.
UBOOT_EXTLINUX_KERNEL_ARGS:remove = "console=tty0"
UBOOT_EXTLINUX_KERNEL_ARGS:append = " quiet logo.nologo vt.global_cursor_default=0 systemd.show_status=false rd.systemd.show_status=false"
