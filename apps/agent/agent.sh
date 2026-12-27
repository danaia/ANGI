#!/bin/bash
# Global ANGI swarm command; agents and credentials stay under the caller's UID.
set -euo pipefail
agent_workdir=$PWD
if [[ ${HOME:-} == /* && -d ${HOME%/}/.angi-agent ]]; then
    agent_store=${HOME%/}/.angi-agent
elif mountpoint -q /var/lib/agx-data; then
    agent_store=/var/lib/agx-data/agx-opencode-users/$(id -u)
elif [[ ${HOME:-} == /* ]]; then
    agent_store=${HOME%/}/.angi-agent
else
    echo 'ANGI agents need a home directory or a mounted ANGI data volume.' >&2
    exit 1
fi
umask 077
mkdir -m 700 -- "$agent_store" 2>/dev/null || true
cd -P -- "$agent_store"
[[ -O . && $(pwd -P) == "$agent_store" ]] || { echo 'Unsafe ANGI agent storage.' >&2; exit 1; }
chmod 700 .
mkdir -p data cache state config tmp
agent_config=$agent_store/config
# Herdr 0.9.5 puts its named session sockets under XDG_CONFIG_HOME.
# Give it a short path to the same files so longer run IDs still fit sun_path.
agent_store_hash=$(printf '%s' "$agent_store" | sha256sum)
agent_runtime=/tmp/angi-agent-$UID-${agent_store_hash:0:12}
mkdir -m 700 -- "$agent_runtime" 2>/dev/null || true
if [[ ! -d $agent_runtime || -L $agent_runtime || ! -O $agent_runtime ||
      $(stat -c '%a' -- "$agent_runtime") != 700 ]]; then
    echo 'Unsafe ANGI agent runtime directory.' >&2
    exit 1
fi
if [[ ! -e $agent_runtime/config && ! -L $agent_runtime/config ]]; then
    ln -sn -- "$agent_config" "$agent_runtime/config" 2>/dev/null || true
fi
if [[ $(readlink -- "$agent_runtime/config") != "$agent_config" ]]; then
    echo 'Could not create the ANGI agent configuration shortcut.' >&2
    exit 1
fi
# Keep the launching desktop's configuration path before switching to the
# agent's private XDG store. Nested agent commands inherit the same path.
if [[ ${AGX_DESKTOP_CONFIG_HOME:-} != /* ]]; then
    if [[ ${XDG_CONFIG_HOME:-} == /* && $XDG_CONFIG_HOME != "$agent_config" &&
          $XDG_CONFIG_HOME != "$agent_runtime/config" ]]; then
        export AGX_DESKTOP_CONFIG_HOME=$XDG_CONFIG_HOME
    elif [[ ${HOME:-} == /* ]]; then
        export AGX_DESKTOP_CONFIG_HOME=${HOME%/}/.config
    fi
fi
export XDG_DATA_HOME=$agent_store/data XDG_CACHE_HOME=$agent_store/cache
export XDG_STATE_HOME=$agent_store/state XDG_CONFIG_HOME=$agent_runtime/config
export TMPDIR=$agent_store/tmp OPENCODE_DISABLE_AUTOUPDATE=true
export npm_config_cache=$agent_store/cache/npm BUN_INSTALL_CACHE_DIR=$agent_store/cache/bun
agent_template=$(readlink -f /usr/share/git-core/templates/info/exclude)
export GIT_TEMPLATE_DIR=${agent_template%/info/exclude}
export HERDR_CONFIG_PATH=$agent_store/config/herdr/config.toml
cd -- "$agent_workdir"
exec /usr/bin/python3 /usr/libexec/agx-agent/main.py "$@"
