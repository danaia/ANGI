#!/bin/bash
# Runs inside the build container started by serve.sh. The gzipped binary goes to stdout, everything else to stderr.
set -euo pipefail
exec 3>&1 1>&2
request=$1 work=$2
# Same path as on the Nano, so paths compiled into tests work there.
source_dir=/var/lib/agx-data/angi-dev
rm -rf /build/new
mkdir -p /build/new /build/cargo-home
tar -xzf /source.tar.gz -C /build/new --no-same-owner --no-same-permissions
for lock in Cargo.lock crates/agx-gui/Cargo.lock; do
    cmp -s "/build/new/$lock" "$work/sources/source/$lock" || {
        echo "Build server: $lock changed, so new libraries are needed. Build once from the workstation to add them."
        exit 3
    }
done
mkdir -p "$source_dir/.cargo"
# Compare contents and leave times alone, so Cargo rebuilds only what changed.
rsync -rlpc --delete --exclude=/.cargo /build/new/ "$source_dir/"
rm -rf /build/new
sed "s|directory = \"vendor\"|directory = \"$work/sources/source/vendor\"|" "$work/sources/source/.cargo/config.toml" > "$source_dir/.cargo/config.toml"
source /environment
export HOME=/tmp CARGO_HOME=/build/cargo-home CARGO_TARGET_DIR=/build/target CARGO_INCREMENTAL=1
cd "$source_dir"
threads=$(nproc)
options=(--offline --locked --jobs "$(( threads > 24 ? 24 : threads ))" --target aarch64-unknown-linux-gnu
    --manifest-path crates/agx-gui/Cargo.toml --no-default-features --features kms,wayland)
strip_to_output() {
    aarch64-oe4t-linux-strip --remove-section=.comment --remove-section=.note -o /tmp/desktop "$1"
    gzip -2 < /tmp/desktop >&3
}
case "$request" in
    gui) cargo build --release "${options[@]}"
         strip_to_output "$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/agx-gui" ;;
    gui-check) cargo check "${options[@]}" ;;
    gui-test|gui-test-release)
        [[ $request == gui-test ]] || options+=(--release)
        cargo test --no-run "${options[@]}" --message-format=json-render-diagnostics > /tmp/messages
        binary=$(python3 -I -c '
import json, sys
found = [m["executable"] for m in map(json.loads, open("/tmp/messages")) if m.get("executable") and m["profile"]["test"]]
assert len(found) == 1, found
print(found[0])')
        strip_to_output "$binary" ;;
esac
