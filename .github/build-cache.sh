#!/usr/bin/env bash
#
# What lets a build of downloads.yml go on from the last one's, whose /build and Cargo downloads
# GitHub's cache holds:
#
#   .github/build-cache.sh packages
#       Installs the Debian packages scripts/install-ctl.sh builds with, before it asks for them, and
#       prints a hash of every installed package's version. The cache's name holds it: a compiled
#       file is kept only as long as the system's headers and libraries are the same ones.
#   .github/build-cache.sh restore
#       Gives each file of the checkout and of vendor/qemu the time it had in the build that the
#       cache is of, where git says its content is the same. Cargo and ninja compile again what is
#       newer than its output, and a new checkout has every file new. A file that changed keeps its
#       new time. Also puts back the sources QEMU's configure fetched into vendor/qemu.
#   .github/build-cache.sh save
#       Keeps those times and sources, in /build, for the next build.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIR=/build/checkout

packages() {
  local apt_pkgs=()
  eval "$(sed -n '/^apt_pkgs=(/,/)$/p' "$ROOT/scripts/install-ctl.sh")"
  ((${#apt_pkgs[@]} > 20)) || { echo "build-cache.sh: install-ctl.sh lists no packages" >&2; exit 1; }
  # zstd: with it GitHub packs the cache on all cores, and gzip on one.
  apt-get install -y "${apt_pkgs[@]}" libbz2-dev zstd >&2
  dpkg-query -W | sha256sum | cut -c1-16
}

# times restore|save: git's id of each file and folder as committed, with its time.
times() {
  python3 -I - "$1" "$DIR/times" "$ROOT" "$ROOT/vendor/qemu" <<'EOF'
import os, subprocess, sys
mode, record, *trees = sys.argv[1:]
now = {}
for tree in trees:
    out = subprocess.run(["git", "-C", tree, "ls-tree", "-r", "-t", "-z", "HEAD"], check=True, capture_output=True).stdout
    for line in out.decode().split("\0"):
        if line:
            meta, name = line.split("\t", 1)
            if meta.split()[1] != "commit":
                now[os.path.join(tree, name)] = meta.split()[0] + meta.split()[2]
if mode == "save":
    with open(record, "w") as f:
        for path, id in now.items():
            if os.path.lexists(path):
                f.write(f"{id} {os.lstat(path).st_mtime_ns} {path}\0")
elif os.path.exists(record):
    same = 0
    with open(record) as f:
        for line in f.read().split("\0"):
            if line:
                id, time, path = line.split(" ", 2)
                if now.get(path) == id and os.path.lexists(path):
                    os.utime(path, ns=(int(time), int(time)), follow_symlinks=False)
                    same += 1
    print(f"build-cache: {same} of {len(now)} files and folders are as in the last build")
EOF
}

restore() {
  local commit
  commit=$(git -C "$ROOT/vendor/qemu" rev-parse HEAD)
  # Before the times: unpacking changes the folder's.
  if [[ -f $DIR/qemu-$commit.tar ]]; then tar -C "$ROOT/vendor/qemu" -xpf "$DIR/qemu-$commit.tar"; fi
  times restore
}

save() {
  local commit
  commit=$(git -C "$ROOT/vendor/qemu" rev-parse HEAD)
  rm -rf "$DIR"
  mkdir -p "$DIR"
  times save
  git -C "$ROOT/vendor/qemu" ls-files -z --others --directory subprojects |
    tar -C "$ROOT/vendor/qemu" --null -T - -cf "$DIR/qemu-$commit.tar"
  du -sh /build/* /build/stage/* "$DIR"/*
}

case ${1:-} in
  packages | restore | save) "$1" ;;
  *) echo "build-cache.sh: packages, restore or save" >&2; exit 1 ;;
esac
