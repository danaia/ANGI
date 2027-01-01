#!/bin/bash
# Forced SSH command on the build server for the Nano's build-only key. Installed by install.sh.
# Reads a gzipped desktop source archive on stdin and writes the gzipped ARM64 binary to stdout; messages go to
# stderr. Exit status 3 means the server cannot take the build now and the Nano should compile itself.
# The source is untrusted: it is unpacked and compiled only inside a container with no network, no
# capabilities, and no view of this account's files.
set -euo pipefail
base=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
work=$(cat "$base/work")
later() { echo "Build server: $*" >&2; exit 3; }

request=${SSH_ORIGINAL_COMMAND:-}
case "$request" in
    gui|gui-check|gui-test|gui-test-release) ;;
    *) echo 'This key can only request an ANGI desktop build.' >&2; exit 2 ;;
esac
exec 9> "$base/lock"
# Swarm agents can ask at the same time. Waiting here is far quicker than compiling on the Nano.
flock -n 9 || { echo 'Build server: waiting for another build to finish.' >&2; flock -w 900 9 || later 'other builds are taking too long.'; }
memory=$(awk '/MemAvailable/ {print int($2/1048576)}' /proc/meminfo)
(( memory >= 11 )) || later "only $memory GB of memory is free and a build needs 11 GB."
[[ -d "$work/sources/source/vendor" ]] || later 'the toolchain is missing. Run a desktop build from the workstation first.'

limit=$((64 * 1024 * 1024))
head -c "$((limit + 1))" > "$base/source.tar.gz"
(( $(stat -c %s "$base/source.tar.gz") <= limit )) || { echo 'The source archive is too large.' >&2; exit 2; }
mkdir -p "$base/data/source" "$base/data/build"
docker rm -f angi-nano-build > /dev/null 2>&1 || true
trap 'docker kill angi-nano-build > /dev/null 2>&1 || true' EXIT HUP INT TERM
timeout 1200 docker run --rm --name angi-nano-build --pull never --network none --read-only \
    --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges \
    --memory 20g --memory-swap 20g --pids-limit 4096 --cpu-shares 512 --tmpfs /tmp:exec,size=2g,mode=1777 \
    -v /usr:/usr:ro -v /etc/alternatives:/etc/alternatives:ro -v /etc/ld.so.cache:/etc/ld.so.cache:ro \
    -v "$work:$work:ro" -v "$base/environment:/environment:ro" -v "$base/compile.sh:/compile.sh:ro" \
    -v "$base/source.tar.gz:/source.tar.gz:ro" -v "$base/data/build:/build" \
    -v "$base/data/source:/var/lib/agx-data/angi-dev" \
    angi-empty:1 /usr/bin/bash /compile.sh "$request" "$work" < /dev/null &
wait $!
