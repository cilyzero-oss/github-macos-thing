# macOS on a PC

Apple Silicon macOS 26 and 27 on an ordinary Linux PC: the whole system, installed from Apple's own
download, in a window on your desktop.

This is a fork of [reims-vgpu](https://github.com/steelbrain/reims-vgpu) by steelbrain (Anees
Iqbal) and contributors. Nearly all of the work here is theirs. This fork narrows it to one job and
puts one command in front of it.

## Get it without compiling

```sh
curl -fsSL https://github.com/cilyzero-oss/github-macos-thing/releases/latest/download/get.sh | sh
cd ~/macos-on-pc
./mac new       # downloads the newest macOS from Apple and installs it
./mac start     # from then on
```

The [releases page](https://github.com/cilyzero-oss/github-macos-thing/releases) has the files, their
source and what your system needs. GitHub builds them from this repository:
[downloads.yml](workflows/downloads.yml), started by hand under Actions, "Ready-made downloads".

## Or compile it yourself

```sh
git clone --filter=blob:none https://github.com/cilyzero-oss/github-macos-thing ~/macos-on-pc
cd ~/macos-on-pc
./mac check     # can this PC run it? changes nothing
./mac setup     # builds and installs everything
./mac new       # downloads the newest macOS from Apple and installs it
./mac start     # from then on
```

`./mac help` lists the rest. The app in your menu is called "macOS on a PC". Underneath, the
programs keep their upstream names (`reims-ctl`), so upstream's [documentation](../docs/using-reims-ctl.md)
applies and its fixes merge cleanly.

## Or give it a whole PC

The [newest release](https://github.com/cilyzero-oss/github-macos-thing/releases/latest) has a USB installer,
`macos-pc-installer-….iso`, built from [os/](../os). It sets a PC up to start straight into macOS, with a small Linux
underneath: no desktop, and shutting macOS down turns the PC off. macOS fills each of the PC's screens, up
to four, and its Restart restarts the PC. The Mac gets the memory, CPU cores
and disk space that the PC can spare.

1. Write the image to a USB stick of 2 GB or more. **This erases the stick.** Use balenaEtcher, or
   `sudo dd if=macos-pc-installer-….iso of=/dev/disk/by-id/usb-… bs=4M conv=fsync status=progress`
2. Turn on virtualization (SVM or VT-x) and turn off Secure Boot in the PC's firmware settings, then
   start the PC from the stick.
3. The installer asks which disk to use and asks again before it writes. **"Erase disk" deletes everything
   on that disk.** Needs 100 GB and an internet connection.
4. After the restart, the PC downloads macOS from Apple and installs it.

To join a Wi-Fi network later, press Ctrl+Alt+Win to leave the Mac's keyboard, then Win+W.

To build the image yourself, as root on Arch Linux (or in its `base-devel` container, run with `--privileged`):

```sh
os/build-pkgs.sh --out /tmp/usb/repo
os/build-iso.sh --out /tmp/usb/iso --repo /tmp/usb/repo
```

The installer is upstream's Reims OS with this start-up in place of its desktop.

This is new. The installer has been tried in a virtual machine, not on a real PC, and macOS has not been
run from it yet.

## Or choose at start-up

On a PC that has the Mac in a window already, `./mac dualboot` adds "macOS" to its boot menu, beside your
Linux: that entry starts straight into the Mac, full screen, with no desktop. It uses the same Mac, needs
no partition, and `./mac dualboot --remove` takes it away. It is for systemd-boot and GRUB.

- **That entry asks for no Linux password.** Anyone who can start the PC can choose it, and can open a
  terminal with your files from there.
- macOS fills your main screen, and the others stay off. To try it on more of them, up to four, run
  `echo 2 > ~/.local/share/reims-ctl/screens`; `rm` that file to go back. Or press a key while the
  screen is black before macOS starts, then `s`. With two, the sign-in screen may show no password box,
  and the cursor may not go over to the other screen.
- With no desktop beside it, the Mac gets more memory there than in a window: all but 9 GB of the PC's, up
  to 64. `echo 16 > ~/.local/share/reims-ctl/memory` gives it 16 GB instead; `rm` that file to go back.
- macOS's Restart comes back to macOS (with GRUB, to the menu's default). The PC's power button shuts
  macOS down first.
- After an update of this repository by hand, run `./mac dualboot` again to update the entry.
- This is new. With systemd-boot it has started macOS on a real PC with two screens, and Shut Down turned
  the PC off. Restart and the power button have been tried only with a stand-in for macOS. With GRUB, only
  the menu it writes was checked.
- With several screens the Mac keeps its logs while it runs, so that those faults can be found: they stay
  on your PC, in `~/.local/share/reims-ctl/vms/mac/logs`.

## Let it update itself

```sh
./mac updates
```

From then on your PC looks for a new version of this repository every six hours and installs it by itself.
In a checkout that compiles it, on a third of the CPU's cores and only in their spare time while the Mac runs. The
Mac uses it from its next start.

It also hands the Mac an installer. Sign in to the Mac, and about three minutes after its start a disc called
Files shows up in its Finder. Open **Add PC Updates** on it and enter the Mac's password. That adds a **PC
Updates** tab at the end of the Mac's System Settings, with what's new, a button to update now, and the switch
that turns automatic updates off. The tab then keeps itself up to date. The same installer has the Mac show
[your PC's drives](#your-pcs-drives-in-finder), once you share them.

- The Mac takes newer versions of the tab from your PC, as root, over the virtual network between the two.
- It is about what runs macOS on your PC. macOS itself can't update inside a VM: shut the Mac down and run
  `reims-ctl upgrade` in Linux for that.
- An update that changes the macOS entry in the boot menu may need `./mac dualboot --yes` once in Linux. The
  tab says when.
- The PC answers the tab on port 8137, on the PC itself only. Any program on the PC or in the Mac can use it to
  look for updates, install the newest or turn the switch, and nothing else.
- `./mac updates --remove` turns it off again. It isn't on PCs set up with the USB installer yet.

## Your PC's drives in Finder

```sh
./mac drives on
./mac updates
```

From the Mac's next start your PC's other drives show up in its Finder by themselves, as a card or a stick
does: on the desktop, in the sidebar under **10.0.2.4**, and gone when you eject them. There is nothing to install in Linux.
The Mac needs the **Add PC Updates** installer from above once. A tab that is there already gets what it takes by itself.

- **macOS can change and delete files there**, as on any drive, and what Finder deletes there is gone at once,
  without the Trash. `./mac drives read-only` lets it only read, and `./mac drives off` ends it.
- `./mac drives` lists what is shared: every mounted drive but the one Linux itself is on. A drive that is
  mounted later shows up in the Mac within seconds. One that you ejected in the Mac comes back when you next sign in.
- Only the Mac can reach them. No port is open on your PC, and Linux keeps the disks: macOS gets the files.
  The Mac's own disk image is hidden, should it be on one of them.
- macOS keeps its extras for a file, such as Finder's tags, in a `._` file beside it, as on any card or stick.
- Where Samba is installed, the drives are at `smb://10.0.2.4` too, in Finder's Go > Connect to Server.
- From the boot menu, where no desktop mounts your drives, the "macOS" entry mounts them itself. Run
  `./mac dualboot` again once for that. It leaves encrypted drives alone, and Windows' drives can only be
  read there while Windows is hibernated or was shut down with its Fast Startup.
- It needs the Mac's network on its usual setting, not Bridge.

## What it needs

- Linux 7.2 or newer on an Intel Core (5th generation or later) or AMD Zen CPU, with `/dev/kvm`
- a graphics card with a Vulkan driver
- 16 GB of memory and about 120 GB of free disk (12 GB and 70 GB to try it)

## How it works

| Part | What it does |
|---|---|
| [Rootstock](https://github.com/steelbrain/rootstock) | translates Apple Silicon code to run on a PC's CPU |
| [Ambrosia](https://github.com/steelbrain/ambrosia) | the boot firmware, in place of Apple's |
| [QEMU](https://github.com/steelbrain/qemu-reims-vgpu) | provides the virtual Mac |
| reims-vgpu (this repository) | the virtual graphics card, drawn by your real one |

The first three are used unchanged, at the versions this repository pins.

## Limits

It is beta software. Apps made only for Intel Macs do not run. Apple's license allows macOS only on
Apple computers; no Apple software is included here, and what you install is your decision.
[Known issues](../docs/known-issues.md) lists the rest.

## What this fork changes

Every change is in this repository's git history, after upstream commit `316a703` (29 December 2026):
the `mac` command and what it adds, the app's name and icon, how games lock the mouse, and this page. (`windfall` is the
command's old name, and still works.) Upstream's own page is
[README.md](../README.md). In a checkout, `./mac update`
merges upstream's newer work and rebuilds; use it there instead of `reims-ctl update`. In a ready-made
download it gets this repository's newest release.

## License

`GPL-2.0-or-later OR LGPL-3.0-or-later`, as upstream: see [LICENSE](../LICENSE). QEMU and other parts
keep their own licenses. This project is not connected with Apple or with steelbrain.
