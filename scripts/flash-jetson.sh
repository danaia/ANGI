#!/usr/bin/env bash
# Verify a locally built ANGI recovery bundle and prepare a regular USB image.
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)

usage() {
    echo "Usage: $0 --check BUNDLE"
    echo "       $0 --prepare-usb BUNDLE SECTORS OUTPUT.img"
    echo "       $0 --check-usb-image OUTPUT.img"
}
die() { echo "flash-jetson: $*" >&2; exit 1; }

action=${1:-}
verify_checksum() (
    cd -- "$(dirname -- "$1")"
    name=${1##*/}
    checksum="$name.sha256"
    [[ -f "$checksum" ]] || die "missing $checksum"
    read -r digest checksum_name extra < "$checksum"
    [[ "$digest" =~ ^[[:xdigit:]]{64}$ && "$checksum_name" == "$name" && -z "$extra" ]] ||
        die "invalid checksum file for $name"
    printf '%s  %s\n' "$digest" "$name" | sha256sum --strict -c -
)

case "$action:$#" in
    --check:2|--prepare-usb:4) ;;
    --check-usb-image:2)
        image=$(realpath -e -- "$2")
        [[ -f "$image" && "$image" == *.img ]] || die "expected a prepared USB image"
        [[ -f "$image.board" && $(<"$image.board") == orin-nano-super-usb ]] ||
            die "image lacks the ANGI Orin Nano Super USB board stamp"
        verify_checksum "$image"
        sfdisk --verify "$image"
        # Verify the filesystems at the vendor partition offsets before dd.
        sfdisk --json "$image" | python3 -c '
import json, subprocess, sys
table = json.load(sys.stdin)["partitiontable"]
if table["label"] != "gpt" or table["sectorsize"] != 512:
    sys.exit("expected a Jetson GPT using 512-byte sectors")
parts = {p.get("name", "").casefold(): p for p in table["partitions"]}
for name, filesystem in (("app", "ext4"), ("esp", "vfat")):
    part = parts.get(name)
    if part is None:
        sys.exit(f"missing Jetson partition {name}")
    probe = subprocess.run(
        ["blkid", "-p", "-o", "value", "-s", "TYPE",
         "-O", str(part["start"] * 512), "-S", str(part["size"] * 512), sys.argv[1]],
        capture_output=True, text=True,
    )
    if probe.returncode or probe.stdout.strip() != filesystem:
        sys.exit(f"expected {filesystem} filesystem in Jetson partition {name}")
' "$image"
        exit ;;
    --help:1|-h:1) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac
archive=$(realpath -se -- "$2")
[[ -f "$archive" ]] || die "expected a recovery bundle file"
bundle=${archive##*/}
case "$bundle" in
    angi-image-minimal-angi-orin-nano-super-usb.rootfs.tegraflash-tar.zst|\
    angi-image-minimal-jetson-orin-nano-devkit-nvme.rootfs.tegraflash-tar.zst) ;;
    *) die "expected an ANGI Orin Nano Super recovery bundle" ;;
esac
manifest="${archive%.tegraflash-tar.zst}.manifest"
[[ -s "$manifest" ]] || die "missing Jetson image package manifest"
for package in agx-runtime agx-desktop agx-web agx-sound libwpewebkit-2.0-1 weston \
    tegra-libraries-eglcore tegra-firmware-rtl8822 cuda-cudart; do
    awk -v package="$package" '$1 == package { found = 1 } END { exit !found }' "$manifest" ||
        die "image manifest lacks $package"
done
for module in nv-kernel-module-rtl8822ce nv-kernel-module-rtk-btusb; do
    # OpenEmbedded can append the kernel release to the module package name.
    grep -Eq "^$module(-[^[:space:]]+)?[[:space:]]" "$manifest" ||
        die "image manifest lacks $module"
done
scratch=$(dirname -- "$archive")
if [[ "$action" == --prepare-usb ]]; then
    [[ "$bundle" == *-usb.rootfs.* ]] || die "the selected bundle targets NVMe"
    [[ "$3" =~ ^[1-9][0-9]{0,10}$ ]] || die "supply the destination's count of 512-byte sectors"
    destination=$(realpath -m -- "$4")
    [[ ! -L "$4" && "$destination" == *.img ]] || die "choose a new regular .img file"
    for path in "$destination" "$destination.sha256" "$destination.board"; do
        [[ ! -e "$path" && ! -L "$path" ]] || die "output already exists: $path"
    done
    command -v sgdisk >/dev/null || die "sgdisk is required to prepare the GPT image"
    scratch=$(dirname -- "$destination")
fi
verify_checksum "$archive"

work=$(mktemp -d -- "$scratch/.jetson-flash.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
tar --zstd -xf "$archive" --no-same-owner -C "$work"
cd -- "$work"
[[ -x initrd-flash && -x doexternal.sh && -f .env.initrd-flash ]] ||
    die "missing OE4T recovery and external-storage metadata"
grep -xF 'BOARDID="3767"' boardvars.sh >/dev/null &&
    grep -xF 'BOARDSKU="0005"' boardvars.sh >/dev/null ||
    die "the bundle does not name the developer kit module"
expected_bootdev=nvme0n1p1
[[ "$bundle" == *-usb.rootfs.* ]] && expected_bootdev=sda1
grep -xF "BOOTDEV=\"$expected_bootdev\"" .env.initrd-flash >/dev/null ||
    die "bundle storage configuration does not match its name"
grep -xF 'ROOTFS_IMAGE="angi-image-minimal.ext4"' .env.initrd-flash >/dev/null ||
    die "bundle does not contain the expected ANGI root filesystem"
python3 "$ROOT/scripts/jetson_rootfs.py" angi-image-minimal.ext4
if [[ "$action" == --check ]]; then
    echo "Verified Jetson Orin Nano Super recovery bundle ($expected_bootdev)."
    exit 0
fi

./doexternal.sh -s "$3" -y -- angi-usb.img
[[ -f angi-usb.img && $(stat -c %s -- angi-usb.img) == "$(( $3 * 512 ))" ]] ||
    die "USB image has the wrong size"
sgdisk --verify angi-usb.img
digest=$(sha256sum angi-usb.img)
mv -Tn -- angi-usb.img "$destination"
[[ ! -e angi-usb.img ]] || die "the destination appeared during image preparation"
(set -o noclobber; printf '%s  %s\n' "${digest%% *}" "${destination##*/}" > "$destination.sha256")
(set -o noclobber; printf '%s\n' orin-nano-super-usb > "$destination.board")
printf 'Prepared USB image at %s\n' "$destination"
