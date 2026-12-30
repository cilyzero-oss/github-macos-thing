#!/bin/bash
# Buildroot runs this once the system is packed: post-image.sh IMAGES. It makes the first stage's
# archive (initrd), the update (macos-pc-mini-VERSION.tar) and the stick's image (.img).
set -euo pipefail
images=$1 here=$(cd "$(dirname "$0")" && pwd) v=${MINI_VERSION:?build.sh sets it}
target=$TARGET_DIR host=$HOST_DIR tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

# --- The first stage: BusyBox, e2fsck and their libraries, behind the CPUs' microcode.
root=$tmp/root; mkdir -p "$root"/{usr/bin,usr/lib,proc,sys,dev,efi,disk,lower,over,root,etc}
ln -s usr/bin "$root/bin"; ln -s usr/bin "$root/sbin"; ln -s bin "$root/usr/sbin"; ln -s usr/lib "$root/lib"; ln -s usr/lib "$root/lib64"; ln -s lib "$root/usr/lib64"
add() { # FILE: a program or a library, with what it needs
  local to=$1 lib; [[ -e $root/$to ]] || { cp -L "$target/$to" "$root/$to"
    while read -r lib; do add "usr/lib/$lib"; done < <("$host"/bin/*-linux-gnu-readelf -d "$target/$to" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'); }
}
add usr/bin/busybox; add usr/lib/ld-linux-x86-64.so.2
fsck=$(cd "$target" && ls usr/sbin/e2fsck usr/bin/e2fsck 2>/dev/null | head -n 1); cp -L "$target/$fsck" "$root/usr/bin/e2fsck"
while read -r lib; do add "usr/lib/$lib"; done < <("$host"/bin/*-linux-gnu-readelf -d "$target/$fsck" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
for a in sh mount umount cat awk sleep mkdir chmod losetup findfs blkid switch_root reboot setsid cttyhack tr ls dmesg vi; do ln -s busybox "$root/usr/bin/$a"; done
install -m755 "$here/initrd/init" "$root/init"
ucode=$tmp/ucode/kernel/x86/microcode; mkdir -p "$ucode"
cat "$target"/usr/lib/firmware/amd-ucode/microcode_amd*.bin > "$ucode/AuthenticAMD.bin"
cat "$target"/usr/lib/firmware/intel-ucode/* > "$ucode/GenuineIntel.bin"
pack() { (cd "$1" && find . -mindepth 1 | sort | cpio -o -H newc -R 0:0 --quiet); }
{ pack "$tmp/ucode"; pack "$root" | zstd -19 -q; } > "$tmp/initrd"

# --- The four files of a version.
dir=$tmp/$v; mkdir "$dir"
cp "$images/bzImage" "$dir/linux"; cp "$tmp/initrd" "$dir/initrd"; cp "$images/rootfs.squashfs" "$dir/system.sqfs"
(cd "$dir" && sha256sum linux initrd system.sqfs > SHA256SUMS)
rm -f "$images"/macos-pc-mini-*
tar -C "$tmp" --owner 0 --group 0 -cf "$images/macos-pc-mini-$v.tar" "$v"
echo "$v $(sha256sum < "$images/macos-pc-mini-$v.tar" | cut -d' ' -f1)" > "$images/mini-latest.txt"
# What is new, for the Mac's PC Updates tab: "VERSION WHAT" for each commit.
TZ=UTC git -C "$here/.." log -n 100 --no-merges --date=format-local:%Y%m%d.%H%M --format='%cd %s' >> "$images/mini-latest.txt"

# --- The stick: one FAT partition.
esp=$tmp/esp; mkdir -p "$esp"/{EFI/BOOT,loader/entries,mini}
cp "$images/efi-part/EFI/BOOT/bootx64.efi" "$esp/EFI/BOOT/BOOTX64.EFI"
# What the menu starts other systems with; the installer copies it.
cc=("$host"/bin/*-linux-gnu-gcc) efi=$STAGING_DIR/usr
"${cc[0]}" -I"$efi/include/efi" -I"$efi/include/efi/x86_64" -DGNU_EFI_USE_MS_ABI -O2 -Wall -Werror -ffreestanding -fpic -fshort-wchar \
  -fno-stack-protector -fno-stack-check -fcf-protection=none -mno-red-zone -maccumulate-outgoing-args -c "$here/chain.c" -o "$tmp/chain.o"
"${cc[0]/%gcc/ld}" -nostdlib -znocombreloc -shared -Bsymbolic -T "$efi/lib/elf_x86_64_efi.lds" "$efi/lib/crt0-efi-x86_64.o" \
  "$tmp/chain.o" -L"$efi/lib" -lefi -lgnuefi -o "$tmp/chain.so"
"${cc[0]/%gcc/objcopy}" -j .text -j .sdata -j .data -j .rodata -j .dynamic -j .dynsym -j '.rel*' -j .reloc \
  -O efi-app-x86_64 --subsystem=10 "$tmp/chain.so" "$esp/mini/chain.efi"
mv "$dir" "$esp/mini/$v"; echo "$v" > "$esp/mini/installer"
echo 'timeout 3' > "$esp/loader/loader.conf"
cat > "$esp/loader/entries/install.conf" <<E
title Install macOS on this PC
linux /mini/$v/linux
initrd /mini/$v/initrd
options mini.version=$v mini.install $(cat "$target/usr/lib/mac-session/cmdline")
E
size=$(($(du -sm "$esp" | cut -f1) + 48))
truncate -s "${size}M" "$images/stick.vfat"
"$host/sbin/mkfs.fat" -F 32 -n MACSETUP "$images/stick.vfat" > /dev/null
MTOOLS_SKIP_CHECK=1 "$host/bin/mcopy" -i "$images/stick.vfat" -s "$esp"/* ::
printf 'image macos-pc-mini-%s.img {\n hdimage { partition-table-type = "gpt" }\n partition boot { image = "stick.vfat" partition-type-uuid = U offset = 1M bootable = true }\n}\n' "$v" > "$tmp/genimage.cfg"
"$host/bin/genimage" --rootpath "$tmp/root" --tmppath "$tmp/gen" --inputpath "$images" --outputpath "$images" --config "$tmp/genimage.cfg"
rm "$images/stick.vfat"
(cd "$images" && sha256sum macos-pc-mini-* mini-latest.txt | tee mini-SHA256SUMS; ls -l macos-pc-mini-* mini-latest.txt)
