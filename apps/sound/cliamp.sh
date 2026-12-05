#!/bin/sh
# On Jetson, use the desktop's selected output through PulseAudio.
if [ -z "${ALSA_CONFIG_PATH:-}" ] && [ -r /usr/share/agx/sound/cliamp-alsa.conf ]; then
    export ALSA_CONFIG_PATH=/usr/share/agx/sound/cliamp-alsa.conf
fi
# A bare launch starts Radio Paradise with the channel list and worldwide Radio provider.
if [ "$#" -eq 0 ]; then
    set -- --provider radio --auto-play /usr/share/agx/sound/stations.m3u
fi
exec /usr/libexec/agx-sound/cliamp "$@"
