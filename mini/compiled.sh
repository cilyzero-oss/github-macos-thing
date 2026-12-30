#!/bin/bash
# What Buildroot compiled, to build on elsewhere: a change of scripts alone then takes minutes, not an
# hour. The Mini Linux workflow keeps it, by the key of the files that decide what is compiled.
#
#   mini/compiled.sh key           the key
#   mini/compiled.sh pack FILE     after `build.sh all legal-info`
#   mini/compiled.sh unpack FILE   before `build.sh all`, at the same MINI_BUILD, as the tools name it
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); out=${MINI_BUILD:-$(dirname "$(dirname "$here")")/mini-build}
# The key's 1 goes up where what is packed here changes.
inputs=("$here"/{build.sh,external.mk,external.desc,Config.in,linux.config,busybox.config,configs/macos_pc_defconfig})
case ${1:-} in
key) echo "1-$(cat "${inputs[@]}" | sha256sum | cut -c1-20)" ;;
pack)
  cd "$out"; list=$(mktemp); trap 'rm -f "$list"' EXIT
  # Of each package its marks alone, without the source and the objects; of the kernel also the font.
  { find output/build -maxdepth 1 -type f; find output/build -mindepth 2 -maxdepth 2 -name '.stamp_*'
    find output/build -maxdepth 4 -path '*/linux-[0-9]*/lib/fonts/font_8x16.c'
    find output/build/buildroot-config
    find output/images -mindepth 1 -maxdepth 1 ! -name 'macos-pc-mini-*' ! -name 'mini-*' ! -name 'rootfs.*'
    find output -maxdepth 1 \( -name .config -o -name Makefile -o -name staging -o -name '.br*' \)
    find output/legal-info -mindepth 1 -maxdepth 1 ! -name 'host-*'
    echo output/host; echo output/target; echo buildroot; } | sort -u >"$list"
  # What this repository adds to the system is added anew by each build, and must not stay once it is gone.
  not=(--exclude=output/target/opt/reims-vgpu --exclude=output/target/usr/lib/mac-session --exclude=output/target/usr/lib/mac-updates)
  while read -r f; do not+=("--exclude=output/target/$f"); done < <(cd "$here/overlay" && find . ! -type d -printf '%P\n')
  tar -cf - "${not[@]}" -T "$list" | zstd -q -T0 -3 -f -o "$2"; ls -l "$2" ;;
unpack)
  mkdir -p "$out/dl"; tar -xf "$2" -C "$out" --use-compress-program 'zstd -T0'
  # The build's end compiles Python's files with this one of its source, which is among the sources.
  for tar in "$out"/output/legal-info/sources/python3-[0-9]*/Python-*.tar.xz; do
    p=${tar%/*}; p=$out/output/build/${p##*/}; mkdir -p "$p"
    tar -xf "$tar" -C "$p" --strip-components 1 --wildcards '*/Lib/compileall.py'; ls -l "$p/Lib/compileall.py"
  done
  # make goes by their time, which a checkout sets to now.
  touch -d 2020-01-01 "${inputs[@]}" ;;
*) echo "compiled.sh: key, pack FILE or unpack FILE" >&2; exit 1 ;;
esac
