#!/bin/bash
# `mac updates`: updates that install by themselves, and the tab for them in the Mac's System Settings.
#
#   updates.sh [--remove]
#
# On Linux it adds one service of your own user, mac-updates, and needs no root:
#   ~/.config/systemd/user/mac-updates.service, which runs os/updates/mac-updates
# The tab's installer shows up in the Mac by itself, on a disc called Files. Part of macOS on a PC,
# GPL-2.0-or-later OR LGPL-3.0-or-later.
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
UNIT=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/mac-updates.service
DATA=${XDG_DATA_HOME:-$HOME/.local/share}/reims-ctl
PORT=8137
die() { echo "mac updates: $*" >&2; exit 1; }
[[ $EUID != 0 ]] || die "run this as yourself, not as root"

case ${1:-} in
  --remove)
    systemctl --user disable --now mac-updates.service 2>/dev/null || true
    rm -fv "$UNIT"; rm -rf "$DATA/updates/"{auto-off,update.log,tab-seen,tab-offered,"Add PC Updates.pkg"}
    systemctl --user daemon-reload
    echo "Updates no longer install by themselves. To take the tab out of the Mac as well, run this in its Terminal:"
    echo "  sudo rm -rf '/Library/PreferencePanes/PC Updates.prefPane' '/Library/Application Support/PC Updates' /Library/LaunchDaemons/local.macos-on-a-pc.{updates,renew,drives}.plist"
    exit 0 ;;
  '') ;;
  *) die "unknown option $1" ;;
esac

command -v python3 >/dev/null || die "install Python first (Arch: sudo pacman -S python)"
python3 -c 'import tomllib' 2>/dev/null || die "Python 3.11 or newer is needed"
command -v reims-ctl >/dev/null || die "run ./mac setup first"
[[ $HERE != *[[:space:]%]* ]] || die "the folder's path has a space or a % in it, which this can't use: $HERE"
rm -f "$DATA/updates/"{tab-seen,tab-offered}   # asked for again, the tab is offered again
mkdir -p "$(dirname "$UNIT")"
cat > "$UNIT" <<X
# From \`mac updates\`.
[Unit]
Description=Updates of macOS on a PC, and the Mac's tab for them
[Service]
ExecStart=/usr/bin/env python3 -I $HERE/mac-updates
Environment="PATH=$(dirname "$(command -v reims-ctl)"):$HOME/.cargo/bin:/usr/local/bin:/usr/bin"
Restart=always
RestartSec=5
TimeoutStopSec=15
# A build must not take memory from the Mac: it is what goes first.
OOMScoreAdjust=800
OOMPolicy=continue
CPUWeight=idle
IOSchedulingClass=idle
[Install]
WantedBy=default.target
X
systemctl --user daemon-reload
systemctl --user enable mac-updates.service
systemctl --user restart mac-updates.service
for _ in {1..20}; do curl -sf "http://127.0.0.1:$PORT/status" >/dev/null && up=1 && break; sleep 0.5; done
[[ ${up:-} ]] || { journalctl --user -u mac-updates -n 20 --no-pager; die "the service did not start"; }
cat <<X

Updates now install by themselves while this PC is on. The Mac uses one from its next start.

For the tab in the Mac's System Settings, start the Mac and sign in. About three minutes after its start, a disc
called Files shows up in the Mac's Finder. Open "Add PC Updates" on it and enter the Mac's password: that is
needed once, and the tab keeps itself up to date. It is "PC Updates", at the end of System Settings' list.

If no disc shows up, this in the Mac's Terminal does the same:  curl -s 10.0.2.2:$PORT/mac | sh
X
