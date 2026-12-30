#!/bin/sh
# Adds the "PC Updates" tab to this Mac's System Settings. From `mac updates` on the PC:
#   curl -s 10.0.2.2:8137/mac | sh
# It adds the tab, and a daemon by which the tab reaches the PC: macOS asks before an app may use the
# local network, which 10.0.2.2 is, and System Settings can't be let. The daemon takes nothing but
# connections on this Mac's own socket file, and passes them on to the PC's port 8137.
set -eu
PC=10.0.2.2:8137
PANE="/Library/PreferencePanes/PC Updates.prefPane"
LABEL=local.macos-on-a-pc.updates
PLIST=/Library/LaunchDaemons/$LABEL.plist
[ "$(uname -s)" = Darwin ] || { echo "Run this in the Mac's Terminal, not in Linux." >&2; exit 1; }
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
curl -fsS "http://$PC/tab.tgz" -o "$tmp/tab.tgz"
tar -xzf "$tmp/tab.tgz" -C "$tmp"
codesign --verify "$tmp/PC Updates.prefPane"
cat > "$tmp/$LABEL.plist" <<X
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$LABEL</string>
<key>ProgramArguments</key><array><string>/usr/bin/nc</string><string>10.0.2.2</string><string>8137</string></array>
<key>UserName</key><string>nobody</string>
<key>inetdCompatibility</key><dict><key>Wait</key><false/></dict>
<key>Sockets</key><dict><key>Listener</key><dict>
<key>SockPathName</key><string>/var/run/$LABEL.sock</string>
<key>SockPathMode</key><integer>438</integer>
</dict></dict>
</dict></plist>
X
echo "This adds the PC Updates tab for every user of this Mac. It asks for the Mac's password."
sudo sh -eu -c '
  launchctl bootout "system/$3" 2>/dev/null || true
  mkdir -p /Library/PreferencePanes
  rm -rf "$2"; cp -R "$1/PC Updates.prefPane" "$2"; chown -R root:wheel "$2"; chmod -R go-w "$2"
  install -o root -g wheel -m 644 "$1/$3.plist" "$4"
  launchctl bootstrap system "$4"' sh "$tmp" "$PANE" "$LABEL" "$PLIST"
killall "System Settings" 2>/dev/null || true
open "$PANE" 2>/dev/null || true
echo "Done. It is \"PC Updates\", at the end of System Settings' list."
