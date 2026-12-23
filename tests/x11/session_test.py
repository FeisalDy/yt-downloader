"""Runs on an X server of its own, with neither a window manager nor a tray: a focused window copies text."""
import ctypes
import os
import subprocess
import sys
import time
from pathlib import Path

from PyQt6.QtWidgets import QApplication, QLineEdit

BIN = "/app/target/release"
FOLDER = Path.home() / "Downloads/YT Downloader"
app = QApplication(sys.argv)
window = QLineEdit()
window.setMaxLength(10_000_000)
window.show()
failures = 0

x11 = ctypes.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
display = ctypes.c_void_p(x11.XOpenDisplay(None))
x11.XDefaultRootWindow.restype = ctypes.c_ulong
xtest = ctypes.CDLL("libXtst.so.6")
LEFT_CTRL, C = 37, 54
# a window can close while it is asked for its name
ignore_errors = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)(lambda *_: 0)
x11.XSetErrorHandler(ignore_errors)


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
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {'' if ok else detail}".rstrip(), flush=True)


def windows():
    """How many windows the app shows."""
    root, parent, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
    children = ctypes.POINTER(ctypes.c_ulong)()
    x11.XQueryTree(display, ctypes.c_ulong(x11.XDefaultRootWindow(display)), ctypes.byref(root),
                   ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
    names = []
    for child in children[:count.value]:
        name = ctypes.c_char_p()
        if x11.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name)):
            names.append(name.value)
    return names.count(b"YT Downloader")


def copy(text):
    """Presses Ctrl+C in the test window."""
    window.setText(text)
    window.selectAll()
    x11.XSetInputFocus(display, ctypes.c_ulong(int(window.winId())), 1, ctypes.c_ulong(0))
    x11.XSync(display, 0)
    pump(window.isActiveWindow)
    for key, pressed in ((LEFT_CTRL, 1), (C, 1), (C, 0), (LEFT_CTRL, 0)):
        xtest.XTestFakeKeyEvent(display, key, pressed, ctypes.c_ulong(0))
    x11.XSync(display, 0)
    if not pump(lambda: app.clipboard().ownsClipboard() and app.clipboard().text() == text):
        check(f"copy {text[:50]!r}", False, f"focused={window.isActiveWindow()}")
        sys.exit(1)


def copy_elsewhere(text, *how):
    process = subprocess.Popen([sys.executable, "/app/tests/x11/copy.py", text, *how],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    process.stdout.readline()
    return process


def put_back(manager):
    manager.stdin.write("\n")
    manager.stdin.flush()
    check("a clipboard manager puts the text back", manager.stdout.readline() == "copied\n")


expected = []


def expect_saved(name, *new):
    expected.extend(f"{video_id} [1080p].mp4" for video_id in new)
    pump(lambda: saved() == sorted(expected))
    pump(lambda: False, 0.5)
    check(name, saved() == sorted(expected), saved())


def saved():
    return sorted(p.name for p in FOLDER.glob("*.mp4"))


def start():
    process = subprocess.Popen([f"{BIN}/yt-downloader"],
                               env=os.environ | {"PATH": f"/app/tests/kde/bin:{os.environ['PATH']}"})
    pump(lambda: False, 1.5)
    return process


early_manager = copy_elsewhere("https://youtu.be/BEFORESTART", "later")
early = copy_elsewhere("https://youtu.be/BEFORESTART")
downloader = start()
check("the app runs without a tray", downloader.poll() is None)
early.kill()
put_back(early_manager)
expect_saved("link from before the start is not a new copy when put back")
copy("https://youtu.be/AAAAAAAAAAA")
expect_saved("link copied before start is ignored, new link is saved", "AAAAAAAAAAA")
copy("just some text")
copy("x" * 1_000_000)
copy("https://www.youtube.com/watch?v=BBBBBBBBBBB&list=PL123")
expect_saved("other and very long text is ignored, link with playlist is saved", "BBBBBBBBBBB")

frozen = copy_elsewhere("https://youtu.be/FROZENAPP01", "frozen")
copy("https://youtu.be/AFTERFROZEN")
expect_saved("Watching continues after an app froze", "AFTERFROZEN")
frozen.kill()

manager = copy_elsewhere("https://youtu.be/OTHERAPP001", "later")
other = copy_elsewhere("https://youtu.be/OTHERAPP001")
expect_saved("link copied in another app is saved", "OTHERAPP001")
other.kill()
(FOLDER / "OTHERAPP001 [1080p].mp4").unlink()
expected.remove("OTHERAPP001 [1080p].mp4")
put_back(manager)
expect_saved("text put back by a clipboard manager is not a new copy")
manager.kill()

copy("https://youtu.be/AGAINAGAIN1")
expect_saved("link is saved", "AGAINAGAIN1")
(FOLDER / "AGAINAGAIN1 [1080p].mp4").unlink()
copy("https://youtu.be/AGAINAGAIN1")
expect_saved("the same link copied again is noticed")

(FOLDER / "AGAINAGAIN1 [1080p].mp4").unlink()
other = copy_elsewhere("https://youtu.be/AGAINAGAIN1")
expect_saved("so is the same link copied in another app")
other.kill()

check("no window is shown at start", windows() == 0, windows())
second = subprocess.run([f"{BIN}/yt-downloader"], timeout=10)
check("starting the app again shows the window", pump(lambda: windows() == 1), windows())
check("the first copy of the app keeps running", downloader.poll() is None and second.returncode in (0, -15), second)
copy("https://youtu.be/WITHWINDOW1")
expect_saved("Watching continues with the window open", "WITHWINDOW1")
downloader.terminate()
print(f"RESULT {'FAILED' if failures else 'PASSED'} ({failures} failures)", flush=True)
