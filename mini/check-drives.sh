#!/bin/bash
# The parts of check.py's step "drives" that run in the virtual machine, as root: check-drives.sh PART. The PC
# has a second disk, /dev/vdb, with what a PC can have: Windows' drives, one of them left unclean, other
# Linuxes, and another Mac's partition.
set -euo pipefail
at=/run/media/mac
as() { su - mac -c "$1"; }
case $1 in
make)
  sfdisk -q /dev/vdb <<T
label: gpt
size=1500M, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
size=300M, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
size=300M, name=root
size=300M
size=300M, name=macos-data
T
  udevadm settle
  mkfs.ntfs -Q -q -L hdd /dev/vdb1; mkfs.ntfs -Q -q -L unclean /dev/vdb2
  mkfs.ext4 -q -L arch /dev/vdb3; mkfs.ext4 -q -L "Képek 1" /dev/vdb4; mkfs.ext4 -q -L macos-data /dev/vdb5
  mount -t ntfs3 -o iocharset=utf8 /dev/vdb1 /mnt
  for d in a b "c é"; do mkdir "/mnt/$d"; cp -r /usr/share/X11 "/mnt/$d/"; dd if=/dev/urandom of="/mnt/$d/big" bs=1M count=30 2>/dev/null; done
  (cd /mnt; find . -type f ! -name sums -print0 | xargs -0 sha256sum > /tmp/sums; mv /tmp/sums .; wc -l < sums); umount /mnt
  # Windows' check is asked for, as after a shutdown that went wrong.
  ntfsresize --force --force --no-progress-bar --size 250M /dev/vdb2 </dev/null >/dev/null
  mount /dev/vdb3 /mnt; mkdir -p /mnt/usr/lib; echo ID=arch > /mnt/usr/lib/os-release; umount /mnt
  # A stand-in for the Mac, as reims-ctl keeps it. It is never started.
  as 'd=~/.local/share/reims-ctl/vms/mac; mkdir -p $d ~/.config/reims-ctl; truncate -s 1G $d/disk.img; truncate -s 1M $d/aux.img
    printf "[[vm]]\nname = \"mac\"\ndir = \"%s\"\n" $d > ~/.config/reims-ctl/vms.toml
    printf "name = \"mac\"\nprofile = \"vmapple-arm64\"\ncpus = 4\nmemory_mib = 8192\ndisk = \"disk.img\"\ndisk_format = \"raw\"\n[vmapple]\naux = \"aux.img\"\necid = \"0x1234\"\n[network]\nenabled = true\nmac = \"52:54:00:55:cc:ab\"\n" > $d/vm.toml
    reims-ctl show mac' ;;
off)
  # Nothing is mounted before it is turned on.
  [[ $(systemctl is-active mac-drives) == active ]] && ! grep /dev/vdb /proc/mounts && as 'mac drives' | grep -x 'Turn it on with:  mac drives on' ;;
on)
  as 'mac drives on; reims-ctl show mac | grep guestfwd'; grep /dev/vdb /proc/mounts ;;
list)
  # Those three, the unclean one to read alone, and nothing else.
  said=$(as 'mac drives'); echo "$said"
  grep -qE "^  hdd +$at/hdd$" <<<"$said"; grep -qE "^  Képek 1 +$at/Képek 1$" <<<"$said"
  grep -qE "^  unclean +$at/unclean  .*Windows has to be shut down fully first" <<<"$said"
  [[ $(grep -c '^  ' <<<"$said") == 3 ]]
  grep -q " $at/hdd ntfs3 rw," /proc/mounts; grep -q " $at/unclean ntfs3 ro," /proc/mounts
  ! grep -E '/dev/vdb[35] ' /proc/mounts ;;
serve)
  # What the Mac is answered, through the command that QEMU runs for it.
  cat > /tmp/get.py <<'P'
import socket, subprocess
a, b = socket.socketpair()
subprocess.Popen(["bash", "/usr/bin/mac", "drives", "serve"], stdin=b, stdout=b); b.close()
a.sendall(b"GET /drives HTTP/1.0\r\n\r\n"); print(a.makefile("rb").read().decode())
P
  said=$(as 'python3 /tmp/get.py'); echo "$said"; [[ $(tail -n 3 <<<"$said" | sort | tr '\n' ,) == "Képek 1,hdd,unclean," ]] ;;
write)
  # The server on Windows' drive, given a folder there as if it were the whole of it (os/drives/check-pc.py).
  mkdir -p /tmp/w/m "$at/hdd/try"; chown -R mac: /tmp/w "$at/hdd/try"; mount -o bind "$at/hdd/try" /tmp/w/m
  s=0; as "python3 /usr/lib/mac-session/check-pc.py $at/hdd/try /tmp/w ntfs3" || s=1
  umount /tmp/w/m; rm -r "$at/hdd/try"; exit $s ;;
same)
  cd "$at/hdd"; sha256sum -c sums | grep -v ': OK$' && exit 1
  [[ $(find . -type f ! -name sums | wc -l) == "$(wc -l < sums)" ]] ;;
again)
  # After a restart it is all there by itself, and Windows' drive was left clean: else it could only be read.
  for ((i = 0; i < 60; i++)); do [[ $(systemctl is-active mac-drives) != active ]] || break; sleep 1; done
  journalctl -b -u mac-drives -o cat --no-pager; bash "$0" list ;;
asleep)
  # Windows went to sleep: its drives are not written to.
  echo hibr > "$at/hdd/hiberfil.sys"; for d in "$at"/*; do umount "$d"; done; rmdir "$at"/*
  as 'mac drives on'; [[ $(grep -c "$at/.* ntfs3 ro," /proc/mounts) == 2 ]]; ! grep "$at/.* ntfs3 rw," /proc/mounts
  if echo x > "$at/hdd/x"; then exit 1; fi 2>/dev/null ;;
esac
