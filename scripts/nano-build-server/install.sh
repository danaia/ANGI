#!/usr/bin/env bash
# Install or update the Nano's build service on the server named in .cache/yocto/build-server.
# Run scripts/update-jetson-desktop.sh once first: it copies the toolchain and libraries there.
# With a public key file as the argument, also allow that key to request builds, and nothing else.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd -- "$here/../.." && pwd)
server=${AGX_BUILD_SERVER:-$(cat "$root/.cache/yocto/build-server")}
works=("$root"/output-orin-nano-super/nvme/tmp/work/*/agx-desktop/*/temp/run.do_compile)
[[ ${#works[@]} == 1 && -e ${works[0]} ]] || { echo 'Build the desktop on this workstation first.' >&2; exit 1; }
remote=(ssh -o BatchMode=yes -o StrictHostKeyChecking=yes "$server")
"${remote[@]}" 'mkdir -p -m 700 ~/angi-build/nano-agent && cd ~/angi-build/nano-agent && tar -xf - && chmod 755 serve.sh' \
    < <(tar -C "$here" -cf - serve.sh compile.sh)
"${remote[@]}" "cd ~/angi-build/nano-agent && cp ../nano-desktop/environment environment && cat > work" <<< "${works[0]%/temp/run.do_compile}"
# An empty image: the container sees only the folders serve.sh mounts.
"${remote[@]}" 'docker image inspect angi-empty:1 > /dev/null 2>&1 || {
    d=$(mktemp -d); mkdir -p $d/{usr,etc,proc,dev,tmp,build,var/lib/agx-data/angi-dev}
    for n in bin sbin lib lib64; do ln -s usr/$n $d/$n; done
    tar -C $d -c . | docker import - angi-empty:1; rm -rf $d; }'
if [[ -n ${1:-} ]]; then
    key=$(cat "$1")
    [[ "$key" =~ ^ssh-ed25519\ [A-Za-z0-9+/=]+$ ]] || { echo 'Expected one ssh-ed25519 public key without a comment.' >&2; exit 1; }
    "${remote[@]}" "umask 077; grep -qF '$key' ~/.ssh/authorized_keys || {
        cp -p ~/.ssh/authorized_keys ~/.ssh/authorized_keys.before-angi-nano
        [ -z \"\$(tail -c 1 ~/.ssh/authorized_keys)\" ] || echo >> ~/.ssh/authorized_keys
        echo \"restrict,command=\\\"\$HOME/angi-build/nano-agent/serve.sh\\\" $key angi-nano-build\" >> ~/.ssh/authorized_keys; }"
fi
echo "The Nano build service is ready on $server."
