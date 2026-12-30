#!/bin/bash
# `mac dualboot`: a second entry in this PC's boot menu that starts the Linux already on it straight
# into the Mac, full screen, without the desktop. It makes no partition, copies no system and leaves
# the other entries and the default as they are. `mac dualboot --remove` takes all of it away.
#
#   dualboot.sh [--remove] [--yes]
#
# What it adds, and nothing else:
#   /usr/local/lib/mac-dualboot/             the session, its sway configuration, and what was set
#   /etc/systemd/system/macos.target         and mac-session, mac-desktop, mac-performance, mac-drives .service
#   /etc/polkit-1/rules.d/49-mac-dualboot.rules, so that macOS's Restart comes back to macOS
#   the entry: loader/entries/macos.conf (systemd-boot), or /etc/grub.d/42_macos (GRUB)
# It needs sway, foot, jq and Xwayland, and installs them on Arch. Part of macOS on a PC, GPL-2.0-or-later OR
# LGPL-3.0-or-later.
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); REPO=$(cd "$HERE/../.." && pwd)
LIB=/usr/local/lib/mac-dualboot UNITS=/etc/systemd/system
POLKIT=/etc/polkit-1/rules.d/49-mac-dualboot.rules
UNIT_FILES=(macos.target mac-session.service mac-desktop.service mac-performance.service mac-drives.service)
die() { echo "mac dualboot: $*" >&2; exit 1; }

# --- as root ---------------------------------------------------------------------------------

esp() { bootctl --print-boot-path 2>/dev/null || true; }

as_root_remove() {
  local boot; boot=$(esp)
  if [[ -n $boot && -f $boot/loader/entries/macos.conf ]]; then rm -v "$boot/loader/entries/macos.conf"; fi
  if [[ -f $LIB/timeout-set ]]; then bootctl set-timeout "" || true; fi
  if [[ -f /etc/grub.d/42_macos ]]; then rm -v /etc/grub.d/42_macos; grub-mkconfig -o /boot/grub/grub.cfg; fi
  local u; for u in "${UNIT_FILES[@]}"; do rm -fv "$UNITS/$u"; done
  rm -fv $POLKIT
  rm -rfv /usr/local/lib/mac-dualboot
  systemctl daemon-reload
}

# The entry of the running system, with the Mac's target on its command line.
entry_systemd_boot() {
  local boot current file timeout
  boot=$(esp); [[ -n $boot ]] || die "no boot partition found"
  current=$(bootctl status 2>/dev/null | sed -n 's/^ *Current Entry: *//p' | head -1)
  file=$boot/loader/entries/macos.conf
  mkdir -p "$boot/loader/entries"
  if [[ $current == *.efi && -f $boot/EFI/Linux/$current ]]; then
    # A unified kernel image: the same file, which a kernel update writes anew in place. Its own
    # command line gives way to the entry's, unless Secure Boot is on.
    [[ $(bootctl status 2>/dev/null) != *"Secure Boot: enabled"* ]] || die "Secure Boot is on, which keeps a unified kernel image to its own command line"
    { printf 'title macOS\nsort-key zz-macos\nefi /EFI/Linux/%s\noptions %s systemd.unit=macos.target\n' "$current" "$(running_cmdline)"; } > "$file.new"
  elif [[ $current == *.conf && -f $boot/loader/entries/$current ]]; then
    grep -q "$(uname -r)" "$boot/loader/entries/$current" && die "this system names its boot entries by kernel version, which this can't follow yet"
    { sed -E '/^(title|sort-key|version|machine-id)[[:space:]]/d; s/^(options[[:space:]].*)$/\1 systemd.unit=macos.target/' "$boot/loader/entries/$current"
      printf 'title macOS\nsort-key zz-macos\n'; } > "$file.new"
    grep -q systemd.unit=macos.target "$file.new" || echo 'options systemd.unit=macos.target' >> "$file.new"
  else rm -f "$file.new"; die "can't tell which boot entry this system started from (${current:-none})"
  fi
  mv "$file.new" "$file"
  echo "The boot entry, $file:"; sed 's/^/    /' "$file"
  # The menu has to show. A time set in loader.conf stays, unless it is none.
  timeout=$(sed -n 's/^timeout[[:space:]]*//p' "$boot/loader/loader.conf" 2>/dev/null | tail -1)
  if [[ -z $timeout || $timeout == 0 || $timeout == menu-hidden ]]; then bootctl set-timeout 5 && : > "$LIB/timeout-set"; fi
}

running_cmdline() { if [[ -s /etc/kernel/cmdline ]]; then grep -v '^#' /etc/kernel/cmdline | tr '\n' ' ' | sed 's/ *$//'; else sed -E 's/(^| )(BOOT_IMAGE|initrd|systemd\.unit)=[^ ]*//g; s/^ *//' /proc/cmdline; fi; }

# GRUB's first Linux entry, as its own script writes it at each update, with the target added.
entry_grub() {
  cat > /etc/grub.d/42_macos <<'X'
#!/bin/sh
# From `mac dualboot`: GRUB's first Linux entry, started straight into the Mac.
set -e
/etc/grub.d/10_linux 2>/dev/null | awk '
  !on && /^menuentry / { on = 1; sub(/^menuentry .[^'\''"]*./, "menuentry '\''macOS'\''"); gsub(/gnulinux-simple/, "macos") }
  on { if ($1 ~ /^linux/) $0 = $0 " systemd.unit=macos.target"; print; if (/^}/) exit }'
X
  chmod 755 /etc/grub.d/42_macos
  grub-mkconfig -o /boot/grub/grub.cfg
  grep -q systemd.unit=macos.target /boot/grub/grub.cfg || { rm /etc/grub.d/42_macos; grub-mkconfig -o /boot/grub/grub.cfg; die "GRUB's menu did not take the entry"; }
}

as_root_install() { # USER HOME REPO SWAY-EXTRAS XKB
  local user=$1 home=$2 repo=$3 extras=$4 layout=$5
  # The Mac's windows open through Xwayland there.
  if ! { command -v sway && command -v foot && command -v jq && command -v Xwayland; } >/dev/null; then
    command -v pacman >/dev/null || die "install sway, foot, jq and Xwayland first"
    pacman -S --needed --noconfirm sway foot jq xorg-xwayland
  fi
  install -Dm755 "$repo/os/pkg/mac-settings/mac-session" $LIB/mac-session
  install -Dm755 "$repo/os/dualboot/mount-drives" $LIB/mount-drives
  mkdir -p $LIB/bin
  printf '#!/bin/bash\nexec bash %q "$@"\n' "$repo/mac" > $LIB/bin/mac; chmod 755 $LIB/bin/mac
  { echo "# The Mac's session (mac dualboot)."; printf '%s\n' "$extras"
    # The installer's part of the session, without what is only on a system it set up.
    sed -e '/^bar /d' -e '/^output \* bg/d' -e "s|/usr/lib/mac-session/mac-session|$LIB/mac-session|g" "$repo/os/pkg/mac-settings/70-mac.conf"; } > $LIB/sway.conf
  install -m644 "$repo/os/pkg/mac-settings/mac-performance.service" $UNITS/mac-performance.service
  cat > $UNITS/macos.target <<X
[Unit]
Description=The Mac, full screen, without the desktop
Requires=multi-user.target
After=multi-user.target
Conflicts=rescue.service rescue.target
Wants=mac-session.service mac-performance.service mac-drives.service
AllowIsolate=yes
X
  cat > $UNITS/mac-session.service <<X
[Unit]
Description=The Mac's session
After=systemd-user-sessions.service getty@tty1.service plymouth-quit-wait.service systemd-logind.service
Conflicts=getty@tty1.service
OnFailure=mac-desktop.service

[Service]
User=$user
PAMName=login
WorkingDirectory=$home
Environment="PATH=$LIB/bin:$home/.cargo/bin:$repo/bin:/usr/local/bin:/usr/bin" SHELL=/bin/bash
Environment=MAC_DUALBOOT=1 MAC_BOOT_ENTRY=$([[ $(bootctl status 2>/dev/null) != *"Current Entry:"* ]] || echo macos.conf)
Environment=XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=sway WLR_RENDERER_ALLOW_SOFTWARE=1 SWAY_UNSUPPORTED_GPU=true $layout
ExecStart=/usr/bin/sway --config $LIB/sway.conf
TTYPath=/dev/tty1
TTYReset=yes
TTYVHangup=yes
TTYVTDisallocate=yes
StandardInput=tty-fail
StandardOutput=journal
StandardError=journal
UtmpIdentifier=tty1
UtmpMode=user
X
  # The PC's drives, for Finder (mac drives). The session doesn't wait for it: a drive can be slow.
  cat > $UNITS/mac-drives.service <<X
[Unit]
Description=This PC's drives, for the Mac's Finder
After=local-fs.target
[Service]
Type=oneshot
RemainAfterExit=yes
# A hard disk can take a while to show up.
ExecStartPre=-/usr/bin/udevadm settle --timeout=30
ExecStart=$LIB/mount-drives $user
X
  cat > $UNITS/mac-desktop.service <<X
[Unit]
Description=The desktop, where the Mac's session can't start
[Service]
Type=oneshot
ExecStart=/usr/bin/systemctl --no-block isolate graphical.target
X
  # macOS's Restart picks the macOS entry for the next start, which a session may not do by itself.
  mkdir -p /etc/polkit-1/rules.d
  cat > $POLKIT <<X
// From \`mac dualboot\`: macOS's Restart comes back to macOS.
polkit.addRule(function (action, subject) {
  if (action.id == "org.freedesktop.login1.set-reboot-to-boot-loader-entry" && subject.user == "$user" && subject.active) return polkit.Result.YES;
});
X
  chmod 644 $POLKIT
  systemctl daemon-reload
  systemd-analyze verify $UNITS/macos.target $UNITS/mac-session.service 2>&1 | grep -i mac- || true
  if [[ $(bootctl status 2>/dev/null) == *"Current Entry:"* ]]; then entry_systemd_boot
  elif command -v grub-mkconfig >/dev/null && [[ -f /boot/grub/grub.cfg ]]; then entry_grub
  else die "this works with systemd-boot and GRUB so far, and this PC seems to use neither"
  fi
}

# What `mac updates` keeps of the entry: a newer session script, and the sum of root's part as installed.
UPDATES=${XDG_DATA_HOME:-$HOME/.local/share}/reims-ctl/updates
case ${1:-} in
  --root-install) shift
    # In a process of its own, so that any step that fails ends it.
    bash "$0" --root-steps "$@" || { echo "That did not work, so it is being taken away again." >&2; as_root_remove >/dev/null 2>&1; exit 1; }
    exit 0 ;;
  --root-steps) shift; as_root_install "$@"; exit 0 ;;
  --root-remove) as_root_remove; exit 0 ;;
esac

# --- as the person ---------------------------------------------------------------------------

[[ $EUID != 0 ]] || die "run this as yourself, not as root: it asks for your password when it needs it"
yes=0 remove=0
for a in "$@"; do case $a in --yes) yes=1 ;; --remove) remove=1 ;; *) die "unknown option $a" ;; esac; done
if ((remove)); then
  sudo bash "$HERE/dualboot.sh" --root-remove; rm -f "$UPDATES/mac-session" "$UPDATES/entry-sum"; echo "The macOS entry is gone. sway, foot, jq and Xwayland stay installed; your Mac is untouched."; exit 0
fi

# kscreen-doctor's list as sway's settings: the Mac goes on the main screen, workspace 1.
screens() {
  awk '
    /^Output:/ { name = $3 }
    $1 == "priority" && $2 == 1 {
      print "workspace 1 output " name
      print "assign [app_id=\"^mac-session$\"] workspace number 1"
      print "exec swaymsg workspace number 1" }
    $1 == "Geometry:" { split($2, at, ","); print "output " name " pos " at[1] " " at[2] }
    { for (i = 1; i <= NF; i++) if ($i ~ /^[0-9]+:[0-9]+x[0-9]+@[0-9.]+!?\*/) {
        m = $i; sub(/^[0-9]+:/, "", m); gsub(/[!*]/, "", m); print "output " name " mode " m "Hz" } }'
}
# The screens as the desktop has them, where KDE tells: the main one, and each one's refresh rate.
extras=''
if command -v kscreen-doctor >/dev/null; then
  extras=$(kscreen-doctor -o 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g' | screens || true)
fi
layout=$(localectl status 2>/dev/null | sed -n 's/^ *X11 Layout: *//p' || true)
if [[ -z $layout || $layout == '(unset)' ]]; then layout=$(sed -n 's/^LayoutList=//p' ~/.config/kxkbrc 2>/dev/null | head -1 || true); fi
[[ $layout =~ ^[a-z,]+$ ]] && layout=XKB_DEFAULT_LAYOUT=$layout || layout=

echo "This adds \"macOS\" to the menu this PC starts with. It starts your Linux straight into the Mac,"
echo "on all your screens, and shutting macOS down turns the PC off. Your usual entry stays, and stays first."
echo "The macOS entry asks for no Linux password: anyone who can start this PC can choose it, and open"
echo "a terminal with your files from there."
echo "With  mac drives  on, that entry also mounts this PC's other drives, so that Finder can show them."
echo "It installs sway, foot, jq and Xwayland if they are missing. Undo it with:  mac dualboot --remove"
if ((!yes)); then read -rp "Continue? [y/N] " a; [[ $a == [yY]* ]] || exit 1; fi
sudo bash "$HERE/dualboot.sh" --root-install "$USER" "$HOME" "$REPO" "$extras" "$layout"
rm -f "$UPDATES/mac-session"; mkdir -p "$UPDATES"
cat "$HERE/"{dualboot.sh,mount-drives} "$REPO/os/pkg/mac-settings/"{70-mac.conf,mac-performance.service} | sha256sum | cut -d' ' -f1 > "$UPDATES/entry-sum"
echo; echo "Done. Restart the PC and choose macOS in the menu."
