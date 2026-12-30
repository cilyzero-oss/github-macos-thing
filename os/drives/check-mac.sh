#!/bin/bash
# The Mac's side of `mac drives`, on a real Mac: os/drives/check-mac.sh OUT, after OUT/tab.pkg is installed.
# os/drives/nfs.py runs on this Mac itself, at the PC's address, with stand-ins for what only Linux has. For
# GitHub's Macs: it changes the Mac it runs on.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); out=$(cd "$1" && pwd); d="/Library/Application Support/PC Updates/drives"
bad=0; ok() { local what=$1; shift; if perl -e 'alarm 120; exec @ARGV' "$@" >/tmp/said 2>&1; then echo "ok    $what"; else echo "FAIL  $what: $(tail -c 300 /tmp/said)"; bad=1; fi; }
ok "loaded, and quiet with no drives" sh -c 'sudo launchctl print system/local.macos-on-a-pc.drives | tee /dev/stderr | grep -q "last exit code = 0" && ! mount | grep nfs'
mkdir -p ~/pc/hdd/sources ~/pc/stick; echo 'int main(){}' > ~/pc/hdd/sources/main.c; echo szia > ~/pc/hdd/árvíztűrő.txt; ln -s sources/main.c ~/pc/hdd/link
mkdir -p ~/pc/odd ~/pc/bad; echo odd > ~/pc/odd/f; odd=('Képek' 'a & b $x (2)' 'c [1]' 'd|e.*' 'f \1' "g's")
{ printf 'w\text4\thdd\t%s\nr\texfat\tMy Stick\t%s\n' ~/pc/hdd ~/pc/stick; for o in "${odd[@]}"; do printf 'w\text4\t%s\t%s\n' "$o" ~/pc/odd; done; printf 'w\text4\t%s\t%s\n' .. ~/pc/bad .hid ~/pc/bad ../../tmp/up ~/pc/bad; } > /tmp/drives
cat > /tmp/serve.py <<S
import builtins, fcntl, io, os, re, runpy, sys
real, chmod, utime, access = builtins.open, os.chmod, os.utime, os.access
builtins.open = lambda f, *a, **k: io.BytesIO(b"01234567") if f == "/proc/sys/kernel/random/boot_id" else real(f, *a, **k)
os.O_PATH = 0
fd = lambda p: int(m[1]) if isinstance(p, str) and (m := re.match(r"/proc/self/fd/(\d+)", p)) else p
os.chmod = lambda p, m, **k: chmod(fd(p), m, **k)
os.utime = lambda p, *a, **k: utime(fd(p), *a, **k)
os.access = lambda p, m, **k: os.access2(p, m)
os.access2 = lambda p, m: access(fcntl.fcntl(fd(p), 50, bytes(1024)).rstrip(b"\\0"), m)  # F_GETPATH, as /dev/fd says how it was opened
g = runpy.run_path("$HERE/nfs.py", run_name="nfs")
def openat2(at, path, flags, mode=0):
    if flags & os.O_NOFOLLOW: flags = flags & ~os.O_NOFOLLOW | 0x200000  # O_SYMLINK
    return os.open(path, flags, mode, dir_fd=at)
g["Server"].fd.__globals__["openat2"] = openat2
os.environ["DRIVES"] = real("/tmp/drives").read(); sys.argv = ["nfs", "/tmp/names.db"]
g["main"]()
S
PY=$(python3 -c 'import sys; print(sys.executable)')
printf '#!/bin/sh\nexec "%s" /tmp/serve.py 2>>/tmp/serve.log\n' "$PY" > /tmp/serve; chmod +x /tmp/serve
sudo ifconfig lo0 alias 10.0.2.4
cat > /tmp/listen.py <<'S'
import os, signal, socket, sys
signal.signal(signal.SIGCHLD, signal.SIG_IGN)
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(("10.0.2.4", int(sys.argv[1]))); s.listen(64)
while True:
    c = s.accept()[0]
    if os.fork() == 0:
        signal.signal(signal.SIGCHLD, signal.SIG_DFL)
        os.dup2(c.fileno(), 0); os.dup2(c.fileno(), 1); os.setsid()
        os.initgroups(sys.argv[2], int(sys.argv[4])); os.setgid(int(sys.argv[4])); os.setuid(int(sys.argv[3]))
        os.execv("/tmp/serve", ["serve"])
    c.close()
S
sudo "$PY" /tmp/listen.py 2049 "$USER" "$(id -u)" "$(id -g)" & sleep 2
curl -s http://10.0.2.4:2049/drives
echo "== by itself"; sudo env PC_UPDATES_TEST=1 sh -x "$d" 2>/tmp/x || true; tail -5 /tmp/x; mount | grep nfs; ls /Volumes; M=/Volumes/hdd
ok "hdd is there" test -f $M/sources/main.c; ok "a name with a space" test -d "/Volumes/My Stick"
ok "accents" grep szia "$M/árvíztűrő.txt"; ok "a link" grep main $M/link
for o in "${odd[@]}"; do ok "a drive named $o" grep odd "/Volumes/$o/f"; done
 ok "names that are no folder's" sh -c '[ "$(ls /Volumes | grep -c up)" = 0 ] && [ ! -e /tmp/up ] && ! ls -A /Volumes | grep -x .hid'
ok "write, rename" sh -c "echo hi > $M/a.txt && mv $M/a.txt $M/b.txt && grep hi ~/pc/hdd/b.txt"
ok "a new accent as Linux has it" sh -c "echo x > $M/új.txt && ls ~/pc/hdd | python3 -c 'import sys; sys.exit(\"új.txt\" not in sys.stdin.read())'"
ok "extras of macOS's" sh -c "xattr -w user.test v $M/b.txt && xattr -p user.test $M/b.txt"
ok "a lock" python3 -c "import fcntl; f=open('$M/b.txt','a'); fcntl.flock(f, 6); fcntl.flock(f, 8); fcntl.lockf(f, 6)"
ok "sqlite" python3 -c "import sqlite3; c=sqlite3.connect('$M/t.db'); c.execute('create table t(a)'); c.executemany('insert into t values(?)', [(i,) for i in range(5000)]); c.commit(); assert c.execute('select sum(a) from t').fetchone()[0]==12497500"
ok "git" sh -c "cd $M && git init -q repo && cd repo && cp -R $HERE . && git add . && git -c user.name=a -c user.email=a@b commit -qm x && git fsck"
ok "read only" sh -c "! touch '/Volumes/My Stick/x'"
ok "a folder of 2000, deleted" sh -c "mkdir $M/many && cd $M/many && python3 -c 'for i in range(2000): open(f\"f{i}\",\"w\").close()' && [ \$(ls | wc -l) = 2000 ] && cd .. && rm -rf many && [ ! -e ~/pc/hdd/many ]"
head -c 1000000000 /dev/urandom > /tmp/big; echo "== 1 GB there"; time perl -e 'alarm 180; exec @ARGV' cp /tmp/big $M/big; ok "it arrived whole" cmp /tmp/big ~/pc/hdd/big
sudo purge; echo "== the first MB of it"; time head -c 1000000 $M/big >/dev/null; echo "== and back"; time cat $M/big >/dev/null; ok "it came back whole" cmp $M/big /tmp/big
f() { perl -e 'alarm 30; exec @ARGV' osascript -e "tell application \"Finder\" to $1"; }
killall 'System Settings' 2>/dev/null; sleep 3; f activate; f 'get name of every disk'; f "open (POSIX file \"$M\" as alias)"; sleep 5; screencapture -x "$out/6-drives.png"
said() { local what=$1; shift; if "$@" >/tmp/said 2>&1; then echo "ok    $what"; else echo "FAIL  $what: $(tail -c 300 /tmp/said)"; bad=1; fi; }
said "copy in Finder" f "duplicate (POSIX file \"$HERE/nfs.py\" as alias) to (POSIX file \"$M/sources\" as alias)"; ok "it is there" cmp "$HERE/nfs.py" ~/pc/hdd/sources/nfs.py
echo "== ejected"; f 'eject disk "hdd"'; sleep 2; ok "ejected" test ! -e $M/sources; sudo env PC_UPDATES_TEST=1 sh "$d"; ok "stays away" test ! -e $M/sources
echo "== pulled out"; ok "the others are still there" test -e "/Volumes/$odd/f"; ok "and the stick" sh -c 'mount | grep -q "My Stick"'; : > /tmp/drives; sudo env PC_UPDATES_TEST=1 sh "$d"; ok "gone with the PC's" sh -c '! mount | grep nfs'; ok "its folder too" test ! -e "/Volumes/$odd"; ls /Volumes
printf 'w\text4\thdd\t%s\n' ~/pc/hdd > /tmp/drives; sudo env PC_UPDATES_TEST=1 sh "$d"; ok "plugged in again" test -d $M/sources
sudo launchctl print system/local.macos-on-a-pc.drives | grep -E 'state|last exit|runs'
echo "== the server said"; tail -20 /tmp/serve.log; sudo pkill -f /tmp/listen.py; exit $bad
