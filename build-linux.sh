#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(uname -sm) != "Linux x86_64" ]]; then
  echo "This package requires a native x86_64 Linux build." >&2
  exit 1
fi

version=0.72.1
archive="frp_${version}_linux_amd64"
sha=2cd1ea94ad059d457d52a74a5346fa7807ed196187405e834f5547df20ee4394
mkdir -p .build dist
work=$(mktemp -d .build/client-linux.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
if [[ ! -f ".build/$archive.tar.gz" ]]; then
  curl -fLsS --retry 3 -o "$work/frp.tar.gz" \
    "https://github.com/fatedier/frp/releases/download/v$version/$archive.tar.gz"
  echo "$sha  $work/frp.tar.gz" | sha256sum -c -
  mv "$work/frp.tar.gz" ".build/$archive.tar.gz"
fi
echo "$sha  .build/$archive.tar.gz" | sha256sum -c -
tar -xzf ".build/$archive.tar.gz" -C "$work" "$archive/frpc" "$archive/LICENSE"

cargo build --manifest-path YiSuFrp/Cargo.toml --target-dir YiSuFrp/target --release --locked
install -Dm755 YiSuFrp/target/release/yisufrp "$work/YiSuFrp/YiSuFrp"
install -m755 "$work/$archive/frpc" "$work/YiSuFrp/frpc"
install -m644 "$work/$archive/LICENSE" "$work/YiSuFrp/frp-LICENSE"
tar -czf dist/YiSuFrp-linux-x64.tar.gz -C "$work" YiSuFrp
