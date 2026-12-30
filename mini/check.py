#!/usr/bin/env python3
"""Installs the mini Linux in a virtual machine and starts it, as a person would.

    mini/check.py IMAGES OUT [STEP...]

IMAGES is Buildroot's (mini-build/output/images). OUT gets screenshots, the consoles' logs and
summary.txt. It answers the installer's questions with keys, and looks inside through a command line
on the serial console, which systemd.debug_shell opens: the check adds that to its copies of the boot
entries. The virtual machine has no graphics card that macOS could use, so it stops where macOS
would be downloaded. Steps: install, start, keep, update, fallback (all, in that order).
"""
import glob, json, os, re, shutil, socket, subprocess, sys, tarfile, threading, time, http.server, functools

images, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
steps = sys.argv[3:] or ["install", "start", "keep", "update", "fallback"]
os.makedirs(out, exist_ok=True)
stick0, = glob.glob(images + "/macos-pc-mini-*.img")
tar, = glob.glob(images + "/macos-pc-mini-*.tar")
version = re.search(r"mini-([\d.]+)\.img", stick0)[1]
stick, disk = out + "/stick.img", out + "/disk.img"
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


def mtools(image, *cmd):
    # Both images have their FAT partition at 1 MiB.
    return subprocess.run([cmd[0], "-i", image + "@@1M", *cmd[1:]], check=True, capture_output=True, text=True,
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


def install():
    subprocess.run(["cp", "--sparse=always", stick0, stick], check=True); open_shell(stick)
    if os.path.exists(disk):
        os.remove(disk)
    subprocess.run(["truncate", "-s", "120G", disk], check=True)
    vm = VM("install", stick, disk)
    check("the stick starts", vm.up())
    check("its installer opens", vm.until("pgrep -f bin/mac-install", 60))
    time.sleep(4 * slow); vm.shot("install-1")
    vm.type("anyway\n"); time.sleep(3 * slow); vm.shot("install-2-disks")
    vm.type("vdb\n"); time.sleep(2 * slow); vm.shot("install-3-wrong-name")
    check("a disk that isn't there changes nothing", vm.sh("lsblk -nro NAME /dev/vda")[0] == "vda")
    vm.type("\n"); time.sleep(4 * slow); vm.type("anyway\n"); time.sleep(3 * slow)
    vm.type("vda\n"); time.sleep(slow); vm.type("hu\n"); time.sleep(slow); vm.shot("install-4-confirm")
    check("nothing is written before the second answer", vm.sh("lsblk -nro NAME /dev/vda")[0] == "vda")
    vm.type("vda\n")
    ok = vm.until("test -e /run/mac-install.done", 120); vm.shot("install-5-done")
    check("it installs", ok, "" if ok else vm.sh("tail -n 12 /tmp/install.log")[0])
    check("the firmware has its entry", "macOS on a PC" in vm.sh("efibootmgr")[0])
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
    check("the update is copied in", vm.sh(f"ip route | grep -q ^default || sleep 10; curl -fsS http://10.0.2.2:8123/{name} -o /data/{name}", 180)[1] == 0)
    text, status = vm.sh(f"mac-update /data/{name}; s=$?; rm /data/{name}; sync; (exit $s)", 180)
    check("mac-update takes it", status == 0, text[-300:])


def serve():
    h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=out); h.log_message = lambda *a: None
    s = http.server.ThreadingHTTPServer(("127.0.0.1", 8123), h); threading.Thread(target=s.serve_forever, daemon=True).start()
    return s


def update():
    s, name = serve(), updated("20990101.0000", False)
    vm = VM("update", disk); check("it starts", vm.up()); take(vm, name); vm.off(); s.shutdown(); s.server_close()
    open_shell(disk)
    vm = VM("updated", disk); check("the new version starts", vm.up())
    check("it is the new one", "mini.version=20990101.0000" in vm.sh("cat /proc/cmdline")[0])
    check("home is still there", vm.sh("grep kept /home/mac/kept")[1] == 0)
    check("the start counts as good", vm.until("ls /efi/loader/entries | grep -x macos-20990101.0000.conf", 60), vm.sh("ls /efi/loader/entries")[0].replace("\n", " "))
    vm.off()


def fallback():
    s, name = serve(), updated("20990202.0000", True)
    vm = VM("fallback-1", disk); check("it starts", vm.up()); take(vm, name); vm.off(); s.shutdown(); s.server_close()
    vm = VM("fallback-2", disk)
    ok = vm.up(120)
    check("a version that can't start gives way to the one before", ok and "mini.version=" in (line := vm.sh("cat /proc/cmdline")[0]) and "20990202" not in line)
    vm.off()


if __name__ == "__main__":
    for step in steps:
        say(f"-- {step}"); globals()[step]()
    say("all passed" if not failed else f"{len(failed)} failed: " + ", ".join(failed))
    sys.exit(bool(failed))
