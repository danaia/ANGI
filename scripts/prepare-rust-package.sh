#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
SOURCE=${AGX_RUST_PACKAGE_SOURCE:-"$ROOT"}
STAGE=${AGX_RUST_PACKAGE_STAGE:-"$ROOT/.cache/agx-package"}
mkdir -p "$STAGE/.cargo"
rsync -a --delete --delete-excluded --exclude='target/' "$SOURCE/crates/" "$STAGE/crates/"
install -m 644 "$SOURCE/Cargo.toml" "$SOURCE/Cargo.lock" "$SOURCE/rust-toolchain.toml" "$STAGE/"
install -D -m 644 "$SOURCE/brand/brand-bug.svg" "$STAGE/brand/brand-bug.svg"
vendor_options=()
if [[ ${1:-} == --desktop ]]; then
    vendor_options+=(--sync "$SOURCE/crates/agx-gui/Cargo.toml")
    install -D -m 644 "$SOURCE/brand/pebble-line/tokens.json" "$STAGE/brand/pebble-line/tokens.json"
    install -D -m 644 "$SOURCE/apps/agent/apps.json" "$STAGE/apps/agent/apps.json"
    install -D -m 644 "$SOURCE/apps/agent/skills/angi-os/manifest.json" "$STAGE/apps/agent/skills/angi-os/manifest.json"
    install -m 644 "$SOURCE/brand/brand-mark-text.svg" "$STAGE/brand/brand-mark-text.svg"
fi
# Repeated desktop builds can keep the vendored libraries while the lock files are unchanged.
locks=$(cat "$SOURCE/Cargo.lock" "$SOURCE/crates/agx-gui/Cargo.lock" 2>/dev/null | sha256sum | cut -d ' ' -f 1)
stamp="$STAGE/.cargo/vendor-locks"
if [[ -n ${AGX_RUST_PACKAGE_REUSE_VENDOR:-} && -d "$STAGE/vendor" && -f "$STAGE/.cargo/config.toml" &&
      $(cat "$stamp" 2>/dev/null) == "${1:-} $locks" ]]; then
    exit 0
fi
rm -f -- "$stamp"
"$ROOT/scripts/cargo.sh" vendor --locked --versioned-dirs --manifest-path "$SOURCE/Cargo.toml" \
    "${vendor_options[@]}" "$STAGE/vendor" > "$STAGE/.cargo/config.toml.tmp"
# Vendoring preserves archive modes. Packaged dependency sources must be readable by the build account.
chmod -R a+rX -- "$STAGE/vendor"
python3 - "$STAGE" <<'PY'
from pathlib import Path
import sys
stage = Path(sys.argv[1])
config = (stage / '.cargo/config.toml.tmp').read_text().replace(str(stage / 'vendor'), 'vendor')
(stage / '.cargo/config.toml').write_text(config)
(stage / '.cargo/config.toml.tmp').unlink()
PY
[[ -z ${AGX_RUST_PACKAGE_REUSE_VENDOR:-} ]] || printf '%s\n' "${1:-} $locks" > "$stamp"
