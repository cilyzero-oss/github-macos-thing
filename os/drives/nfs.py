#!/usr/bin/env python3
"""The PC's drives for the Mac's Finder: an NFS 3 server for one connection, which is its input.

`mac drives serve` runs it, with a line for each drive in DRIVES: r or w, the filesystem, the name, the
folder, with tabs between; and in HIDDEN the Mac's own files, a line each.
QEMU starts it for each connection of the Mac's to 10.0.2.4, so no port is open on the PC. It runs as the
PC's user, and the Mac's files there are that user's.

What keeps the drives safe:
- each request opens its file anew from the drive's folder, by openat2, which follows no link and goes to
  no other mount, and only while the drive is still mounted there;
- a handle is a number for a path. Where the file at the path is another one by now, it is stale;
- it does what it is asked and no more: it empties no folder, and it changes no owner and no device;
- the Mac's own disk can't be seen, and no folder it is in can be moved.

A connection that begins with GET gets the drives' names, a line each, for the Mac's part that mounts
them (os/updates/pane/drives). Part of macOS on a PC, GPL-2.0-or-later OR LGPL-3.0-or-later.
"""
import collections
import ctypes
import errno
import os
import select
import socket
import sqlite3
import stat
import struct
import sys
import time
import unicodedata

NFS, MOUNT, PORTMAP, PORT = 100003, 100005, 100000, 2049
MOST = 512 * 1024  # bytes in one read or write
OWNER, GROUP = 501, 20  # a Mac's first user, and "staff"
OK, IO, STALE, BAD_HANDLE, NOT_SUPPORTED, SERVER_FAULT = 0, 5, 70, 10001, 10004, 10006
CODES = {errno.EPERM: 1, errno.ENOENT: 2, errno.EIO: 5, errno.ENXIO: 6, errno.EACCES: 13, errno.EEXIST: 17,
         errno.EXDEV: 18, errno.ENODEV: 19, errno.ENOTDIR: 20, errno.EISDIR: 21, errno.EINVAL: 22,
         errno.EFBIG: 27, errno.ENOSPC: 28, errno.EROFS: 30, errno.EMLINK: 31, errno.ENAMETOOLONG: 63,
         errno.ENOTEMPTY: 66, errno.EDQUOT: 69, errno.ESTALE: 70, errno.ELOOP: 13, errno.EOPNOTSUPP: 10004}
# Filesystems that name a file by a number that is its own for good.
NUMBERED = {"ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "bcachefs", "ntfs", "ntfs3", "fuseblk"}
VERIFIER = open("/proc/sys/kernel/random/boot_id", "rb").read(8)  # what is written is lost only with the PC
libc = ctypes.CDLL(None, use_errno=True)


def openat2(at, path, flags, mode=0):
    """Opens below the folder `at` alone: RESOLVE_NO_XDEV, NO_MAGICLINKS, NO_SYMLINKS and BENEATH."""
    how = struct.pack("=QQQ", flags | os.O_CLOEXEC, mode, 0x01 | 0x02 | 0x04 | 0x08)
    fd = libc.syscall(437, at, path, how, len(how))
    if fd < 0:
        e = ctypes.get_errno()
        raise OSError(e, os.strerror(e))
    return fd


class Fault(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


class In:
    """What a request holds, in XDR."""
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, n):
        if n < 0 or self.at + n > len(self.data):
            raise ValueError("cut short")
        self.at += n
        return self.data[self.at - n:self.at]

    def u32(self):
        return struct.unpack(">I", self.take(4))[0]

    def u64(self):
        return struct.unpack(">Q", self.take(8))[0]

    def opaque(self, most=MOST):
        n = self.u32()
        if n > most:
            raise ValueError("too long")
        b = self.take(n)
        self.take(-n % 4)
        return bytes(b)


def u32(*v):
    return struct.pack(f">{len(v)}I", *v)


def u64(v):
    return struct.pack(">Q", v & 0xFFFFFFFFFFFFFFFF)


def opaque(b):
    return u32(len(b)) + b + bytes(-len(b) % 4)


class Drive:
    def __init__(self, number, line, hidden):
        rw, self.kind, name, folder = line.split("\t")
        self.number, self.name, self.folder, self.writable = number, name, os.fsencode(folder), rw == "w"
        self.dev = os.stat(self.folder).st_dev
        base = os.path.realpath(self.folder) + b"/"
        self.hidden = {h[len(base):] for h in map(os.fsencode, hidden) if h.startswith(base)}

    def root(self):
        fd = os.open(self.folder, os.O_PATH | os.O_DIRECTORY | os.O_CLOEXEC)
        dev = os.fstat(fd).st_dev
        if dev != self.dev:
            if dev == os.stat(os.path.dirname(self.folder)).st_dev:  # unmounted: the empty folder under it
                os.close(fd)
                raise Fault(STALE)
            self.dev = dev  # and mounted again
        return fd


class Names:
    """The handles' numbers and paths. On disk for as long as the PC runs, for the Mac's next connection."""
    def __init__(self, file):
        self.db = sqlite3.connect(file, timeout=10, isolation_level=None)
        self.db.executescript("pragma journal_mode=wal; pragma synchronous=off;"
                              "create table if not exists f(id integer primary key autoincrement, drive text, path blob,"
                              " ino integer, made blob, unique(drive, path));")

    def of(self, number):
        return self.db.execute("select drive, path, ino, made from f where id=?", (number,)).fetchone()

    def put(self, drive, found):
        """The numbers of (path, inode) pairs. A path whose file is another one now gets a new number."""
        out = []
        if len(found) == 1:
            row = self.db.execute("select id, ino from f where drive=? and path=?", (drive, found[0][0])).fetchone()
            if row and row[1] == found[0][1]:
                return [row[0]]
        self.db.execute("begin immediate")
        try:
            for path, ino in found:
                row = self.db.execute("select id, ino from f where drive=? and path=?", (drive, path)).fetchone()
                if row and row[1] != ino:
                    self.gone(drive, path)
                    row = None
                out.append(row[0] if row else self.db.execute(
                    "insert into f(drive, path, ino) values(?,?,?)", (drive, path, ino)).lastrowid)
        finally:
            self.db.execute("commit")
        return out

    def gone(self, drive, path):
        self.db.execute("delete from f where drive=? and (path=? or (path>? and path<?))",
                        (drive, path, path + b"/", path + b"0"))

    def moved(self, drive, a, b):
        self.db.execute("begin immediate")
        try:
            self.gone(drive, b)
            self.db.execute("update f set path=cast(?||substr(path,?) as blob) where drive=? and (path=? or (path>? and path<?))",
                            (b, len(a) + 1, drive, a, a + b"/", a + b"0"))
        finally:
            self.db.execute("commit")

    def made(self, number, verifier):
        self.db.execute("update f set made=? where id=?", (verifier, number))


class Node:
    """A file or folder that a request names."""
    def __init__(self, drive, path, number):
        self.drive, self.path, self.number = drive, path, number


class Server:
    def __init__(self, drives, names):
        self.drives, self.names = drives, names
        self.open = collections.OrderedDict()  # handle and way: file, kept open between a few requests
        self.calls = [getattr(self, n) for n in (
            "null", "getattr", "setattr", "lookup", "access", "readlink", "read", "write", "create", "mkdir",
            "symlink", "mknod", "remove", "rmdir", "rename", "link", "readdir", "readdirplus", "fsstat",
            "fsinfo", "pathconf", "commit")]

    # --- files ---

    def node(self, i):
        h = i.opaque(64)
        if len(h) != 12 or h[:4] != b"MacD":
            raise Fault(BAD_HANDLE)
        number = struct.unpack(">Q", h[4:])[0]
        row = self.names.of(number)
        drive = row and next((d for d in self.drives if d.name == row[0]), None)
        if not drive:
            raise Fault(STALE)
        node = Node(drive, row[1], number)
        node.ino, node.made = row[2], row[3]
        return node

    def fd(self, node, flags, mode=0):
        root = node.drive.root()
        try:
            fd = openat2(root, node.path or b".", flags, mode)
        except OSError as e:
            if e.errno in (errno.ENOENT, errno.ENOTDIR, errno.EXDEV):
                raise Fault(STALE) from e
            raise
        finally:
            os.close(root)
        if node.drive.kind in NUMBERED and os.fstat(fd).st_ino != node.ino:
            os.close(fd)
            raise Fault(STALE)
        return fd

    def stat(self, node):
        fd = self.fd(node, os.O_PATH | os.O_NOFOLLOW)  # a link is opened as itself by these two
        try:
            return os.fstat(fd)
        finally:
            os.close(fd)

    def kept(self, node, write):
        """The file, open, for the reads or writes that follow on this one."""
        key = node.number, write
        fd = self.open.pop(key, None)
        if fd is None:
            how = (os.O_RDWR if write else os.O_RDONLY) | os.O_NONBLOCK
            try:
                fd = self.fd(node, how)
            except PermissionError:
                # Its owner may go on writing a file that was made read-only as it was opened, as git's are.
                s = self.stat(node)
                if not write or not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid():
                    raise
                self.fulfil(node, {"mode": s.st_mode | 0o200}, s)
                try:
                    fd = self.fd(node, how)
                finally:
                    self.fulfil(node, {"mode": s.st_mode}, s)
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                os.close(fd)
                raise Fault(22)
            while len(self.open) >= 16:
                os.close(self.open.popitem(last=False)[1])
        self.open[key] = fd
        return fd

    def let_go(self):
        while self.open:
            os.close(self.open.popitem()[1])

    def child(self, folder, name):
        """The path of `name` in a folder, as the drive has it: macOS can spell an accent as two characters."""
        if not name or name in (b".", b"..") or b"/" in name or b"\0" in name:
            raise Fault(22)
        if len(name) > 255:
            raise Fault(63)
        path = os.path.join(folder.path, name)
        with Folder(self, folder.drive, folder.path, folder) as at:
            try:
                os.stat(name, dir_fd=at, follow_symlinks=False)
            except FileNotFoundError:
                try:
                    whole = unicodedata.normalize("NFC", name.decode()).encode()
                except UnicodeDecodeError:
                    whole = name
                path = os.path.join(folder.path, whole)
        if path in folder.drive.hidden:
            raise Fault(13)
        return path

    def holds_hidden(self, drive, path):
        return any(h == path or h.startswith(path + b"/") for h in drive.hidden)

    def writable(self, node):
        if not node.drive.writable:
            raise Fault(30)

    def handle(self, drive, path, s):
        number = self.names.put(drive.name, [(path, s.st_ino)])[0]
        node = Node(drive, path, number)
        node.ino, node.made = s.st_ino, None
        return node

    # --- answers ---

    @staticmethod
    def fh(number):
        return opaque(b"MacD" + struct.pack(">Q", number))

    def attributes(self, node, s=None):
        s = s or self.stat(node)
        kind = {stat.S_IFREG: 1, stat.S_IFDIR: 2, stat.S_IFBLK: 3, stat.S_IFCHR: 4, stat.S_IFLNK: 5,
                stat.S_IFSOCK: 6, stat.S_IFIFO: 7}[stat.S_IFMT(s.st_mode)]
        mode = stat.S_IMODE(s.st_mode) & 0o777
        out = u32(kind, mode, s.st_nlink, OWNER, GROUP) + u64(s.st_size) + u64(s.st_blocks * 512) + u32(0, 0)
        out += u64(node.drive.number) + u64(node.number)
        for t in (s.st_atime_ns, s.st_mtime_ns, s.st_ctime_ns):
            t = min(max(t, 0), 0xFFFFFFFF * 10**9)
            out += u32(t // 10**9, t % 10**9)
        return out

    def after(self, node):
        """Optional attributes, as they are after a request."""
        try:
            return u32(1) + self.attributes(node)
        except (OSError, Fault):
            return u32(0)

    def wcc(self, node):
        return u32(0) + self.after(node)

    def new(self, folder, node):
        return u32(OK, 1) + self.fh(node.number) + self.after(node) + self.wcc(folder)

    # --- what macOS wants a file to be ---

    @staticmethod
    def wishes(i):
        w = {}
        for key in ("mode", "uid", "gid"):
            if i.u32():
                w[key] = i.u32()
        if i.u32():
            w["size"] = i.u64()
        for key in ("atime", "mtime"):
            how = i.u32()
            if how == 1:
                w[key] = time.time_ns()
            elif how == 2:
                w[key] = i.u32() * 10**9
                w[key] += i.u32()
        return w

    def fulfil(self, node, w, s=None):
        """Sets them. Owners stay as they are, and a drive that has no modes or times is no error."""
        s = s or self.stat(node)
        if stat.S_ISLNK(s.st_mode):
            return
        if "size" in w:
            os.ftruncate(self.kept(node, True), w["size"])
        if not {"mode", "atime", "mtime"} & set(w):
            return
        fd = self.fd(node, os.O_PATH)
        try:
            path = f"/proc/self/fd/{fd}"
            for wish in ("mode", "times"):
                try:
                    if wish == "mode" and "mode" in w:
                        os.chmod(path, w["mode"] & 0o777)
                    elif wish == "times" and ("atime" in w or "mtime" in w):
                        os.utime(path, ns=(w.get("atime", s.st_atime_ns), w.get("mtime", s.st_mtime_ns)))
                except OSError as e:
                    if e.errno not in (errno.EPERM, errno.EOPNOTSUPP, errno.EACCES):
                        raise
        finally:
            os.close(fd)

    # --- NFS 3 (RFC 1813), in its order. Each gives the whole answer; a fault's is made by `answer` ---

    def null(self, i):
        return b""

    def getattr(self, i):
        return u32(OK) + self.attributes(self.node(i))

    def setattr(self, i):
        node = self.node(i)
        w = self.wishes(i)
        self.writable(node)
        if i.u32():  # only if nothing changed it since
            seconds, nanos = i.u32(), i.u32()
            if self.stat(node).st_ctime_ns != seconds * 10**9 + nanos:
                raise Fault(10002)
        self.fulfil(node, w)
        return u32(OK) + self.wcc(node)

    def lookup(self, i):
        folder, name = self.node(i), i.opaque(4096)
        if name in (b".", b".."):
            path = folder.path if name == b"." else os.path.dirname(folder.path)
        else:
            path = self.child(folder, name)
        if not path:
            node = self.root(folder.drive)
        else:
            with Folder(self, folder.drive, os.path.dirname(path)) as at:
                s = os.stat(os.path.basename(path), dir_fd=at, follow_symlinks=False)
            if s.st_dev != folder.drive.dev:
                raise Fault(2)  # another drive, mounted in this one: it is shared by itself
            node = self.handle(folder.drive, path, s)
        return u32(OK) + self.fh(node.number) + self.after(node) + self.after(folder)

    def access(self, i):
        node, asked = self.node(i), i.u32()
        s = self.stat(node)
        read = write = run = True
        if not stat.S_ISLNK(s.st_mode):
            fd = self.fd(node, os.O_PATH)
            try:
                read, write, run = (os.access(f"/proc/self/fd/{fd}", m) for m in (os.R_OK, os.W_OK, os.X_OK))
            finally:
                os.close(fd)
        given = (0x01 if read else 0) | (0x22 if run else 0)
        if write and node.drive.writable:
            given |= 0x04 | 0x08 | 0x10
        return u32(OK) + self.after(node) + u32(asked & given)

    def readlink(self, i):
        node = self.node(i)
        if not stat.S_ISLNK(self.stat(node).st_mode):
            raise Fault(22)
        with Folder(self, node.drive, os.path.dirname(node.path)) as at:
            to = os.readlink(os.path.basename(node.path), dir_fd=at)
        return u32(OK) + self.after(node) + opaque(to)

    def read(self, i):
        node, at, n = self.node(i), i.u64(), min(i.u32(), MOST)
        fd = self.kept(node, False)
        data = os.pread(fd, n, at) if at < 1 << 63 else b""
        s = os.fstat(fd)
        return u32(OK, 1) + self.attributes(node, s) + u32(len(data), at + len(data) >= s.st_size) + opaque(data)

    def write(self, i):
        node, at, _, how = self.node(i), i.u64(), i.u32(), i.u32()
        data = i.opaque()
        self.writable(node)
        fd, done = self.kept(node, True), 0
        while done < len(data):
            done += os.pwrite(fd, data[done:], at + done)
        if how:
            os.fsync(fd)
        return u32(OK, 0, 1) + self.attributes(node, os.fstat(fd)) + u32(len(data), 2 if how else 0) + VERIFIER

    def create(self, i):
        folder, name, how = self.node(i), i.opaque(4096), i.u32()
        self.writable(folder)
        w = self.wishes(i) if how < 2 else {}
        verifier = i.take(8) if how == 2 else None
        path = self.child(folder, name)
        with Folder(self, folder.drive, folder.path, folder) as at:
            base = os.path.basename(path)
            flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW | os.O_CLOEXEC
            try:
                fd = os.open(base, flags, (w.get("mode", 0o644) & 0o777) | 0o200, dir_fd=at)
                s, fresh = os.fstat(fd), True
                os.close(fd)
            except FileExistsError:
                s, fresh = os.stat(base, dir_fd=at, follow_symlinks=False), False
                if how == 1 or (how == 0 and not stat.S_ISREG(s.st_mode)) or s.st_dev != folder.drive.dev:
                    raise
        node = self.handle(folder.drive, path, s)
        if how == 2:
            row = self.names.of(node.number)
            if not fresh and row[3] != verifier:  # not this same request, sent again
                raise Fault(17)
            self.names.made(node.number, verifier)
        else:
            self.fulfil(node, w if fresh else {k: v for k, v in w.items() if k == "size"}, s)
        return self.new(folder, node)

    def mkdir(self, i):
        folder, name, w = self.node(i), i.opaque(4096), self.wishes(i)
        self.writable(folder)
        path = self.child(folder, name)
        with Folder(self, folder.drive, folder.path, folder) as at:
            os.mkdir(os.path.basename(path), (w.get("mode", 0o755) & 0o777) | 0o700, dir_fd=at)
            s = os.stat(os.path.basename(path), dir_fd=at, follow_symlinks=False)
        return self.new(folder, self.handle(folder.drive, path, s))

    def symlink(self, i):
        folder, name, _, to = self.node(i), i.opaque(4096), self.wishes(i), i.opaque(4096)
        self.writable(folder)
        path = self.child(folder, name)
        with Folder(self, folder.drive, folder.path, folder) as at:
            os.symlink(to, os.path.basename(path), dir_fd=at)
            s = os.stat(os.path.basename(path), dir_fd=at, follow_symlinks=False)
        return self.new(folder, self.handle(folder.drive, path, s))

    def mknod(self, i):
        raise Fault(NOT_SUPPORTED)

    def remove(self, i, folder_too=False):
        folder, name = self.node(i), i.opaque(4096)
        self.writable(folder)
        path = self.child(folder, name)
        if self.holds_hidden(folder.drive, path):
            raise Fault(66 if folder_too else 13)
        with Folder(self, folder.drive, folder.path, folder) as at:
            (os.rmdir if folder_too else os.unlink)(os.path.basename(path), dir_fd=at)
        self.names.gone(folder.drive.name, path)
        self.let_go()
        return u32(OK) + self.wcc(folder)

    def rmdir(self, i):
        return self.remove(i, True)

    def rename(self, i):
        a, a_name, b, b_name = self.node(i), i.opaque(4096), self.node(i), i.opaque(4096)
        self.writable(a)
        if a.drive is not b.drive:
            raise Fault(18)
        old = self.child(a, a_name)
        new = self.child(b, b_name)
        if self.holds_hidden(a.drive, old) or self.holds_hidden(a.drive, new):
            raise Fault(13)
        with Folder(self, a.drive, a.path, a) as at, Folder(self, b.drive, b.path, b) as to:
            s = os.stat(os.path.basename(old), dir_fd=at, follow_symlinks=False)
            if s.st_dev != a.drive.dev:
                raise Fault(18)
            os.rename(os.path.basename(old), os.path.basename(new), src_dir_fd=at, dst_dir_fd=to)
        if old != new:
            self.names.moved(a.drive.name, old, new)
        self.let_go()
        return u32(OK) + self.wcc(a) + self.wcc(b)

    def link(self, i):
        node, folder, name = self.node(i), self.node(i), i.opaque(4096)
        self.writable(node)
        if node.drive is not folder.drive:
            raise Fault(18)
        path = self.child(folder, name)
        with Folder(self, node.drive, os.path.dirname(node.path)) as at, Folder(self, folder.drive, folder.path, folder) as to:
            self.stat(node)
            os.link(os.path.basename(node.path), os.path.basename(path), src_dir_fd=at, dst_dir_fd=to, follow_symlinks=False)
        return u32(OK) + self.after(node) + self.wcc(folder)

    def listing(self, folder):
        """(number, name, stat) of what a folder holds, by number: the place to go on from is then the
        same after others are deleted."""
        found = []
        fd = self.fd(folder, os.O_RDONLY | os.O_DIRECTORY)
        try:
            for name in map(os.fsencode, os.listdir(fd)):
                path = os.path.join(folder.path, name)
                if path in folder.drive.hidden:
                    continue
                try:
                    s = os.stat(name, dir_fd=fd, follow_symlinks=False)
                except OSError:
                    continue
                if s.st_dev == folder.drive.dev:
                    found.append((path, name, s))
        finally:
            os.close(fd)
        numbers = self.names.put(folder.drive.name, [(p, s.st_ino) for p, _, s in found])
        return sorted(((n, name, s) for n, (_, name, s) in zip(numbers, found)), key=lambda e: e[0])

    def readdir(self, i, plus=False):
        folder, cookie = self.node(i), i.u64()
        i.take(8)
        most = i.u32()
        if plus:
            most = i.u32()
        most = min(max(most, 1024), MOST) - 256
        if cookie == 0 or getattr(self, "last", (None,))[0] != folder.number:
            self.last = folder.number, self.listing(folder)
        up = self.root(folder.drive).number
        if os.path.dirname(folder.path):
            row = self.names.db.execute("select id from f where drive=? and path=?",
                                        (folder.drive.name, os.path.dirname(folder.path))).fetchone()
            up = row[0] if row else up
        # The two that lead have the places 1 and 2; the others' numbers go on from there.
        entries = [(1, folder.number, b".", None), (2, up, b"..", None)]
        entries += [(n + 2, n, name, s) for n, name, s in self.last[1]]
        out, size, end = [], 0, 1
        for place, number, name, s in entries:
            if place <= cookie:
                continue
            e = u32(1) + u64(number) + opaque(name) + u64(place)
            if plus:
                if s:
                    node = Node(folder.drive, None, number)
                    e += u32(1) + self.attributes(node, s) + u32(1) + self.fh(number)
                else:
                    e += u32(0, 0)
            if size + len(e) > most:
                end = 0
                break
            out.append(e)
            size += len(e)
        return u32(OK) + self.after(folder) + bytes(8) + b"".join(out) + u32(0, end)

    def readdirplus(self, i):
        return self.readdir(i, True)

    def fsstat(self, i):
        node = self.node(i)
        fd = node.drive.root()
        try:
            v = os.fstatvfs(fd)
        finally:
            os.close(fd)
        sizes = v.f_blocks * v.f_frsize, v.f_bfree * v.f_frsize, v.f_bavail * v.f_frsize, v.f_files, v.f_ffree, v.f_favail
        return u32(OK) + self.after(node) + b"".join(map(u64, sizes)) + u32(0)

    def fsinfo(self, i):
        node = self.node(i)
        return (u32(OK) + self.after(node) + u32(MOST, MOST, 4096, MOST, MOST, 4096, 65536)
                + u64((1 << 63) - 1) + u32(0, 1, 0x1B))

    def pathconf(self, i):
        node = self.node(i)
        return u32(OK) + self.after(node) + u32(32000, 255, 1, 1, 0, 1)

    def commit(self, i):
        node = self.node(i)
        if node.drive.writable:
            os.fsync(self.kept(node, True))
        return u32(OK) + self.wcc(node) + VERIFIER

    # What follows a fault's code: so many optional attributes, or "before" and "after" pairs, left empty.
    EMPTY = [0, 0, 2, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 4, 3, 1, 1, 1, 1, 1, 2]

    def answer(self, call, data):
        try:
            return self.calls[call](In(data))
        except Fault as e:
            code = e.code
        except OSError as e:
            code = CODES.get(e.errno, IO)
        except ValueError:
            code = 22
        except Exception as e:  # noqa: BLE001 - the Mac gets an error, and the connection goes on
            print("drives:", self.calls[call].__name__, repr(e), file=sys.stderr, flush=True)
            code = SERVER_FAULT
        return u32(code, *[0] * self.EMPTY[call])

    # --- mounting ---

    def root(self, drive):
        fd = drive.root()
        try:
            return self.handle(drive, b"", os.fstat(fd))
        finally:
            os.close(fd)

    def mount(self, call, i):
        if call == 1:
            asked = unicodedata.normalize("NFC", i.opaque(1024).decode(errors="replace")).strip("/")
            for d in self.drives:
                if d.name.casefold() == asked.casefold():
                    try:
                        return u32(OK) + self.fh(self.root(d).number) + u32(1, 1)
                    except (OSError, Fault):
                        return u32(5)
            return u32(2)
        if call == 5:
            return b"".join(u32(1) + opaque(b"/" + d.name.encode()) + u32(0) for d in self.drives) + u32(0)
        return u32(0) if call == 2 else b""

    @staticmethod
    def portmap(call, i):
        if call == 3:
            program, _, protocol = i.u32(), i.u32(), i.u32()
            return u32(PORT if program in (NFS, MOUNT) and protocol == 6 else 0)
        if call == 4:
            return b"".join(u32(1, p, 3, 6, PORT) for p in (NFS, MOUNT)) + u32(0)
        return b""

    def request(self, data):
        i = In(data)
        xid, kind, version = i.u32(), i.u32(), i.u32()
        if kind != 0:
            return None
        if version != 2:
            return u32(xid, 1, 1, 0, 2, 2)
        program, version, call = i.u32(), i.u32(), i.u32()
        for _ in range(2):  # who it says it is, which decides nothing
            i.u32()
            i.opaque(400)
        head, rest = u32(xid, 1, 0, 0, 0), bytes(i.data[i.at:])
        versions = {NFS: (3, 3), MOUNT: (3, 3), PORTMAP: (2, 2)}.get(program)
        if not versions:
            return head + u32(1)
        if version != versions[0]:
            return head + u32(2, *versions)
        if program == NFS:
            return head + (u32(0) + self.answer(call, rest) if call < len(self.calls) else u32(3))
        try:
            return head + u32(0) + (self.mount if program == MOUNT else self.portmap)(call, In(rest))
        except ValueError:
            return head + u32(4)


class Folder:
    """A drive's folder, open for as long as something is done in it."""
    def __init__(self, server, drive, path, node=None):
        self.server, self.drive, self.path, self.node = server, drive, path, node

    def __enter__(self):
        if self.node:
            self.fd = self.server.fd(self.node, os.O_PATH | os.O_DIRECTORY)
            return self.fd
        root = self.drive.root()
        try:
            self.fd = openat2(root, self.path or b".", os.O_PATH | os.O_DIRECTORY)
        except OSError as e:
            if e.errno in (errno.ENOENT, errno.ENOTDIR, errno.EXDEV, errno.ELOOP):
                raise Fault(STALE) from e
            raise
        finally:
            os.close(root)
        return self.fd

    def __exit__(self, *_):
        os.close(self.fd)


def main():
    os.umask(0o022)
    s = socket.socket(fileno=os.dup(0))
    if s.family == socket.AF_INET:
        s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    hidden = os.environ.get("HIDDEN", "").splitlines()
    drives = [Drive(n, line, hidden) for n, line in enumerate(os.environ.get("DRIVES", "").splitlines(), 1)]
    begin = s.recv(4, socket.MSG_WAITALL | socket.MSG_PEEK)
    if begin == b"GET ":
        s.recv(4096)
        names = "".join(d.name + "\n" for d in drives).encode()
        s.sendall(b"HTTP/1.0 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: %d\r\n\r\n" % len(names) + names)
        return
    server = Server(drives, Names(sys.argv[1]))
    record, waiting = b"", b""

    def take(n):
        nonlocal waiting
        parts, have = [waiting], len(waiting)
        while have < n:
            # Files are let go after a moment without requests, so that the PC can unmount the drive.
            if server.open and not select.select([s], [], [], 2)[0]:
                server.let_go()
            got = s.recv(1 << 20)
            if not got:
                raise ConnectionError
            parts.append(got)
            have += len(got)
        whole = b"".join(parts)
        waiting = whole[n:]
        return whole[:n]

    while True:
        n = struct.unpack(">I", take(4))[0]
        size = n & 0x7FFFFFFF
        if size + len(record) > MOST + 65536:
            return
        record += take(size)
        if n >> 31:
            out, record = server.request(record), b""
            if out is not None:
                s.sendall(struct.pack(">I", 0x80000000 | len(out)) + out)


if __name__ == "__main__":
    try:
        main()
    except (ConnectionError, ValueError, struct.error):
        pass
