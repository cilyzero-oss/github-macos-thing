# The mini Linux

A Linux of its own that does one thing: start a PC straight into macOS. It is no distribution's.
[Buildroot](https://buildroot.org) compiles it from source, from the C library up: Linux 7.3, Mesa's
AMD driver, a small screen manager, sound, network and Wi-Fi. The one part taken ready-made is this
repository's own release: `reims-ctl` and its QEMU.

The whole system is four files on the boot partition, and it can't wear out: the system's file is only
ever read, and what is written elsewhere is gone at the next start. The Mac, Wi-Fi passwords and logs
are on a second partition.

**State: new.** It is installed, started and updated in a virtual machine by [check.py](check.py) at
each build. It has not run on a real PC, and macOS has not run on it. AMD graphics cards only, so far.

## Build it

    mini/build.sh

It needs 25 GB of disk and two hours or more the first time, and can't run as root. The results are in
`../mini-build/output/images`: `macos-pc-mini-VERSION.img` for a USB stick, and `macos-pc-mini-VERSION.tar`,
the update. GitHub builds the same in the [Mini Linux](../.github/workflows/mini.yml) workflow.
A build of the branch `mini-linux` that passes its check goes on the release
[mini](https://github.com/cilyzero-oss/github-macos-thing/releases/tag/mini), with its sources.

    mini/check.py ../mini-build/output/images /tmp/check     # installs and starts it in QEMU

## Use it

Write the image to a stick, turn Secure Boot off and SVM on, and start the PC from the stick. It asks how:

1. **Next to the system that is there**, in one of these places:
   - **Unused space** on a disk, 100 GB at least.
   - **Space from a partition** (ext4, btrfs or Windows' NTFS), which is made smaller. It keeps its files,
     but what is in the space has to be moved: the installer shows how much that is for each size.
     Turning the PC off halfway can destroy files: have a copy of what you can't lose. It can't take from encrypted, LVM or RAID partitions, nor on a disk with the old MBR table.
   - **A folder on a Linux's ext4 partition**, `/macos-on-a-pc`, where that has 100 GB free. It takes about a
     minute, and no partition is moved or resized. That Linux's boot partition gets macOS's kernel and an
     entry in its systemd-boot menu, or a menu of its own beside GRUB.

   Each start then has a menu for 5 seconds, with macOS and the other systems. It refuses where the other
   system sleeps on the disk (hibernation, Windows' fast start).
2. **On a whole disk.** Everything on that disk is deleted.
3. **Again**, where macOS is already: only that macOS is deleted.
4. **Update**, where macOS is already: only the Linux under it is replaced. macOS, all files and the
   partitions stay as they are.

It writes nothing before you have seen what will change and typed a confirmation. To remove macOS later,
delete the partitions `macos-boot` and `macos-data`; the partition table as it was is in
`/data/state/partitions-before.txt`. Where it is in a folder, run this on that Linux, with its boot partition
at `/boot`:

    sudo rm -rf /macos-on-a-pc /boot/mini /boot/loader/entries/macos-[0-9]*.conf /boot/loader/entries/mac-other-*.conf
    sudo mv /boot/loader/loader.conf.before-macos /boot/loader/loader.conf

- **PC Updates**, a tab in the Mac's System Settings, installs newer versions by itself, or when you say
  so; the Mac uses one from its next restart. Its installer shows up in the Mac's Finder about three
  minutes after a start, on a disc called Files.
- **The PC's other drives** show up in the Mac's Finder once `mac drives on` was run in the terminal (below)
  and **Add PC Updates**, the installer from above, was opened in the Mac. The Mac can then change and
  delete files there; `mac drives read-only` lets it only read, and `mac drives off` ends it. Windows'
  drives can only be read until Windows was shut down fully. Encrypted drives, and partitions with a
  Linux on them, are left out.
- `sudo mac-update` in its terminal gets a newer version (`mac-update FILE` takes one from a file). The
  old one stays; if the new one fails to start three times, the PC goes back to it.
- While macOS runs: Ctrl+Alt+Win, then Win+W for Wi-Fi or Win+Enter for a terminal.
- `~/.config/mac/screens.conf` holds [sway](https://swaywm.org)'s `output` settings, for more than one screen.

## What is where

| File | What it is |
|---|---|
| `configs/macos_pc_defconfig` | the list of what is compiled |
| `linux.config` | the kernel's options, on top of its defaults |
| `initrd/init` | the first stage: finds the partitions and puts the system together |
| `chain.c` | starts another system from the menu |
| `overlay/` | the files added as they are: the session, the installer, the updater, Wi-Fi |
| `post-build.sh`, `post-image.sh` | add this repository's programs, and pack the files |
