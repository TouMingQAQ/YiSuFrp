#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
# Select frpc by the Rust target, including when cross-compiling on x64.
target=${CARGO_BUILD_TARGET:-$(rustc -vV | sed -n 's/^host: //p')}
case "$target" in
  x86_64-unknown-linux-gnu)
    arch=x64
    frp_arch=amd64
    machine=X86-64
    sha=2cd1ea94ad059d457d52a74a5346fa7807ed196187405e834f5547df20ee4394
    ;;
  aarch64-unknown-linux-gnu)
    arch=arm64
    frp_arch=arm64
    machine=AArch64
    sha=3e871c34999cc25a20078fe3ccd3e58c6bdd339abe7a07320c5431cb08f0ce2d
    ;;
  *)
    echo "Unsupported Linux client target: $target" >&2
    exit 1
    ;;
esac

version=0.72.1
archive="frp_${version}_linux_${frp_arch}"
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
install -Dm755 "YiSuFrp/target/${CARGO_BUILD_TARGET:+$target/}release/yisufrp" "$work/YiSuFrp/YiSuFrp"
install -m755 "$work/$archive/frpc" "$work/YiSuFrp/frpc"
install -m644 "$work/$archive/LICENSE" "$work/YiSuFrp/frp-LICENSE"
for binary in YiSuFrp frpc; do
  if ! LC_ALL=C readelf -h "$work/YiSuFrp/$binary" | grep -Eq "Machine:.*$machine$"; then
    echo "Expected $machine executable: $binary" >&2
    exit 1
  fi
done
tar -czf "dist/YiSuFrp-linux-$arch.tar.gz" -C "$work" YiSuFrp
