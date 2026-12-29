#!/bin/bash
# Builds the mini Linux: the image for a USB stick, and the update for PCs that have it.
#
#   mini/build.sh [--archive FILE] [TARGET...]
#
# FILE is the ready-made programs, reims-vgpu-VERSION-linux-x86_64.tar.gz; without it, the newest
# release's is downloaded. TARGETs go to Buildroot (menuconfig, linux-rebuild all, source).
# It builds in MINI_BUILD, by default the folder mini-build beside this repository, which can't be in it,
# as cargo would take this repository's settings for the programs it builds. That takes 25 GB and two
# hours or more the first time. It must not run as root. Needs what Buildroot needs: a C and C++ compiler, make, perl, python3, rsync, cpio, unzip,
# bc, file, wget, zstd.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); repo=$(cd "$here/.." && pwd); out=${MINI_BUILD:-$(dirname "$repo")/mini-build}
BUILDROOT=2026.11 COMMIT=fdd5941e9753447802dc5fdcd67da3fc31f86659
RELEASES=https://github.com/cilyzero-oss/github-macos-thing/releases
archive=
if [[ ${1:-} == --archive ]]; then archive=$(realpath "$2"); shift 2; fi
[[ $(realpath -m "$out") != "$repo"/* ]] || { echo "build.sh: MINI_BUILD can't be inside the repository" >&2; exit 1; }
mkdir -p "$out/dl"
if [[ ! -d $out/buildroot ]]; then
  rm -rf "$out/buildroot.new"
  git clone -q --depth 1 -b $BUILDROOT https://gitlab.com/buildroot.org/buildroot.git "$out/buildroot.new"
  mv "$out/buildroot.new" "$out/buildroot"
fi
[[ $(git -C "$out/buildroot" rev-parse HEAD) == "$COMMIT" ]] || { echo "build.sh: $out/buildroot is not Buildroot $BUILDROOT" >&2; exit 1; }
if [[ -z $archive ]]; then
  curl -fsSL "$RELEASES/latest/download/SHA256SUMS" -o "$out/dl/SHA256SUMS"
  name=$(sed -nE 's/^[0-9a-f]+ [ *](reims-vgpu-.*-linux-x86_64\.tar\.gz)$/\1/p' "$out/dl/SHA256SUMS"); archive=$out/dl/$name
  [[ -f $archive ]] || { curl -fL "$RELEASES/latest/download/$name" -o "$archive.part" && mv "$archive.part" "$archive"; }
  (cd "$out/dl" && grep -F " $name" SHA256SUMS | sha256sum -c)
fi
export REIMS_ARCHIVE=$archive
# The commit's own time, so that a newer commit is a newer version.
export MINI_VERSION=${MINI_VERSION:-$(TZ=UTC git -C "$repo" log -1 --date=format-local:%Y%m%d.%H%M --format=%cd)}
export BR2_CCACHE_DIR=${BR2_CCACHE_DIR:-$out/ccache}
export BR2_DL_DIR=${BR2_DL_DIR:-$out/dl}
make=(make -C "$out/buildroot" O="$out/output" BR2_EXTERNAL="$here")
"${make[@]}" macos_pc_defconfig
# An option that Buildroot dropped for want of another would only show on a PC.
missing=$(grep -E '^BR2_[A-Z0-9_]+=' "$here/configs/macos_pc_defconfig" | grep -vxF -f "$out/output/.config" || true)
[[ -z $missing ]] || { echo "build.sh: Buildroot did not take these options:" >&2; echo "$missing" >&2; exit 1; }
"${make[@]}" "$@"
