#!/bin/bash
# Builds the tab on a Mac, with Xcode's command line tools: os/updates/pane/build.sh OUT.pkg
# os/updates/tab.pkg is its result, an installer for the tab and its three daemons.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
root=$tmp/root b="$tmp/root/Library/PreferencePanes/PC Updates.prefPane"
mkdir -p "$b/Contents/MacOS" "$b/Contents/Resources"
flags=(-fobjc-arc -Os -Wall -Wextra -Wno-unused-parameter -mmacosx-version-min=14.0)
clang "${flags[@]}" -framework AppKit -o "$tmp/icon" "$HERE/icon.m"
"$tmp/icon" "$b/Contents/Resources/icon.png"
clang "${flags[@]}" -arch arm64 -arch arm64e -bundle -framework AppKit -framework PreferencePanes \
  -o "$b/Contents/MacOS/PC Updates" "$HERE/Pane.m"
sed "s/@VERSION@/$(cat "$HERE/../tab-version")/" "$HERE/Info.plist" > "$b/Contents/Info.plist"
plutil -lint -s "$b/Contents/Info.plist"
codesign --force --sign - "$b"
mkdir -p "$root/Library/LaunchDaemons" "$root/Library/Application Support/PC Updates"
for d in updates renew drives; do
  plutil -lint -s "$HERE/$d.plist"; install -m 644 "$HERE/$d.plist" "$root/Library/LaunchDaemons/local.macos-on-a-pc.$d.plist"
done
install -m 755 "$HERE/renew" "$HERE/drives" "$root/Library/Application Support/PC Updates/"
mkdir "$tmp/scripts"; install -m 755 "$HERE/scripts/postinstall" "$tmp/scripts/"
# The installer would else put the tab wherever this Mac has a copy of it.
pkgbuild --analyze --root "$root" "$tmp/parts.plist"
plutil -replace 0.BundleIsRelocatable -bool NO "$tmp/parts.plist"
pkgbuild --root "$root" --component-plist "$tmp/parts.plist" --scripts "$tmp/scripts" --ownership recommended \
  --identifier local.macos-on-a-pc.updates --version "$(cat "$HERE/../tab-version")" --install-location / "$tmp/part.pkg"
cat > "$tmp/dist.xml" <<X
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>PC Updates</title>
  <options customize="never" require-scripts="false" hostArchitectures="arm64"/>
  <domains enable_anywhere="false" enable_currentUserHome="false" enable_localSystem="true"/>
  <choices-outline><line choice="tab"/></choices-outline>
  <choice id="tab" title="PC Updates"><pkg-ref id="local.macos-on-a-pc.updates"/></choice>
  <pkg-ref id="local.macos-on-a-pc.updates">part.pkg</pkg-ref>
</installer-gui-script>
X
productbuild --distribution "$tmp/dist.xml" --package-path "$tmp" "$1"
