#!/bin/sh
# Adds the "PC Updates" tab to this Mac's System Settings from its Terminal, for where the disc with the
# installer doesn't show up:  curl -s 10.0.2.2:8137/mac | sh
set -eu
[ "$(uname -s)" = Darwin ] || { echo "Run this in the Mac's Terminal, not in Linux." >&2; exit 1; }
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
curl -fsS http://10.0.2.2:8137/tab.pkg -o "$tmp/tab.pkg"
echo "This adds the PC Updates tab for every user of this Mac. It asks for the Mac's password."
sudo installer -pkg "$tmp/tab.pkg" -target /
killall "System Settings" 2>/dev/null || true
open "/Library/PreferencePanes/PC Updates.prefPane" || true
