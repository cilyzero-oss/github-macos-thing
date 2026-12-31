#!/usr/bin/env python3
"""Installs the mini Linux in a virtual machine and starts it, as a person would.

    mini/check.py IMAGES OUT [STEP...]

IMAGES is Buildroot's (mini-build/output/images). OUT gets screenshots, the consoles' logs and
summary.txt. It answers the installer's questions with keys, and looks inside through a command line
on the serial console, which systemd.debug_shell opens: the check adds that to its copies of the boot
entries. The virtual machine has no graphics card that macOS could use, so it stops where macOS
would be downloaded. Steps: install, start, keep, drives, update, fallback, on a whole disk, drives with a second one beside it; folder and folder_start,
in a folder of another system's partition; beside, next to it in space of its own; menu, the start menu that gives; again,
the stick's update of it; wifi, networks that are only pretended; kinds, the other file systems (all, in that order).
"""
import glob, json, os, re, shutil, socket, subprocess, sys, tarfile, threading, time, http.server, functools

images, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
steps = sys.argv[3:] or ["install", "start", "keep", "drives", "update", "fallback", "folder", "folder_start", "beside", "menu", "again", "wifi", "kinds"]
os.makedirs(out, exist_ok=True)
stick0, = glob.glob(images + "/macos-pc-mini-*.img")
tar, = glob.glob(images + "/macos-pc-mini-*.tar")
version = re.search(r"mini-([\d.]+)\.img", stick0)[1]
stick, disk, shared, kinds_disk, folder_disk, drives_disk = (f"{out}/{n}.img" for n in ("stick", "disk", "shared", "kinds", "folder", "drives"))
kvm = os.access("/dev/kvm", os.W_OK)
slow = 1 if kvm else 8
ovmf = next(p for p in ("/usr/share/OVMF/OVMF_%s_4M.fd", "/usr/share/edk2/x64/OVMF_%s.4m.fd") if os.path.exists(p % "CODE"))
failed = []
results = open(out + "/summary.txt", "a")


def say(line):
    print(line, flush=True)
    results.write(line + "\n"); results.flush()


def check(name, ok, detail=""):
    say(f"{'pass' if ok else 'FAIL'}  {name}" + (f": {detail}" if detail else ""))
    if not ok:
        failed.append(name)


def boot_partition(image):
    """Where an image's FAT partition of ours starts: the one named macos-boot, or the stick's first."""
    with open(image, "rb") as f:
        f.seek(1024); table = f.read(128 * 128)
    entries = [table[i:i + 128] for i in range(0, len(table), 128)]
    names = [e[56:].decode("utf-16le", "ignore").split("\0")[0] for e in entries]
    e = entries[names.index("macos-boot") if "macos-boot" in names else 0]
    return int.from_bytes(e[32:40], "little") * 512


def mtools(image, *cmd):
    return subprocess.run([cmd[0], "-i", f"{image}@@{boot_partition(image)}", *cmd[1:]], check=True, capture_output=True, text=True,
                          env={**os.environ, "MTOOLS_SKIP_CHECK": "1"}).stdout


def open_shell(image):
    """Adds the serial command line to every boot entry of an image."""
    for name in re.findall(r"^::/\S*?([^/\s]+\.conf)$", mtools(image, "mdir", "-b", "::/loader/entries"), re.M):
        text = mtools(image, "mtype", "::/loader/entries/" + name)
        if "debug_shell" in text:
            continue
        with open(out + "/entry", "w") as f:
            f.write(re.sub(r"(?m)^(options .*)$", r"\1 systemd.debug_shell=ttyS0", text))
        mtools(image, "mcopy", "-o", out + "/entry", "::/loader/entries/" + name)


class VM:
    def __init__(self, name, *drives):
        self.name, self.log = name, open(f"{out}/{name}.serial", "wb")
        for f in ("qmp", "ser"):
            if os.path.exists(f"{out}/{f}"):
                os.remove(f"{out}/{f}")
        if not os.path.exists(out + "/vars.fd"):
            shutil.copy(ovmf % "VARS", out + "/vars.fd")
        cmd = ["qemu-system-x86_64", "-machine", "q35", "-smp", "4", "-m", "4G", "-accel", "kvm" if kvm else "tcg,thread=multi",
               "-cpu", "host" if kvm else "max", "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf % 'CODE'}",
               "-drive", f"if=pflash,format=raw,file={out}/vars.fd", "-device", "virtio-vga", "-display", "none",
               "-device", "qemu-xhci", "-device", "usb-kbd", "-nic", "user,model=virtio", "-audiodev", "none,id=a", "-device", "intel-hda", "-device", "hda-duplex,audiodev=a",
               "-chardev", f"socket,id=s,path={out}/ser,server=on,wait=off", "-serial", "chardev:s",
               "-qmp", f"unix:{out}/qmp,server=on,wait=off"]
        for i, d in enumerate(drives):
            cmd += ["-drive", f"if=none,id=d{i},format=raw,file={d},cache=unsafe"]
            cmd += ["-device", f"usb-storage,drive=d{i},bootindex={i}" if d == stick else f"virtio-blk-pci,drive=d{i},bootindex={i}"]
        self.began, self.buf = time.time(), b""
        self.p = subprocess.Popen(cmd, cwd=out, stderr=open(f"{out}/{name}.qemu", "w"))
        self.ser, self.qmp = self.connect("ser"), self.connect("qmp")
        self.qf = self.qmp.makefile("rw"); self.qf.readline(); self.cmd("qmp_capabilities")
        threading.Thread(target=self.read, daemon=True).start()

    def connect(self, f):
        for _ in range(100):
            try:
                s = socket.socket(socket.AF_UNIX); s.connect(f"{out}/{f}"); return s
            except OSError:
                time.sleep(0.1)
        sys.exit("QEMU did not start: " + open(f"{out}/{self.name}.qemu").read())

    def read(self):
        while data := self.ser.recv(65536):
            self.buf += data; self.log.write(data); self.log.flush()

    def cmd(self, name, **args):
        self.qf.write(json.dumps({"execute": name, "arguments": args}) + "\n"); self.qf.flush()
        while True:
            r = json.loads(self.qf.readline())
            if "return" in r or "error" in r:
                return r

    def shot(self, name):
        self.cmd("screendump", filename=f"{out}/{name}.png", format="png")

    def type(self, text):
        for c in text:
            self.cmd("send-key", keys=[{"type": "qcode", "data": {"\n": "ret", " ": "spc"}.get(c, c)}]); time.sleep(0.15 * (1 if kvm else 3))

    def key(self, *names):
        for n in names:
            self.cmd("send-key", keys=[{"type": "qcode", "data": n}]); time.sleep(0.5 * (1 if kvm else 3))

    def sh(self, command, timeout=60):
        """What a command prints in the machine, and its status."""
        start = len(self.buf)
        self.ser.sendall(f"{command}; echo \"@@$?@\"@\n".encode())
        end = time.time() + timeout * slow
        while time.time() < end:
            m = re.search(rb"@@(\d+)@@", self.buf[start:])
            if m:
                text = self.buf[start:start + m.start()].decode(errors="replace").replace("\r", "")
                text = re.sub(r"\x1b[\[\]][0-9;?]*[a-zA-Z]?", "", text)
                return text.split("\n", 1)[-1].strip() if "\n" in text else "", int(m[1])
            time.sleep(0.1)
        return "(no answer)", -1

    def up(self, timeout=60):
        """Waits for the serial command line. Before it is there, keys sent would go to the boot menu."""
        end = time.time() + timeout * slow
        while time.time() < end and self.p.poll() is None:
            if re.search(rb"sh-[\d.]+# ", self.buf) and self.sh("true", 5)[1] == 0:
                time.sleep(1); self.sh("stty cols 500; bind 'set enable-bracketed-paste off'")
                # There is no ldd: the loader itself says what is missing.
                self.sh("ldd() { local f; for f; do LD_TRACE_LOADED_OBJECTS=1 LD_WARN=yes LD_BIND_NOW=1 /lib64/ld-linux-x86-64.so.2 $f || echo $f not found; done 2>&1; }")
                return True
            time.sleep(0.2)
        if self.p.poll() is not None:
            say(f"      the virtual machine ended by itself, status {self.p.returncode}")
            return False
        self.shot(self.name + "-stuck")
        return False

    def until(self, command, timeout):
        end = time.time() + timeout * slow
        while time.time() < end and self.p.poll() is None:
            if self.sh(command)[1] == 0:
                return True
            time.sleep(1)
        return False

    def off(self, asked=False):
        if not asked:
            if self.p.poll() is not None:
                return False
            self.sh("systemctl --no-block poweroff")
        try:
            self.p.wait(60 * slow); return True
        except subprocess.TimeoutExpired:
            self.shot(self.name + "-hangs"); self.p.kill(); self.p.wait(); return False


def session(vm):
    """The installed system's session is up, asks for macOS and has what the Mac needs."""
    check("it starts", vm.up(), f"command line after {time.time() - vm.began:.0f} s")
    check("the Mac's session runs", vm.until("pgrep -f /usr/lib/mac-session/mac-session", 60))
    time.sleep(3 * slow); vm.shot(vm.name)
    vm.until("systemctl is-system-running --wait | grep -qE 'running|degraded'", 60)
    out_, _ = vm.sh("systemctl --failed --no-legend --plain")
    check("no unit failed", out_ == "", out_)
    say("      " + vm.sh("systemd-analyze")[0].replace("\n", " | "))


def blank(image, size):
    if os.path.exists(image):
        os.remove(image)
    subprocess.run(["truncate", "-s", size, image], check=True)


def installer(name, *disks):
    subprocess.run(["cp", "--sparse=always", stick0, stick], check=True); open_shell(stick)
    vm = VM(name, stick, *disks)
    check("the stick starts", vm.up())
    check("its installer opens", vm.until("pgrep -f bin/mac-install", 60))
    time.sleep(4 * slow); vm.shot(name + "-1")
    return vm


def answer(vm, *lines):
    for line in lines:
        vm.type(line + "\n"); time.sleep(3 * slow)


def finish(vm, firmware=True):
    ok = vm.until("test -e /run/mac-install.done", 240); vm.shot(vm.name + "-done")
    check("it installs", ok, "" if ok else vm.sh("tail -n 12 /tmp/install.log")[0])
    if firmware:
        check("the firmware has its entry", "macOS on a PC" in vm.sh("efibootmgr")[0])


def install():
    blank(disk, "120G")
    vm = installer("install", disk)
    answer(vm, "anyway"); vm.shot("install-2-disks")
    vm.key("9", "down", "esc"); time.sleep(3 * slow); vm.shot("install-3-stopped")
    check("Esc changes nothing", vm.sh("lsblk -nro NAME /dev/vda")[0] == "vda")
    answer(vm, "", "anyway"); vm.key("up"); answer(vm, "", "", "hu"); vm.shot("install-4-confirm")
    check("nothing is written before the last answer", vm.sh("lsblk -nro NAME /dev/vda")[0] == "vda")
    answer(vm, "vda"); finish(vm)
    say("      " + vm.sh("free -m | awk '/Mem/{print \"memory in use: \" $3 \" MB\"}'")[0])
    vm.off(); open_shell(disk)


def start():
    vm = VM("start", disk); session(vm)
    check("it is this version", vm.sh("cat /usr/lib/mac-session/version")[0] == version)
    for what, command in {
        "its data partition is mounted": "mountpoint -q /data && mountpoint -q /home && mountpoint -q /var/lib/iwd",
        "the screen is sway's": "pgrep -x sway && pgrep -x foot",
        "the power button is the session's": "systemd-inhibit --list --no-pager | grep handle-power-key",
        "sway takes its settings": "! journalctl -b -o cat --no-pager | grep -E 'Error on line|swaynag'",
        "a window named as the Mac's comes to the front, full screen": "export SWAYSOCK=$(ls /run/user/1000/sway-ipc.*); setsid swaymsg exec 'foot --app-id reims-vgpu sleep 60' && sleep 15; swaymsg -t get_tree | jq -e '.. | objects | select(.app_id? == \"reims-vgpu\") | .fullscreen_mode == 1 and .visible' && swaymsg '[app_id=reims-vgpu] kill'",
        "it is online": "for i in $(seq 40); do getent hosts example.com && break; ip route | grep -q ^default && break; sleep 1; done; ip route | grep ^default",
        "every program finds its libraries": "ldd /opt/reims-vgpu/bin/* /opt/reims-vgpu/qemu/bin/* | grep -c libc.so.6 && ! ldd /opt/reims-vgpu/bin/* /opt/reims-vgpu/qemu/bin/* | grep 'not found'",
        "libraries opened by name are there": "for l in libva.so.2 libva-drm.so.2 libdecor-0.so.0 libvulkan.so.1 libEGL.so.1 libGL.so.1 libwayland-cursor.so.0 libXss.so.1 libXcursor.so.1; do ls /usr/lib/$l || exit 1; done",
        "reims-ctl runs as the session's user": "su - mac -c 'reims-ctl --version && reims-ctl list'",
        "QEMU runs": "/opt/reims-vgpu/qemu/bin/qemu-system-aarch64 --version",
        "the AMD Vulkan driver loads": "grep -h /usr/lib/libvulkan_radeon.so /usr/share/vulkan/icd.d/* && ! ldd /usr/lib/libvulkan_radeon.so /usr/lib/dri/radeonsi_drv_video.so | grep -E 'not found|undefined'",
        "the video driver is there": "ls /usr/lib/dri/radeonsi_drv_video.so",
        "the PC's settings are made": "test $(cat /proc/sys/vm/max_map_count) = 1048576 && test $(cat /sys/module/udmabuf/parameters/list_limit) = 32768 && stat -c %G /dev/udmabuf | grep kvm",
        "sound's service runs": "XDG_RUNTIME_DIR=/run/user/1000 su mac -c 'systemctl --user is-active pipewire.socket wireplumber'",
        "the user's manager answers (VM scopes)": "XDG_RUNTIME_DIR=/run/user/1000 su mac -c 'systemd-run --user --scope -- true'",
        "the user may turn the PC off": "su mac -c 'sudo -n true'",
        "the keyboard's layout is kept": "tr '\\0' '\\n' < /proc/$(pgrep -x sway | head -1)/environ | grep -x XKB_DEFAULT_LAYOUT=hu",
        "a file can be left at home": "su mac -c 'echo kept > ~/kept' && echo lost > /etc/lost && cat /etc/machine-id > /data/id",
        "the amdgpu driver is in the kernel's modules": "modinfo -n amdgpu iwlwifi rtw89_pci mt7921e r8169 snd_hda_intel && modprobe amdgpu && grep -w ^amdgpu /proc/modules",
        "modules load for the hardware there is": "grep -w ^snd_hda_intel /proc/modules",
        "the screen's user gets USB devices (ACLs)": "udevadm --version && systemctl --version | grep +ACL",
    }.items():
        text, status = vm.sh(command)
        check(what, status == 0, text[-300:] if status else "")
    say("      " + vm.sh("doctor=$(su - mac -c 'reims-ctl doctor' 2>&1); echo \"$doctor\" | head -n 40")[0].replace("\n", "\n      "))
    vm.cmd("system_powerdown")
    check("the power button turns it off, through the session", vm.off(asked=True))


def keep():
    vm = VM("keep", disk); check("it starts again", vm.up())
    check("home is kept, /etc is as new", vm.sh("grep kept /home/mac/kept && test ! -e /etc/lost && cmp /etc/machine-id /data/id")[1] == 0)
    vm.type("t"); time.sleep(4 * slow); vm.shot("keep-menu")
    check("it turns off", vm.off())


def updated(new, breaks):
    """An update file of version NEW with this one's files; one that BREAKS can't start."""
    src, dst = out + "/files", f"{out}/mini-{new}.tar"
    with tarfile.open(tar) as t:
        t.extractall(src, filter="data")
    d = f"{src}/{new}"; os.rename(f"{src}/{version}", d)
    if breaks:
        # The kernel finds no first stage, panics, and restarts the PC (panic=10), three times.
        open(d + "/initrd", "wb").write(b"nothing")
    subprocess.run("sha256sum linux initrd system.sqfs > SHA256SUMS", shell=True, cwd=d, check=True)
    subprocess.run(["tar", "-C", src, "-cf", dst, new], check=True); shutil.rmtree(src)
    return os.path.basename(dst)


def take(vm, name):
    check("the update is copied in", vm.sh(f"curl -fsS --retry 30 --retry-delay 2 --retry-all-errors http://10.0.2.2:8123/{name} -o /data/{name}", 180)[1] == 0)
    text, status = vm.sh(f"mac-update /data/{name}; s=$?; rm /data/{name}; sync; (exit $s)", 180)
    check("mac-update takes it", status == 0, text[-300:])


def tab(vm, want, timeout=60):
    """Whether what the Mac's PC Updates tab is told comes to be WANT, a jq condition; and what it is told."""
    ask = "curl -s http://127.0.0.1:8137/status"
    return vm.until(f"{ask} | jq -e '{want}'", timeout), vm.sh(ask)[0][-600:]


def press(vm, name, new):
    """The same as take(), as the tab does it: the service finds, downloads and installs it. The release is this PC's."""
    digest = subprocess.run(["sha256sum", f"{out}/{name}"], check=True, capture_output=True, text=True).stdout.split()[0]
    os.rename(f"{out}/{name}", f"{out}/macos-pc-mini-{new}.tar")
    with open(out + "/mini-latest.txt", "w") as f:
        f.write(f"{new} {digest}\n{new} Something new\n20200101.0000 Something old\n")
    check("the tab's service runs", *tab(vm, ".installed == \"" + version + "\" and .restart == \"\""))
    vm.sh("sed -i 's|https://github.com/[^\"]*/download/mini|http://10.0.2.2:8123|' /usr/bin/mac-update /usr/lib/mac-updates/mac-updates && systemctl restart mac-updates")
    post = "curl -s -X POST -H 'X-Mac-Updates: 1' http://127.0.0.1:8137"
    tab(vm, "true"); vm.sh(f"{post}/auto?on=0; {post}/check")
    check("the tab shows the update", *tab(vm, ".newer and .changes == [\"Something new\"] and .phase == \"idle\""))
    vm.sh(f"{post}/install")
    check("the tab installs it, for the next restart", *tab(vm, ".installed == \"" + new + "\" and .restart == \"pc\" and .error == \"\" and .phase == \"idle\"", 240))
    vm.sh("sync")


def serve():
    h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=out); h.log_message = lambda *a: None
    s = http.server.ThreadingHTTPServer(("127.0.0.1", 8123), h); threading.Thread(target=s.serve_forever, daemon=True).start()
    return s


def drives():
    """The PC's other drives, for the Mac's Finder (`mac drives`). check-drives.sh has the parts."""
    here = os.path.dirname(os.path.abspath(__file__))
    shutil.copy(here + "/check-drives.sh", out); shutil.copy(here + "/../os/drives/check-pc.py", out)
    blank(drives_disk, "4G"); s = serve()

    def begin(name):
        vm = VM(name, disk, drives_disk); check("it starts", vm.up())
        check("the check is copied in", vm.sh("export LANG=C.UTF-8; cd /tmp && curl -fsS --retry 30 --retry-delay 2 --retry-all-errors -O http://10.0.2.2:8123/check-drives.sh -O http://10.0.2.2:8123/check-pc.py && cp check-pc.py /usr/lib/mac-session/", 90)[1] == 0)
        return vm

    def part(vm, name, what, timeout=60):
        text, status = vm.sh(f"bash /tmp/check-drives.sh {name}", timeout)
        check(what, status == 0, text[-900:] if status else "")
    vm = begin("drives")
    part(vm, "make", "the other drives are made", 240)
    vm.until("systemctl is-active mac-drives", 60)
    part(vm, "off", "they are left alone until it is turned on")
    part(vm, "on", "it is turned on", 120)
    part(vm, "list", "Windows' drive can be written, the unclean one read, and other systems are left out")
    part(vm, "serve", "the Mac is told of them")
    part(vm, "write", "the Mac's files arrive on Windows' drive", 300)
    part(vm, "same", "the files that were there are the same")
    check("it turns off", vm.off())
    vm = begin("drives-again")
    part(vm, "again", "they are there after a restart, and were left clean", 120)
    part(vm, "same", "the files are still the same")
    part(vm, "asleep", "with a sleeping Windows its drives are only read", 120)
    check("it turns off", vm.off()); s.shutdown(); s.server_close()


def update(disk=disk):
    s, name = serve(), updated("20990101.0000", False)
    vm = VM("update", disk); check("it starts", vm.up()); press(vm, name, "20990101.0000"); vm.off(); s.shutdown(); s.server_close()
    open_shell(disk)
    vm = VM("updated", disk); check("the new version starts", vm.up())
    check("it is the new one", "mini.version=20990101.0000" in vm.sh("cat /proc/cmdline")[0])
    check("home is still there", vm.sh("grep kept /home/mac/kept")[1] == 0)
    check("the start counts as good", vm.until("ls /efi/loader/entries | grep -x macos-20990101.0000.conf", 60), vm.sh("ls /efi/loader/entries")[0].replace("\n", " "))
    check("the tab has nothing left to do", *tab(vm, ".restart == \"\" and .error == \"\""))
    vm.off()


def fallback(disk=disk):
    s, name = serve(), updated("20990202.0000", True)
    vm = VM("fallback-1", disk); check("it starts", vm.up()); take(vm, name); vm.off(); s.shutdown(); s.server_close()
    vm = VM("fallback-2", disk)
    ok = vm.up(120)
    check("a version that can't start gives way to the one before", ok and "mini.version=" in (line := vm.sh("cat /proc/cmdline")[0]) and "20990202" not in line)
    check("the tab says so", *tab(vm, "(.error | contains(\"20990202.0000 did not start\")) and .restart == \"\""))
    vm.off()


# Another system's files, spread over its partition, and whether they are still the same.
FILL = "for d in a b c d e f g h; do mkdir /mnt/$d; cp -r /usr/share/X11 /mnt/$d/; dd if=/dev/urandom of=/mnt/$d/big bs=1M count=8 2>/dev/null; done; (cd /mnt; find . -type f ! -name sums | xargs sha256sum > /mnt/sums); umount /mnt"
SAME = "mount -o ro {0} /mnt && (cd /mnt && test $(wc -l < sums) -gt 100 && sha256sum -s -c sums); s=$?; umount /mnt; (exit $s)"


def other_system(name, image):
    """The installer, beside a disk as a Linux has it: a boot partition, all the rest its own, and the bit at the end that no partition has."""
    blank(image, "400G")
    vm = installer(name, image)
    vm.sh("printf 'label: gpt\\nsize=1GiB, type=U, name=EFI\\nsize=836757504, type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, name=root, attrs=GUID:59\\n' | sfdisk /dev/vda && udevadm settle && mkfs.fat -F 32 /dev/vda1 && mkfs.ext4 -q -F -L arch /dev/vda2")
    # The other system: a systemd-boot of its own, and a Linux that ends in a command line on the serial console.
    vm.sh("mount /dev/vda1 /mnt && mkdir -p /mnt/EFI/systemd /mnt/loader/entries && cp /efi/EFI/BOOT/BOOTX64.EFI /mnt/EFI/systemd/systemd-bootx64.efi && cp /efi/mini/*/linux /efi/mini/*/initrd /mnt/ && printf 'title Arch Linux\\nlinux /linux\\ninitrd /initrd\\noptions console=ttyS0 rdinit=/bin/sh other.system\\n' > /mnt/loader/entries/arch.conf; umount /mnt")
    check("the other system is made", vm.sh("mount /dev/vda2 /mnt && " + FILL, 240)[1] == 0)
    before = vm.sh("sfdisk -d /dev/vda | grep -E 'label-id|vda[12] '")[0]
    boot = vm.sh("lsblk -dnro PARTUUID /dev/vda1")[0]
    return vm, before, boot


def folder():
    """In a folder of the other system's partition: nothing else there changes."""
    vm, before, boot = other_system("folder", folder_disk)
    open(out + "/folder-uuid", "w").write(boot)
    answer(vm, "anyway", "1"); time.sleep(5 * slow); vm.shot("folder-2-places")
    answer(vm, "2", "hu"); vm.shot("folder-3-confirm")
    check("nothing is written before the last answer", vm.sh("mount -o ro /dev/vda1 /mnt; test ! -e /mnt/mini; s=$?; umount /mnt; (exit $s)")[1] == 0)
    began = time.time(); answer(vm, "yes"); finish(vm); say(f"      it took {time.time() - began:.0f} s")
    check("no partition has changed", vm.sh("sfdisk -d /dev/vda | grep -E 'label-id|vda[12] '")[0] == before and vm.sh("lsblk -nro NAME /dev/vda | wc -l")[0] == "3")
    text, status = vm.sh("e2fsck -f -n /dev/vda2 && " + SAME.format("/dev/vda2"), 240)
    check("its file system is sound, and every file is the same", status == 0, text[-300:] if status else "")
    vm.off()


def folder_start():
    """What folder left: the menu, the start, an update, one that fails, and the same installed again."""
    menu(folder_disk, "folder")
    vm = VM("folder-kept", folder_disk); check("it starts again", vm.up())
    check("the system is in the folder", vm.sh("mountpoint -q /data && mountpoint -q /home && ls /data/system/*/system.sqfs && ls -d /disk/other/macos-on-a-pc")[1] == 0)
    check("only root sees the other system's files", vm.sh("su mac -c 'ls /disk/other' 2>&1")[1] != 0)
    vm.sh("su mac -c 'echo kept > ~/kept'"); vm.off()
    update(folder_disk); fallback(folder_disk)
    vm = installer("folder-again", folder_disk)
    state = "dumpe2fs -h /dev/vda2 2>/dev/null | grep -E 'state|features'"
    text = vm.sh(state)[0]
    check("it leaves the other system's partition clean", "needs_recovery" not in text and re.search(r"state: *clean$", text, re.M) is not None, text)
    check("and its files the same", vm.sh(SAME.format("/dev/vda2"), 240)[1] == 0)
    vm.sh("tune2fs -E force_fsck /dev/vda2"); noted = "errors" in vm.sh(state)[0]
    answer(vm, "anyway", "1"); time.sleep(5 * slow); answer(vm, "2", "hu"); vm.shot("folder-again-confirm")
    answer(vm, "yes"); finish(vm)
    check("a partition that notes errors is checked first", noted and "errors" not in vm.sh(state)[0])
    check("the old Mac is gone, the other files are there", vm.sh("mount -o ro /dev/vda2 /mnt; test ! -e /mnt/macos-on-a-pc/home/mac/kept; s=$?; umount /mnt; (exit $s)")[1] == 0 and vm.sh(SAME.format("/dev/vda2"), 240)[1] == 0)
    vm.off(); open_shell(folder_disk)
    vm = VM("folder-again-start", folder_disk); session(vm); vm.off()
    # There is no macOS in partitions of its own here, so the update is the third choice.
    again(folder_disk, "folder-update", "3")


def beside():
    """The other system's partition gets smaller."""
    vm, before, boot = other_system("beside", shared)
    open(out + "/shared-uuid", "w").write(boot)
    answer(vm, "anyway", "1"); time.sleep(10 * slow); vm.shot("beside-2-places")
    answer(vm, "1"); time.sleep(5 * slow); vm.shot("beside-2-sizes"); answer(vm, "2", "hu"); vm.shot("beside-3-confirm")
    check("nothing is written before the last answer", vm.sh("sfdisk -d /dev/vda | grep -E 'label-id|vda[12] '")[0] == before)
    answer(vm, "yes"); finish(vm)
    after = vm.sh("sfdisk -d /dev/vda | grep -E 'label-id|vda[12] '")[0]
    sizes = [int(n) * 512 / 1e9 for n in re.findall(r"vda2 .*?size= *(\d+)", before + after)]
    check("the other partitions keep their place, UUID, kind and name", re.sub(r"(vda2 .*?size=) *\d+", r"\1", before) == re.sub(r"(vda2 .*?size=) *\d+", r"\1", after), after)
    check("the other system gave 150 GB", len(sizes) == 2 and abs(sizes[0] - sizes[1] - 150) < 1, str(sizes))
    text, status = vm.sh("e2fsck -f -n /dev/vda2 && " + SAME.format("/dev/vda2"), 240)
    check("its file system is sound, and every file is the same", status == 0, text[-300:] if status else "")
    vm.off()


def menu(image=shared, name="shared"):
    """A disk that beside or folder left: its menu starts the other system, and macOS by itself."""
    boot = open(f"{out}/{name}-uuid").read()
    vm = VM(name + "-menu", image)
    end = time.time() + 90 * slow
    while b"Arch Linux" not in vm.buf and time.time() < end:
        time.sleep(0.1)
    # Not every firmware for virtual machines has a driver for the keyboard, so the keys go by the serial
    # console, or else by the keyboard; the menu's own highlight says whether they arrived.
    way = 0
    def press(key):
        if way % 2:
            vm.cmd("send-key", keys=[{"type": "qcode", "data": key}])
        else:
            vm.ser.sendall({"down": b"\x1b[B", "up": b"\x1b[A", "ret": b"\r"}[key])
    def chosen():
        return (re.findall(rb"\x1b\[47m *(macOS|Arch Linux|Reboot)", vm.buf) or [b"macOS"])[-1]
    while (at := chosen()) != b"Arch Linux" and time.time() < end:
        press("down" if at == b"macOS" else "up"); time.sleep(1)
        if chosen() == at:
            way += 1
    vm.shot(name + "-4-menu"); press("ret")
    while b"~ # " not in vm.buf and time.time() < end:
        time.sleep(0.1)
    ok = "other.system" in vm.sh("mount -t proc p /proc; cat /proc/cmdline")[0]
    check("the menu starts the other system", ok, "" if ok else re.sub(r"[^\n -~]|\x1b\[[0-9;]*[a-zA-Z]", "", vm.buf[-1500:].decode(errors="replace")))
    # The kernel's own messages come out on this console too, and would land in the middle of the answer.
    told = vm.sh("mount -t sysfs s /sys; echo 1 > /proc/sys/kernel/printk; mount -t efivarfs e /sys/firmware/efi/efivars; cat /sys/firmware/efi/efivars/LoaderDevicePartUUID-* | tr -cd 'A-F0-9a-f-'")[0]
    check("which is told of its own boot partition", boot.lower() in told.lower() and boot != "", f"{told[-36:]} for {boot}")
    vm.p.kill(); vm.p.wait()

    open_shell(image)
    vm = VM(name + "-start", image); session(vm); vm.off()


def again(image=shared, name="again", choice="4"):
    """The stick updates what beside or folder left: the version from before stays, and so do the files."""
    old = "20200101.0000"
    open_shell(image)
    vm = VM(name + "-before", image); check("it starts", vm.up()); vm.until("test -d /home/mac", 30)
    check("a file is written", vm.sh("su mac -c 'echo kept > ~/kept' && sync && grep kept /home/mac/kept")[1] == 0)
    vm.sh(f"for d in /efi/mini /data/system; do test ! -d $d/{version} || mv $d/{version} $d/{old}; done; cd /efi/loader/entries; sed 's/{version}/{old}/g' macos-{version}.conf > macos-{old}.conf; rm macos-{version}.conf; sync"); vm.off()
    vm = installer(name, image); before = vm.sh("sfdisk -d /dev/vda")[0]
    answer(vm, "anyway"); vm.shot(name + "-2-how"); answer(vm, choice); finish(vm, firmware=False)
    check("no partition has changed", vm.sh("sfdisk -d /dev/vda")[0] == before)
    vm.off(); open_shell(image)
    vm = VM(name + "-after", image); session(vm)
    check("it is this version, and the files are kept", vm.sh(f"grep -q mini.version={version} /proc/cmdline && grep kept /home/mac/kept && ls -d /efi/mini/{old}")[1] == 0)
    vm.off()


def wifi():
    """Joins networks that the kernel only pretends (mac80211_hwsim), with iwd as their access points."""
    vm = installer("wifi")
    # iwd makes the devices anew, so that their numbers can be others than 0 to 5, and one can get lost
    # between them where that goes fast: there are more than are needed, and they are counted once they stay.
    known = "busctl --json=short call net.connman.iwd / org.freedesktop.DBus.ObjectManager GetManagedObjects | jq -r '.data[0][][\"net.connman.iwd.Device\"].Name.data // empty' | sort"
    vm.sh("modprobe mac80211_hwsim radios=6")
    devices = f"a=$({known}); sleep 4; b=$({known}); test \"$a\" = \"$b\" && test $(echo \"$a\" | wc -l) -ge 4"
    ok = vm.until(devices, 40); own, *points = vm.sh(known)[0].split() or [""]
    check("there are devices to pretend with", ok and len(points) > 2, "" if ok else vm.sh("ls /sys/class/net; iwctl device list; journalctl -b -u iwd -o cat --no-pager | tail -n 20")[0])
    if len(points) < 3:
        vm.off(); return
    names = ["Plain-1234", "Two  spaces 5G", "Kávé & \"Tea\""]
    for n, name in enumerate(names):
        w = points[n]
        # iwd takes a moment for each step, and refuses the next one until then.
        up = vm.until(f"iwctl device {w} set-property Mode ap; sleep 1; iwctl ap {w} start '{name}' 'pass word {n}'; sleep 1; iwctl ap {w} show | grep -qE 'Started +yes'", 30)
        check(f"an access point is there: {name}", up, "" if up else vm.sh(f"iwctl device list; iwctl ap {w} show; journalctl -b -u iwd -o cat --no-pager | tail -n 15; dmesg | tail -n 5")[0])
    for n, name in enumerate(names):
        listed = vm.sh("printf 'q\\n' | TERM=dumb mac-wifi", 90)[0]
        m = re.search(r"^ +(\d+)  " + re.escape(name) + r"$", listed, re.M)
        check(f"the list has: {name}", m is not None, "" if m else listed[-300:] + vm.sh(f"iwctl device list; iwctl station {own} show; journalctl -b -u iwd -o cat --no-pager | tail -n 15")[0])
        if m:
            text, status = vm.sh(f"printf '%s\\n' {m[1]} 'wrong password' x {m[1]} 'pass word {n}' > /tmp/keys; timeout 200 mac-wifi < /tmp/keys", 230)
            state = vm.sh(f"iwctl station {own} show | grep -E 'State|Connected network'")[0]
            check(f"it joins it, after a wrong password: {name}", " connected" in state and name in state, state + text[-200:])
    vm.off()


def kinds():
    """btrfs and Windows' NTFS get smaller too, and macOS can be installed again in its place."""
    blank(kinds_disk, "450G")
    vm = installer("kinds", kinds_disk)
    vm.sh("printf 'label: gpt\\nsize=220GB\\ntype=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\\n' | sfdisk /dev/vda && udevadm settle && mkfs.btrfs -q /dev/vda1 && mkfs.ntfs -Q -q /dev/vda2", 120)
    check("the btrfs partition is made", vm.sh("mount /dev/vda1 /mnt && " + FILL, 240)[1] == 0)
    check("the NTFS partition is made", vm.sh("for n in 1 2 3 4 5 6; do dd if=/dev/urandom of=/tmp/n$n bs=1M count=8 2>/dev/null; ntfscp -q /dev/vda2 /tmp/n$n n$n || break; done; ntfscat /dev/vda2 n6 | cmp - /tmp/n6", 240)[1] == 0)
    # The script itself, with its answers from a file; it can't restart the machine here.
    vm.sh("systemctl() { :; }; sleep() { [ $1 != infinity ] || exit; command sleep $1; }; export -f systemctl sleep; run() { rm -f /run/mac-install.done; printf '%s\\n' \"$@\" | TERM=dumb mac-install > /tmp/run.log 2>&1; test -e /run/mac-install.done; }")
    def run(what, *answers):
        ok = vm.sh("run " + " ".join(answers), 300)[1] == 0
        check(what, ok, "" if ok else vm.sh("tail -n 25 /tmp/run.log")[0])
    run("btrfs gives room", "anyway", "1", "1", "190", "us", "yes")
    text, status = vm.sh("btrfs check --readonly /dev/vda1 && " + SAME.format("/dev/vda1"), 240)
    check("it is sound, and every file is the same", status == 0, text[-300:] if status else "")
    vm.sh("sfdisk -d /dev/vda > /tmp/table")
    run("macOS is installed again in its place", "anyway", "3", "1", "us", "vda")
    check("the partitions are as they were", vm.sh("sfdisk -d /dev/vda | cmp - /tmp/table")[1] == 0)
    run("NTFS gives room", "anyway", "1", "1", "110", "us", "yes")
    text, status = vm.sh("ntfsresize --info --force /dev/vda2 && for n in 1 2 3 4 5 6; do ntfscat -f /dev/vda2 n$n 2>/dev/null | cmp - /tmp/n$n || exit_=1; done; test -z \"$exit_\"", 240)
    check("it is sound, and every file is the same", status == 0, text[-300:] if status else "")
    vm.sh("sfdisk --delete /dev/vda 3 4; udevadm settle")
    run("free space is used", "anyway", "1", "1", "120", "us", "yes")
    check("the partitions beside it stay", vm.sh("sfdisk -d /dev/vda | grep -cE 'vda[12] '")[0] == "2" and vm.sh("lsblk -nro PARTLABEL /dev/vda | grep -c macos-")[0] == "4")
    vm.sh("sed 's/^title \"This PC.s disks\".*/echo $((1 2))/' /usr/bin/mac-install > /tmp/broken; printf 'anyway\\n' | TERM=dumb bash /tmp/broken > /tmp/run.log 2>&1")
    check("a mistake in the installer stays on the screen", vm.sh("grep -q 'syntax error' /tmp/run.log && grep -q 'Nothing was changed' /tmp/run.log")[1] == 0, vm.sh("tail -n 5 /tmp/run.log")[0])
    vm.sh("unset -f systemctl sleep"); vm.off()


if __name__ == "__main__":
    for step in steps:
        say(f"-- {step}"); globals()[step]()
    say("all passed" if not failed else f"{len(failed)} failed: " + ", ".join(failed))
    sys.exit(bool(failed))
