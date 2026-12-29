#!/usr/bin/env bash
#
# What this fork's downloads (.github/workflows/downloads.yml) have beyond upstream's release.sh:
#
#   .github/downloads.sh check ARCHIVE RELEASES
#       That the unpacked ARCHIVE's `mac` runs its own reims-ctl, which updates from RELEASES.
#   .github/downloads.sh files VERSION RELEASES DIR
#       Adds to DIR, which holds the archive: get.sh, upstream's installer made to download from
#       RELEASES; the source of this commit with vendor/qemu's; and SHA256SUMS over all of them.
#   .github/downloads.sh notes VERSION REPOSITORY [ISO]
#       The release's notes, with the USB installer's where the release has it, as the file ISO.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
die() { echo "downloads.sh: $*" >&2; exit 1; }

check() { # ARCHIVE RELEASES
  local dir root
  dir=$(mktemp -d); tar -C "$dir" -xzf "$1"
  root=$(echo "$dir"/*/)
  mkdir "$dir/home"
  [[ -x ${root}mac ]] || die "the archive has no mac"
  HOME=$dir/home "${root}mac" status >"$dir/said" 2>&1 || true
  cat "$dir/said"
  grep -q 'QEMU emulator version' "$dir/said" || die "mac status does not reach the archive's QEMU"
  # Read whole: with grep -q, strings could die of a closed pipe.
  [[ $(grep -cF "$2" "${root}bin/reims-ctl") -gt 0 ]] || die "reims-ctl does not update from $2"
}

files() { # VERSION RELEASES DIR
  local version=$1 releases=$2 dir=$3 name tmp
  sed -e "s|https://raw.githubusercontent.com/steelbrain/reims-vgpu/master/scripts/get.sh|$releases/latest/download/get.sh|" \
    -e "s|https://github.com/steelbrain/reims-vgpu|${releases%/releases}|g" \
    -e 's|~/reims-ctl|~/macos-on-pc|; s|^  dir=$HOME/reims-ctl$|  dir=$HOME/macos-on-pc|' \
    "$ROOT/scripts/get.sh" >"$dir/get.sh"
  ! grep -q steelbrain "$dir/get.sh" || die "get.sh still names upstream"
  grep -qF "REIMS_CTL_RELEASES:-$releases}" "$dir/get.sh" || die "get.sh does not download from $releases"
  grep -qx '  dir=$HOME/macos-on-pc' "$dir/get.sh" || die "get.sh does not install into macos-on-pc"
  sh -n "$dir/get.sh"

  # One archive with QEMU's source in it: GitHub's own source archives leave submodules out.
  name=macos-on-pc-$version-source tmp=$(mktemp -d)
  git -C "$ROOT" archive --prefix="$name/" HEAD | tar -x -C "$tmp"
  git -C "$ROOT/vendor/qemu" archive --prefix="$name/vendor/qemu/" HEAD | tar -x -C "$tmp"
  [[ -f $tmp/$name/vendor/qemu/COPYING && -f $tmp/$name/LICENSE ]] || die "the source archive is not whole"
  tar -C "$tmp" -czf "$dir/$name.tar.gz" "$name"

  (cd "$dir" && sha256sum -- * >/tmp/sums && mv /tmp/sums SHA256SUMS && cat SHA256SUMS && ls -l)
}

notes() { # VERSION REPOSITORY [ISO]
  local qemu iso=${3:-}
  qemu=$(git -C "$ROOT" rev-parse HEAD:vendor/qemu)
  cat <<EOF
Apple Silicon macOS on an ordinary Linux PC, already compiled.

## Install

\`\`\`sh
curl -fsSL $2/releases/latest/download/get.sh | sh
cd ~/macos-on-pc
./mac check     # can this PC run it?
./mac new       # downloads macOS from Apple and installs it
\`\`\`

It goes into \`~/macos-on-pc\`. Three libraries may be missing on your system:

- Arch Linux: \`sudo pacman -S --needed dtc libslirp spice\`
- Debian, Ubuntu: \`sudo apt install libfdt1 libslirp0 libspice-server1\`
- Fedora: \`sudo dnf install libfdt libslirp spice-server\`
- openSUSE: \`sudo zypper install libfdt1 libslirp0 libspice-server1\`

You need Linux 7.2 or newer, glibc 2.39 or newer (Ubuntu 24.04's), an Intel or AMD CPU with
virtualization turned on, a graphics card with a Vulkan driver, 16 GB of memory and about 120 GB of
free disk. Later, \`./mac update\` gets the newest release. These files were built on GitHub's
machines, which have no graphics card to start macOS on.

EOF
  [[ -z $iso ]] || cat <<EOF
## Or give macOS a whole PC

\`$iso\` starts a PC from a USB stick of 2 GB or more and sets it up to start
straight into macOS. Write it to the stick with balenaEtcher; that erases the stick.

- **The installer erases the disk you choose.** Pick the wrong one and its files are gone.
- Turn Secure Boot off and virtualization (SVM or VT-x) on in the PC's firmware settings first.
- It has been installed in a virtual machine, not on a real PC yet, and macOS has not been run from it.

The [README]($2#or-give-it-a-whole-pc) has the steps.

EOF
  cat <<EOF
No Apple software is in these files. Apple's license allows macOS only on Apple computers, and what
you install is your decision.

## Files

- \`reims-vgpu-$1-linux-x86_64.tar.gz\`: the programs. \`get.sh\` downloads it for you.
- \`macos-on-pc-$1-source.tar.gz\`: the source they were built from, QEMU's included.
- \`SHA256SUMS\`: the checksums.
EOF
  [[ -z $iso ]] || cat <<EOF
- \`$iso\`: the USB installer. The \`.pkg.tar.zst\` files, \`reimsos.db\` and
  \`reimsos.files\` are for PCs set up with it, which update from them by themselves.
- \`${iso%.iso}.pkgs.txt\`: every package in the USB installer. Those that aren't this
  repository's are Arch Linux's and CachyOS's, at the versions listed there, and the source of each is
  that distribution's source package of that version.
EOF
  cat <<EOF

## Credits and source

This is a fork of [reims-vgpu](https://github.com/steelbrain/reims-vgpu) by steelbrain (Anees Iqbal)
and contributors, who made nearly all of it, under \`GPL-2.0-or-later OR LGPL-3.0-or-later\`. The
source is this release's tag, with QEMU at [$qemu](https://github.com/steelbrain/qemu-reims-vgpu/tree/$qemu).
\`THIRD-PARTY.txt\` in the programs' archive lists everything else in it, with versions, sources and
licences.
EOF
}

case ${1:-} in
  check | files | notes) "$@" ;;
  *) die "check, files or notes" ;;
esac
