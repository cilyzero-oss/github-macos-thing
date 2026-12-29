# macOS on a PC

Apple Silicon macOS 26 and 27 on an ordinary Linux PC: the whole system, installed from Apple's own
download, in a window on your desktop.

This is a fork of [reims-vgpu](https://github.com/steelbrain/reims-vgpu) by steelbrain (Anees
Iqbal) and contributors. Nearly all of the work here is theirs. This fork narrows it to one job and
puts one command in front of it.

## Use it

```sh
./mac check     # can this PC run it? changes nothing
./mac setup     # builds and installs everything
./mac new       # downloads the newest macOS from Apple and installs it
./mac start     # from then on
```

`./mac help` lists the rest. The app in your menu is called "macOS on a PC". Underneath, the
programs keep their upstream names (`reims-ctl`), so upstream's [documentation](../docs/using-reims-ctl.md)
applies and its fixes merge cleanly.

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
the `mac` command, the app's name and icon, how the mouse wheel reaches macOS, and this page. (`windfall` is the
command's old name, and still works.) Upstream's own page is
[README.md](../README.md). `./mac update`
merges upstream's newer work and rebuilds; use it instead of `reims-ctl update`.

## License

`GPL-2.0-or-later OR LGPL-3.0-or-later`, as upstream: see [LICENSE](../LICENSE). QEMU and other parts
keep their own licenses. This project is not connected with Apple or with steelbrain.
