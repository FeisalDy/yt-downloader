"""Runs inside GNOME Shell, which has no tray and lets only the focused app read the clipboard."""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from PyQt6.QtWidgets import QApplication, QLineEdit

BIN = "/app/target/release"
FOLDER = Path.home() / "Downloads/YT Downloader"
failures = 0


def pump(until, timeout=5.0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        app.processEvents()
        if until():
            return True
        time.sleep(0.02)
    return False


def check(name, ok, detail=""):
    global failures
    failures += not ok
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {'' if ok else detail}".rstrip(), flush=True)


def shell(javascript):
    out = subprocess.run(["busctl", "--user", "--json=short", "call", "org.gnome.Shell", "/org/gnome/Shell",
                          "org.gnome.Shell", "Eval", "s", javascript], capture_output=True, text=True, timeout=10)
    if out.returncode:
        return None
    ok, result = json.loads(out.stdout)["data"]
    if not ok:
        sys.exit(f"{javascript}: {result}")
    return json.loads(result) if result else None


WINDOWS = "global.get_window_actors().map(a => a.meta_window)"


def windows():
    """The app's windows, and whether each has the focus."""
    return shell(f"{WINDOWS}.filter(w => w.title == 'YT Downloader').map(w => w.has_focus())")


def close_window():
    shell(f"{WINDOWS}.filter(w => w.title == 'YT Downloader').forEach(w => w.delete(0)); null")
    check("the window closes", pump(lambda: not windows()), windows())


def copy(text):
    """Presses Ctrl+C in the test window."""
    shell(f"{WINDOWS}.filter(w => w.get_pid() == {os.getpid()}).forEach(w => w.activate(0)); null")
    pump(window.isActiveWindow)
    window.setText(text)
    window.selectAll()
    app.processEvents()
    for key, pressed in (("Control_L", 1), ("c", 1), ("c", 0), ("Control_L", 0)):
        shell(f"global.keyboard.notify_keyval(0, imports.gi.Clutter.KEY_{key}, {pressed}); null")
    if not pump(lambda: app.clipboard().ownsClipboard() and app.clipboard().text() == text):
        check(f"copy {text!r}", False, f"focused={window.isActiveWindow()}")
        sys.exit(1)


def start_again():
    """Starts the app while it is running, and waits until its window has the focus."""
    subprocess.run([f"{BIN}/yt-downloader"], timeout=10)
    focused = pump(lambda: windows() == [True])
    check("starting the app again shows the window", focused, windows())


def saved():
    return sorted(p.name for p in FOLDER.glob("*.mp4"))


expected = []


def expect_saved(name, *new):
    expected.extend(f"{video_id} [1080p].mp4" for video_id in new)
    pump(lambda: new and saved() == sorted(expected))
    pump(lambda: False, 1)
    check(name, saved() == sorted(expected), saved())


end = time.monotonic() + 20
while shell("imports.ui.main.layoutManager._startingUp") is not False and time.monotonic() < end:
    time.sleep(0.1)
# without a keyboard no window gets the focus
shell("global.keyboard = imports.gi.Clutter.get_default_backend().get_default_seat()"
      ".create_virtual_device(imports.gi.Clutter.InputDeviceType.KEYBOARD_DEVICE);"
      "imports.ui.main.overview.hide(); null")
app = QApplication(sys.argv)
window = QLineEdit()
window.show()
check("test window has focus", pump(window.isActiveWindow))

downloader = subprocess.Popen([f"{BIN}/yt-downloader"],
                              env=os.environ | {"PATH": f"/app/tests/kde/bin:{os.environ['PATH']}"})
pump(lambda: False, 1.5)
check("the app runs without a tray", downloader.poll() is None)
check("no window is shown at start", windows() == [], windows())

copy("https://youtu.be/AAAAAAAAAAA")
expect_saved("a link is not noticed while no window is opened")
start_again()
expect_saved("opening the window downloads the link in the clipboard", "AAAAAAAAAAA")

copy("https://youtu.be/BBBBBBBBBBB")
start_again()
expect_saved("so does opening it while it is already open", "BBBBBBBBBBB")
close_window()
check("closing the window keeps the app running", downloader.poll() is None)

(FOLDER / "BBBBBBBBBBB [1080p].mp4").unlink()
expected.pop()
start_again()
expect_saved("a link that is still in the clipboard is not a new copy")
close_window()

copy("just some text")
start_again()
expect_saved("other text is ignored")
close_window()
downloader.terminate()
print(f"RESULT {'FAILED' if failures else 'PASSED'} ({failures} failures)", flush=True)
