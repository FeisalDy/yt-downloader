"""Runs inside KWin: a focused window copies text while the watcher has no window."""
import os
import queue
import subprocess
import sys
import threading
import time

from PyQt6.QtDBus import QDBusConnection, QDBusInterface
from PyQt6.QtWidgets import QApplication, QLineEdit

BIN = "/spike/target/release"
app = QApplication(sys.argv)
window = QLineEdit()  # the watcher itself never opens a window
window.resize(800, 60)
window.show()
failures = 0


def pump(until, timeout=5.0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        app.processEvents()
        if until():
            return True
        time.sleep(0.01)
    return False


def check(name, ok, detail=""):
    global failures
    failures += not ok
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}".rstrip(), flush=True)


def copy(text):
    changes = []
    clipboard = app.clipboard()
    clipboard.dataChanged.connect(lambda: changes.append(1))
    window.setText(text)
    window.selectAll()
    app.processEvents()
    keys = subprocess.run([f"{BIN}/examples/ctrl_c"], capture_output=True, text=True, timeout=10)
    ok = pump(lambda: changes and clipboard.text() == text)
    clipboard.dataChanged.disconnect()
    if not ok or not window.isActiveWindow():
        check(f"copy {text!r}", False, f"focused={window.isActiveWindow()} {keys.stderr.strip()}")
        sys.exit(1)


def tray_property(name):
    properties = QDBusInterface(
        "org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties", QDBusConnection.sessionBus())
    reply = properties.call("Get", "org.kde.StatusNotifierWatcher", name).arguments()
    return reply[0] if reply else None


def in_plasma_tray():
    items = tray_property("RegisteredStatusNotifierItems") or []
    return tray_property("IsStatusNotifierHostRegistered") is True and any(
        f"StatusNotifierItem-{watcher.pid}-" in item for item in items)


def cpu_ticks(pid):
    fields = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


check("test window has focus", pump(window.isActiveWindow))
kded = subprocess.Popen(["kded6"], stderr=subprocess.DEVNULL)
lines = queue.Queue()


def start_watcher():
    process = subprocess.Popen([f"{BIN}/kde-clipboard-spike"], stdout=subprocess.PIPE, text=True)
    threading.Thread(target=lambda: [lines.put(l.strip()) for l in process.stdout], daemon=True).start()
    return process


def expect(name, line):
    pump(lambda: not lines.empty())
    got = "nothing" if lines.empty() else lines.get()
    check(name, got == line, f"got {got}")


watcher = start_watcher()
expect("watcher starts with an empty clipboard", "READY")
copy("https://youtu.be/FIRSTCOPY01")
expect("first link ever copied is detected", "VIDEO FIRSTCOPY01")
watcher.terminate()
watcher.wait()

copy("https://youtu.be/BEFORESTART")
watcher = start_watcher()
expect("watcher starts with a link already copied", "READY")

copy("https://www.youtube.com/watch?v=AAAAAAAAAAA")
expect("link copied before start is ignored, new link detected", "VIDEO AAAAAAAAAAA")
for text in ("just some text", "https://www.youtube.com/playlist?list=PL123",
             "https://www.youtube.com/@channel", "see https://youtu.be/XXXXXXXXXXX"):
    copy(text)
copy("https://youtu.be/BBBBBBBBBBB?si=share")
expect("other text is ignored, share link detected", "VIDEO BBBBBBBBBBB")
copy("https://youtu.be/BBBBBBBBBBB?si=share")
expect("same link copied again is detected", "VIDEO BBBBBBBBBBB")
copy("https://www.youtube.com/watch?v=CCCCCCCCCCC&list=PL123")
expect("video link with playlist detected", "VIDEO CCCCCCCCCCC")

shell = subprocess.Popen(["plasmashell"], env=os.environ | {"QT_QUICK_BACKEND": "software"},
                         stdout=subprocess.DEVNULL, stderr=open("/tmp/plasmashell.log", "w"))
check("icon joins the Plasma tray that started after us", pump(in_plasma_tray, 20))
pump(window.isActiveWindow)
copy("https://www.youtube.com/shorts/DDDDDDDDDDD")
expect("short detected with the full Plasma desktop running", "VIDEO DDDDDDDDDDD")
check("test window kept focus throughout", window.isActiveWindow())
check("no unexpected detections", lines.empty())

before = cpu_ticks(watcher.pid)
pump(lambda: False, 10)
used = (cpu_ticks(watcher.pid) - before) * 1000 // os.sysconf("SC_CLK_TCK")
rss = next(l for l in open(f"/proc/{watcher.pid}/status") if l.startswith("VmRSS")).split()[1]
print(f"INFO  idle for 10 s: {used} ms CPU, {int(rss) / 1024:.1f} MB memory", flush=True)

watcher.terminate()
shell.terminate()
kded.terminate()
print(f"RESULT {'FAILED' if failures else 'PASSED'} ({failures} failures)", flush=True)
