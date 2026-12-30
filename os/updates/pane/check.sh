#!/bin/bash
# Installs OUT/tab.tgz on this Mac with add-tab.sh, as a user would, and takes pictures of the tab with a
# stand-in for the PC: os/updates/pane/check.sh OUT. For GitHub's Macs: it changes the Mac it runs on.
set -euxo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); out=$(cd "$1" && pwd)
sw_vers; uname -a
# The PC's address, on this Mac itself: the daemon then connects as it does in the VM.
sudo ifconfig lo0 alias 10.0.2.2
cp "$out/tab.tgz" "$HERE/../tab.tgz"
cat > /tmp/pc.py <<'X'
import http.server, json, pathlib, sys
here = pathlib.Path(sys.argv[1])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        f = {"/status": pathlib.Path("/tmp/status"), "/mac": here/"add-tab.sh", "/tab.tgz": here/"tab.tgz"}[self.path]
        b = f.read_bytes(); self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        with open("/tmp/asked", "a") as f: f.write(f"{self.path} {self.headers.get('Host')} {self.headers.get('X-Mac-Updates')}\n")
        self.path = "/status"; self.do_GET()
http.server.ThreadingHTTPServer(("10.0.2.2", 8137), H).serve_forever()
X
state() { python3 - "$@" > /tmp/status.new <<'X'
import json, sys, time
s = dict(phase="idle", installed="0dcd8b74c", latest="57168f991", newer=False, changes=[], checked=int(time.time()) - 720,
         auto=True, error="", line="", restart="", linux_step=False, tab="1")
s.update(json.loads(sys.argv[1])); print(json.dumps(s))
X
mv /tmp/status.new /tmp/status; }
state '{}'
python3 /tmp/pc.py "$HERE/.." & pc=$!
trap 'kill $pc 2>/dev/null || true' EXIT
sleep 1
curl -s 10.0.2.2:8137/mac | sh
# The daemon passes a request on.
printf 'GET /status HTTP/1.0\r\nHost: 10.0.2.2:8137\r\n\r\n' | nc -U /var/run/local.macos-on-a-pc.updates.sock | tee "$out/daemon.txt"
grep -q '"phase"' "$out/daemon.txt"
picture() { sleep 4; screencapture -x "$out/$1.png"; }
sleep 10
picture 1-current
state '{"newer": true, "changes": ["Try a mouse lock after a tap of Shift, for Roblox'"'"'s Shift Lock", "Have the guest'"'"'s mouse take its cursor to another display", "Start the Mac on one screen from the boot menu"]}'
picture 2-newer
# A press of its button and its switch, where this Mac lets a script do that.
cat > /tmp/press.m <<'X'
#import <AppKit/AppKit.h>
int main(int c, char **v) { // at a share of the screen's width and height
    CGRect r = CGDisplayBounds(CGMainDisplayID());
    CGPoint p = {r.size.width * atof(v[1]), r.size.height * atof(v[2])};
    for (int t = kCGEventLeftMouseDown; t <= kCGEventLeftMouseUp; t++) {
        CGEventRef e = CGEventCreateMouseEvent(NULL, (CGEventType)t, p, kCGMouseButtonLeft);
        CGEventPost(kCGHIDEventTap, e); CFRelease(e); usleep(80000);
    }
}
X
clang -framework AppKit -o /tmp/press /tmp/press.m
/tmp/press 0.86 0.203; sleep 2; /tmp/press 0.861 0.293; /tmp/press 0.914 0.293 # the switch on macOS 26, and on 27
sleep 2; echo "asked:"; cat /tmp/asked || true
state '{"phase": "installing", "newer": true, "line": "Compiling reims-vgpu v0.1.0", "changes": ["Try a mouse lock after a tap of Shift, for Roblox'"'"'s Shift Lock"]}'
picture 3-installing
state '{"restart": "pc", "linux_step": true}'
picture 4-restart
kill $pc; sleep 1
picture 5-away
ps aux | grep -i legacyLoader | grep -v grep || true
log show --last 3m --predicate 'process CONTAINS[c] "legacyLoader" OR (process == "System Settings" AND messageType == error)' --style compact 2>/dev/null | tail -60 > "$out/log.txt" || true
