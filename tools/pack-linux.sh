#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
if [[ $(dpkg --print-architecture) != amd64 ]]; then
    echo 'Ciel 的 Debian 包需要在 amd64 环境构建' >&2
    exit 1
fi
metadata=$(cargo +nightly metadata --locked --no-deps --format-version 1)
version=$(jq -er '.packages[] | select(.name == "ciel") | .version' <<<"$metadata")
target=$(jq -er '.target_directory' <<<"$metadata")
if [[ $version == *+* || ( ${GITHUB_REF_TYPE:-} == tag && $GITHUB_REF_NAME != "v$version" ) ]]; then
    echo "版本号与发布标签不匹配或包含构建元数据，预期 v$version" >&2
    exit 1
fi

cargo +nightly build --release --locked --bin ciel
out="${1:-$target/distribution}"
mkdir -p "$out"
out=$(realpath "$out")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app_id=dev.ciel.Ciel
desktop="tools/linux/$app_id.desktop"
desktop-file-validate "$desktop"
install -Dm755 "$target/release/ciel" "$work/pkg/usr/bin/ciel"
install -Dm644 "$desktop" "$work/pkg/usr/share/applications/$app_id.desktop"
install -Dm644 assets/ciel.png "$work/pkg/usr/share/icons/hicolor/512x512/apps/$app_id.png"
install -Dm644 LICENSE "$work/pkg/usr/share/doc/ciel/copyright"
install -Dm644 tools/linux/debian/control "$work/debian/control"

cd "$work"
# Debian sorts '~beta' before the corresponding stable release.
cat >debian/changelog <<EOF
ciel (${version/-/\~}) unstable; urgency=medium

  * Ciel $version.

 -- isyuah <isyuah@users.noreply.github.com>  $(date -R)
EOF
mkdir -p pkg/DEBIAN
dpkg-shlibdeps pkg/usr/bin/ciel
dpkg-gencontrol -Ppkg
dpkg-deb --root-owner-group -Zxz --build pkg ciel_amd64.deb
mv ciel_amd64.deb "$out/ciel_amd64.deb"
