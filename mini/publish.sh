#!/bin/bash
# The release "mini", which always has the newest mini Linux. The Mini Linux workflow runs both.
#
#   mini/publish.sh sources OUTPUT DIR   after `build.sh all legal-info`: the sources and licences of what
#                                        is in OUTPUT/images, as DIR/macos-pc-mini-VERSION-sources.tar
#   mini/publish.sh release DIR COMMIT   puts DIR's files on the release, and takes older ones off it
#
# mini-latest.txt names the version that the installed systems download (mac-update): it is replaced once
# all else is there. It is a pre-release, as the repository's "latest" is the programs' (get.sh).
set -euo pipefail
die() { echo "publish.sh: $*" >&2; exit 1; }
version() { local v; read -r v _ <"$1/mini-latest.txt"; [[ $v =~ ^[0-9]{8}\.[0-9]{4}$ ]] || die "no version in $1"; echo "$v"; }

case ${1:-} in
sources)
  out=$(realpath "$2") dir=$3 v=$(version "$2/images"); mkdir -p "$dir"; tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  at=$tmp/macos-pc-mini-$v-sources; mkdir "$at"
  for f in sources licenses manifest.csv buildroot.config README; do ln -s "$out/legal-info/$f" "$at/$f"; done
  git -C "$out/../buildroot" archive --prefix=buildroot/ HEAD | gzip >"$at/buildroot.tar.gz"
  sed -n '1s/.* //p' "$out/target/opt/reims-vgpu/VERSION" >"$at/reims-vgpu-version.txt"
  cp "$at/reims-vgpu-version.txt" "$dir/"
  tar -chf "$dir/macos-pc-mini-$v-sources.tar" -C "$tmp" "${at##*/}" ;;
release)
  dir=$2 commit=$3 v=$(version "$2") base=$GITHUB_SERVER_URL/$GH_REPO programs=$(cat "$2/reims-vgpu-version.txt")
  (cd "$dir" && sha256sum -c mini-SHA256SUMS)
  tar -tf "$dir/macos-pc-mini-$v.tar" | grep -qx "$v/system.sqfs" || die "the update is of another version"
  # A run that took longer than a newer one must not put the older version back.
  if old=$(gh release download mini -p mini-latest.txt -O - 2>/dev/null); then
    [[ ! ${old%% *} > $v ]] || { echo "${old%% *} is out already, and is newer than $v."; exit 0; }
  fi
  cat >"$dir/notes.md" <<N
The newest version of the [mini Linux]($base/tree/mini-linux/mini), which starts a PC straight into macOS: **$v**.

- \`macos-pc-mini-$v.img\`: write it to a USB stick to install, or to update an installed one ("Update the Linux under macOS").
- \`macos-pc-mini-$v.tar\`: the update alone, for \`sudo mac-update\`. macOS and its files are not touched, and the version before stays as a fallback.

Built from [${commit:0:9}]($base/commit/$commit), and installed, started and updated in virtual machines, without macOS itself. It has no Apple files: macOS is downloaded from Apple on the PC.

**Sources and licences:** \`macos-pc-mini-$v-sources.tar\` has the sources, the licences and the build system (Buildroot) of its Linux programs, and this repository has the rest. reims-ctl and its QEMU are taken from [release $programs]($base/releases/tag/$programs), which has their source.
N
  if gh release view mini >/dev/null 2>&1; then
    gh api -X PATCH "repos/$GH_REPO/git/refs/tags/mini" -f sha="$commit" -F force=true >/dev/null || echo "::warning::the tag mini stays at an older commit"
  else gh release create mini --prerelease --latest=false --target "$commit" --title "Mini Linux" --notes-file "$dir/notes.md"
  fi
  put() { # RELEASE FILE: an upload can hang, so each has its time and is tried again.
    for _ in 1 2 3; do timeout 900 gh release upload "$1" "$2" --clobber && return; sleep 10; done
    echo "::error::$2 could not be uploaded"; return 1
  }
  for f in "$dir/macos-pc-mini-$v"{-sources.tar,.img,.tar} "$dir/mini-SHA256SUMS" "$dir/mini-latest.txt"; do put mini "$f"; done
  gh release edit mini --prerelease --latest=false --title "Mini Linux" --notes-file "$dir/notes.md"
  gh release view mini --json assets --jq '.assets[].name' | grep '^macos-pc-mini-' | grep -vF "macos-pc-mini-$v" |
    while read -r f; do gh release delete-asset mini "$f" -y; done
  # Systems installed before 2026-12-31 look for these two files on the latest release instead.
  latest=$(gh release view --json tagName --jq .tagName)
  [[ $latest != mini ]] || die "the mini release must not be the latest one"
  for f in "$dir/macos-pc-mini-$v.tar" "$dir/mini-latest.txt"; do put "$latest" "$f"; done
  gh release view "$latest" --json assets --jq '.assets[].name' | grep '^macos-pc-mini-' | grep -vF "macos-pc-mini-$v" |
    while read -r f; do gh release delete-asset "$latest" "$f" -y; done ;;
*) die "sources OUTPUT DIR, or release DIR COMMIT" ;;
esac
