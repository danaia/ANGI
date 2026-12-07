SUMMARY = "ANGI Jetson development image with the NVIDIA graphics foundation"
LICENSE = "MIT"

inherit core-image

IMAGE_FEATURES = ""
IMAGE_LINGUAS = ""
IMAGE_INSTALL = " \
    packagegroup-core-boot packagegroup-base-extended \
    tegra-libraries-eglcore tegra-libraries-glescore tegra-libraries-gbm-backend \
    tegra-libraries-cuda cuda-cudart \
    ca-certificates dropbear iproute2 libdrm-tests systemd-networkd psplash \
    agx-runtime agx-desktop agx-web agx-sound agx-cliamp agx-agent agx-agent-harnesses agx-tailscale kmscube weston \
"

# Keep systemd as PID 1 for NVIDIA's boot, display and GPU services.
SYSTEMD_DEFAULT_TARGET = "graphical.target"
IMAGE_BASENAME = "angi-image-minimal"
