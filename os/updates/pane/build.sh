#!/bin/bash
# Builds the tab on a Mac, with Xcode's command line tools: os/updates/pane/build.sh OUT.tgz
# os/updates/tab.tgz is its result, which the Mac's add-tab.sh installs.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
b="$tmp/PC Updates.prefPane"
mkdir -p "$b/Contents/MacOS" "$b/Contents/Resources"
flags=(-fobjc-arc -Os -Wall -Wextra -Wno-unused-parameter -mmacosx-version-min=14.0)
clang "${flags[@]}" -framework AppKit -o "$tmp/icon" "$HERE/icon.m"
"$tmp/icon" "$b/Contents/Resources/icon.png"
clang "${flags[@]}" -arch arm64 -arch arm64e -bundle -framework AppKit -framework PreferencePanes \
  -o "$b/Contents/MacOS/PC Updates" "$HERE/Pane.m"
sed "s/@VERSION@/$(cat "$HERE/../tab-version")/" "$HERE/Info.plist" > "$b/Contents/Info.plist"
plutil -lint -s "$b/Contents/Info.plist"
codesign --force --sign - "$b"
COPYFILE_DISABLE=1 tar --no-mac-metadata --uid 0 --gid 0 -czf "$1" -C "$tmp" "PC Updates.prefPane"
