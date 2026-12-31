#!/bin/bash
# Buildroot runs this on the finished system before it is packed: post-build.sh TARGET. It adds this
# repository's part, and the programs (reims-ctl, its QEMU) from the archive that a release has.
#   REIMS_ARCHIVE  reims-vgpu-VERSION-linux-x86_64.tar.gz     MINI_VERSION  yyyymmdd.hhmm
set -euo pipefail
target=$1 repo=$(cd "$(dirname "$0")/.." && pwd)
pkg=$repo/os/pkg lib=$target/usr/lib/mac-session
: "${REIMS_ARCHIVE:?build.sh sets it}" "${MINI_VERSION:?build.sh sets it}"

rm -rf "$target/opt/reims-vgpu"; mkdir -p "$target/opt/reims-vgpu"
tar -xzf "$REIMS_ARCHIVE" -C "$target/opt/reims-vgpu" --strip-components 1
# Older programs build just as well, and only a real PC with two screens shows it.
oldest=2026-12-30T13:10:44Z
packed=$(sed -n 's/^committed //p' "$target/opt/reims-vgpu/VERSION")
[[ ! $packed < $oldest ]] || { echo "post-build.sh: the programs are of ${packed:-an unknown time}, and this needs $oldest or newer" >&2; exit 1; }
# Programs for guests that this system never runs.
rm -f "$target"/opt/reims-vgpu/qemu/bin/{qemu-system-x86_64,qemu-ga,qemu-io,qemu-storage-daemon,qemu-pr-helper,qemu-vmsr-helper}
echo 'update = "sudo mac-update"' > "$target/opt/reims-vgpu/packaged.toml"
ln -sf /opt/reims-vgpu/bin/reims-ctl /opt/reims-vgpu/bin/reims-ctl-gui "$target/usr/bin/"

install -m755 "$repo/mac" "$target/usr/bin/mac"
install -m755 "$pkg/mac-settings/mac-session" "$lib/mac-session"
install -m644 "$pkg/mac-settings/mac-performance.service" "$target/etc/systemd/system/mac-performance.service"
# The PC's drives in the Mac's Finder (`mac drives`, mac-drives.service).
install -m755 "$repo/os/dualboot/mount-drives" "$lib/mount-drives"
install -m644 "$repo/os/drives/nfs.py" "$lib/nfs.py"
# The Mac's PC Updates tab asks this (mac-updates.service).
install -d "$target/usr/lib/mac-updates"
install -m755 "$repo/os/updates/mac-updates" "$target/usr/lib/mac-updates/"
install -m644 "$repo"/os/updates/{tab.pkg,tab-version,add-tab.sh} "$target/usr/lib/mac-updates/"
# The session's settings: the installer's (70-mac.conf), without its bar and with this system's Wi-Fi.
# There is no XWayland here: the Mac's windows are Wayland's, and this sway takes no rule by class.
mkdir -p "$target/etc/mac-session" "$target/etc/udev/rules.d"
{ echo "# The Mac's session (mini/post-build.sh writes this from os/pkg/mac-settings/70-mac.conf)."
  echo "exec /usr/lib/mac-session/screens"
  sed -e '/^bar /d' -e '/^for_window \[class=/d' -e 's/foot nmtui connect/foot mac-wifi/' -e 's|s=/usr/lib/mac-session/mac-session;|s=/usr/lib/mac-session/start;|' \
    "$pkg/mac-settings/70-mac.conf"
  echo "include ~/.config/mac/*.conf"; } > "$target/etc/mac-session/sway.conf"
grep -q 'foot mac-wifi' "$target/etc/mac-session/sway.conf" && grep -q 's=/usr/lib/mac-session/start;' "$target/etc/mac-session/sway.conf"
# The USB rules, from the script that writes them on other systems.
usb_rule_header='' usb_rule='' usb_hold_rule=''
source <(grep -E '^usb_(rule_header|rule|hold_rule)=' "$repo/scripts/install-ctl.sh")
printf '%s\n' "${usb_rule_header:?}" "${usb_rule:?}" "${usb_hold_rule:?}" > "$target/etc/udev/rules.d/70-reims-ctl-usb.rules"

mkdir -p "$target/usr/share/fonts/vga"
python3 "$repo/mini/vga-font.py" "$BUILD_DIR"/linux-[0-9]*/lib/fonts/font_8x16.c "$target/usr/share/fonts/vga/vga.bdf"

echo "$MINI_VERSION" > "$lib/version"
echo "quiet loglevel=3 systemd.show_status=0 vt.global_cursor_default=0 panic=10" > "$lib/cmdline"
printf 'NAME="macOS on a PC"\nPRETTY_NAME="macOS on a PC (mini) %s"\nID=macos-pc-mini\nVERSION_ID=%s\nHOME_URL="https://github.com/cilyzero-oss/github-macos-thing"\n' \
  "$MINI_VERSION" "$MINI_VERSION" > "$target/usr/lib/os-release"
rm -f "$target/etc/os-release"; ln -s ../usr/lib/os-release "$target/etc/os-release"

# It would use the other systems' partitions on this disk: their swap, where one may sleep, and /home.
rm -f "$target/usr/lib/systemd/system-generators/systemd-gpt-auto-generator"

# Where the first stage mounts things, and what it keeps (initrd/init).
mkdir -p "$target"/{efi,data,home} "$target"/var/lib/{iwd,bluetooth,mac,systemd/timesync}
# Buildroot links parts of /var to memory; the journal is kept.
[[ ! -L $target/var/log ]] || rm "$target/var/log"; mkdir -p "$target/var/log/journal"
rm -f "$target/etc/machine-id"; : > "$target/etc/machine-id"
# The sound's services, in the session's own manager.
for w in "sockets.target pipewire.socket" "default.target wireplumber.service"; do
  read -r at unit <<<"$w"; mkdir -p "$target/etc/systemd/user/$at.wants"
  [[ -f $target/usr/lib/systemd/user/$unit ]] || { echo "post-build.sh: no $unit" >&2; exit 1; }
  ln -sf "/usr/lib/systemd/user/$unit" "$target/etc/systemd/user/$at.wants/$unit"
done
