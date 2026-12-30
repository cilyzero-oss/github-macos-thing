#!/usr/bin/env python3
"""Tries the drives' server (nfs.py) on a drive of this PC: os/drives/check-pc.py /mnt/hdd

It makes a folder of its own on the drive and gives the server that folder alone, as if it were a whole
drive, by a mount that only this program sees. It then plays the Mac: it writes, reads, renames and deletes
there, and looks at the drive itself for what came of it. At the end it removes what it made. Needs no root.
"""
import hashlib
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time

if len(sys.argv) == 2:
    drive = os.path.realpath(sys.argv[1])
    before = sorted(os.listdir(drive))
    folder = tempfile.mkdtemp(prefix="mac-drives-test-", dir=drive)
    work = tempfile.mkdtemp()
    os.mkdir(work + "/m")
    kind = subprocess.run(["findmnt", "-nro", "FSTYPE", "-T", drive], capture_output=True, text=True).stdout.split()[0]
    try:
        bad = subprocess.run(["unshare", "-Urm", "sh", "-c", 'mount --bind "$1" "$2/m" && exec python3 "$0" "$1" "$2" "$3"',
                              os.path.abspath(__file__), folder, work, kind]).returncode
    finally:
        shutil.rmtree(folder)
        shutil.rmtree(work)
    same = sorted(os.listdir(drive)) == before
    print("ok   " if same else "FAIL ", "the drive's own files and folders are as they were")
    sys.exit(bad or not same)

folder, work, kind = sys.argv[1:]
print("on", kind)
ours, theirs = socket.socketpair()
subprocess.Popen(["python3", "-I", os.path.dirname(os.path.abspath(__file__)) + "/nfs.py", work + "/names.db"], stdin=theirs, stdout=theirs,
                 env=dict(os.environ, DRIVES=f"w\t{kind}\ttest\t{work}/m", HIDDEN=folder + "\n" + work + "/m/hidden"))
theirs.close()
ours.settimeout(60)
number, bad = 0, 0


def u32(*n):
    return struct.pack(">%dI" % len(n), *n)


def u64(n):
    return struct.pack(">Q", n)


def text(b):
    return u32(len(b)) + b + bytes(-len(b) % 4)


def take(n):
    out = b""
    while len(out) < n:
        got = ours.recv(n - len(out))
        if not got:
            sys.exit("FAIL  the server went away")
        out += got
    return out


def ask(call, body, program=100003):
    """The answer's code and the rest of it."""
    global number
    number += 1
    m = u32(number, 0, 2, program, 3, call, 0, 0, 0, 0) + body
    ours.sendall(u32(0x80000000 | len(m)) + m)
    a = take(struct.unpack(">I", take(4))[0] & 0x7FFFFFFF)[24:]
    return struct.unpack(">I", a[:4])[0], a[4:]


def handle(rest):  # of a new file or folder
    return rest[4:20]


def ok(what, good, more=""):
    global bad
    print("ok   " if good else "FAIL ", what, "" if good else more, flush=True)
    bad |= not good


NOTHING = u32(0, 0, 0, 0, 0, 0)
path = lambda *p: os.path.join(folder, *p)
code, rest = ask(1, text(b"/test"), 100005)
ok("mount", code == 0, code)
root = rest[:16]

code, rest = ask(9, root + text(b"sub") + NOTHING)
sub = handle(rest)
ok("a new folder", code == 0 and os.path.isdir(path("sub")), code)
code, rest = ask(8, sub + text("árvíztűrő 1.bin".encode()) + u32(0) + NOTHING)
big = handle(rest)
ok("a new file, with accents", code == 0 and os.path.isfile(path("sub", "árvíztűrő 1.bin")), code)

size, piece = 256 << 20, 512 << 10
data = os.urandom(piece)
sums, t, codes = hashlib.sha256(), time.time(), set()
for at in range(0, size, piece):
    part = u64(at) + data[8:]
    sums.update(part)
    codes.add(ask(7, big + u64(at) + u32(piece, 0) + text(part))[0])
codes.add(ask(21, big + u64(0) + u32(0))[0])
print(f"      256 MB written in {time.time() - t:.1f} s, until it was on the disk")
with open(path("sub", "árvíztűrő 1.bin"), "rb") as f:
    ok("256 MB arrived whole", codes == {0} and hashlib.sha256(f.read()).digest() == sums.digest(), codes)
back, t = hashlib.sha256(), time.time()
for at in range(0, size, piece):
    code, rest = ask(6, big + u64(at) + u32(piece))
    n = struct.unpack(">I", rest[-piece - 4:-piece])[0]
    back.update(rest[-piece:] if code == 0 and n == piece else b"?")
print(f"      and read in {time.time() - t:.1f} s")
ok("and came back whole", back.digest() == sums.digest())

code, _ = ask(14, sub + text("árvíztűrő 1.bin".encode()) + root + text(b"moved.bin"))
ok("moved to another folder", code == 0 and os.path.getsize(path("moved.bin")) == size and not os.listdir(path("sub")), code)
code, _ = ask(1, big)
ok("still the same file for who has it open", code in (0, 70), code)
code, rest = ask(3, root + text(b"moved.bin"))
moved = rest[:16]
code, _ = ask(2, moved + u32(0, 0, 0, 1) + u64(1000) + u32(0, 0, 0))
ok("cut to 1000 bytes", code == 0 and os.path.getsize(path("moved.bin")) == 1000, code)

codes = {ask(8, sub + text(b"f%d" % i) + u32(0) + NOTHING)[0] for i in range(500)}
ok("500 files", codes == {0} and len(os.listdir(path("sub"))) == 500, codes)
code, _ = ask(13, root + text(b"sub"))
ok("a full folder is not deleted", code != 0 and len(os.listdir(path("sub"))) == 500, code)
codes = {ask(12, sub + text(b"f%d" % i))[0] for i in range(500)}
ok("500 files deleted", codes == {0} and not os.listdir(path("sub")), codes)

# What is changed on the PC meanwhile
code, rest = ask(8, root + text(b"a") + u32(0) + NOTHING)
a = handle(rest)
time.sleep(3)
with open(path("new"), "w") as f:
    f.write("the PC's")
os.replace(path("new"), path("a"))
code, _ = ask(7, a + u64(0) + u32(3, 2) + text(b"MAC"))
with open(path("a")) as f:
    ok("a file that the PC replaced is not written over", code == 70 and f.read() == "the PC's", code)

with open(path("hidden"), "w") as f:
    f.write("own")
code, _ = ask(8, root + text(b"hidden") + u32(0) + NOTHING)
code2, _ = ask(12, root + text(b"hidden"))
with open(path("hidden")) as f:
    ok("the Mac's own disk can't be touched", code == code2 == 13 and f.read() == "own", (code, code2))
codes = [ask(3, root + text(n))[0] for n in (b"../x", b"a/b", b"\0")]
ok("no way out of the folder", 0 not in codes, codes)
try:
    os.symlink("/etc", path("out"))
    code, rest = ask(3, root + text(b"out"))
    code2, _ = ask(3, rest[:16] + text(b"passwd"))
    ok("nor through a link", code2 != 0, code2)
except OSError:
    print("      (this drive has no links)")
ours.close()
sys.exit(bad)
