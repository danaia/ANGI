AGX_TAILSCALE_VERSION = 1.104.7
AGX_TAILSCALE_SOURCE = tailscale_$(AGX_TAILSCALE_VERSION)_arm64.tgz
AGX_TAILSCALE_SITE = https://pkgs.tailscale.com/stable
AGX_TAILSCALE_LICENSE = Tailscale binary distribution

define AGX_TAILSCALE_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/tailscale $(TARGET_DIR)/usr/bin/tailscale
	$(INSTALL) -D -m 0755 $(@D)/tailscaled $(TARGET_DIR)/usr/sbin/tailscaled
	$(INSTALL) -D -m 0755 $(BR2_EXTERNAL_AGX_PATH)/../apps/tailscale/run.sh $(TARGET_DIR)/usr/libexec/agx-tailscale/run
	$(INSTALL) -D -m 0755 $(BR2_EXTERNAL_AGX_PATH)/../apps/tailscale/connect.sh $(TARGET_DIR)/usr/libexec/agx-tailscale/connect
	$(INSTALL) -D -m 0644 $(BR2_EXTERNAL_AGX_PATH)/../apps/tailscale/inetd.conf $(TARGET_DIR)/usr/libexec/agx-tailscale/inetd.conf
endef

$(eval $(generic-package))
