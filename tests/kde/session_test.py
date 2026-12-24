"""Runs inside KWin: a focused window copies text while YT Downloader has no window."""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from PyQt6.QtDBus import QDBusConnection, QDBusInterface
from PyQt6.QtWidgets import QApplication, QLineEdit

BIN = "/app/target/release"
STAND_IN = "/app/tests/kde/bin"
STAND_IN_DESKTOP = "/app/tests/bin"
FOLDER = Path.home() / "Downloads/YT Downloader"
app = QApplication(sys.argv)
window = QLineEdit()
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
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {'' if ok else detail}".rstrip(), flush=True)


def press_ctrl_c():
    return subprocess.run([f"{BIN}/examples/ctrl_c"], capture_output=True, text=True, timeout=10)


def copy(text):
    changes = []
    clipboard = app.clipboard()
    clipboard.dataChanged.connect(lambda: changes.append(1))
    window.setText(text)
    window.selectAll()
    app.processEvents()
    keys = press_ctrl_c()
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


def tray_item():
    items = tray_property("RegisteredStatusNotifierItems") or []
    return next((i.split("/")[0] for i in items if f"StatusNotifierItem-{downloader.pid}-" in i), None)


def menu(method, *args, options=()):
    out = subprocess.run(
        ["busctl", "--user", "--json=short", *options, "--", "call", tray_item(), "/MenuBar", "com.canonical.dbusmenu",
         method, *args], capture_output=True, text=True, timeout=10)
    if out.returncode:
        sys.exit(f"{method}: {out.stderr}")
    return json.loads(out.stdout or "{}").get("data")


def menu_items():
    """Every (id, label) in the tray menu, including submenus."""
    def flatten(entries):
        for entry in entries:
            item, properties, children = entry["data"]
            yield item, properties.get("label", {}).get("data")
            yield from flatten(children)
    _, (_, _, entries) = menu("GetLayout", "iias", "0", "-1", "0")
    return list(flatten(entries))


def offers(*labels):
    return pump(lambda: [label for _, label in menu_items()] == list(labels))


def click(label):
    entries = menu_items()
    ids = [i for i, l in entries if l == label]
    check(f"tray menu has {label}", len(ids) == 1, entries)
    menu("Event", "isvu", str(ids[0]), "clicked", "s", "", "0", options=["--expect-reply=no"])


def windows():
    """The app's windows as KWin lists them for the desktop search."""
    out = subprocess.run(["busctl", "--user", "--json=short", "call", "org.kde.KWin", "/WindowsRunner",
                          "org.kde.krunner1", "Match", "s", "YT Downloader"],
                         capture_output=True, text=True, timeout=10)
    return [m for m in json.loads(out.stdout)["data"][0] if m[1] == "YT Downloader"] if out.stdout else []


def in_kwin(javascript):
    script = Path("/tmp/window.js")
    script.write_text(javascript)
    for method, *args in (("loadScript", "s", str(script)), ("start",), ("unloadScript", "s", str(script))):
        subprocess.run(["busctl", "--user", "call", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting",
                        method, *args], capture_output=True, timeout=10, check=True)


def close_window():
    in_kwin('workspace.windowList().filter(w => w.caption == "YT Downloader").forEach(w => w.closeWindow())')


def focus_test_window():
    in_kwin(f"workspace.windowList().filter(w => w.pid == {os.getpid()}).forEach(w => workspace.activeWindow = w)")
    check("test window gets focus back", pump(window.isActiveWindow))


def memory():
    status = Path(f"/proc/{downloader.pid}/smaps_rollup").read_text()
    sizes = {line.split()[0]: int(line.split()[1]) / 1024 for line in status.splitlines()[1:]}
    return f"PSS {sizes['Pss:']:.0f} MB, RSS {sizes['Rss:']:.0f} MB"


def start(before_tray_check=lambda: None):
    global downloader
    downloader = subprocess.Popen([f"{BIN}/yt-downloader"],
                                  env=os.environ | {"PATH": f"{STAND_IN}:{STAND_IN_DESKTOP}:{os.environ['PATH']}"})
    before_tray_check()
    check("tray icon appears", pump(tray_item, 20))


def saved():
    return sorted(p.name for p in FOLDER.glob("*")) if FOLDER.exists() else []


def expect_saved(name, *ids, timeout=5.0):
    expected = sorted(f"{i} [1080p].mp4" for i in ids)
    pump(lambda: saved() == expected, timeout)
    check(name, saved() == expected, f"got {saved()}")


def engine_processes():
    found = []
    for cmdline in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            command = cmdline.read_bytes().replace(b"\0", b" ").decode()
        except OSError:
            continue
        # not the one that keeps yt-dlp current
        if ("/yt-dlp " in command and "watch?v=" in command) or command.startswith("sleep 1000"):
            found.append(command)
    return found


def bus_messages():
    messages = []
    for line in BUS_LOG.read_text().splitlines():
        try:
            messages.append(json.loads(line))
        except json.JSONDecodeError:
            pass  # still being written
    return messages


def closed_by_app(number):
    return any(m.get("member") == "NotificationClosed" and m["payload"]["data"] == [number, 3] for m in bus_messages())


def notification(title, text):
    """The number Plasma gave to a notification of the app, and the ids of its buttons by label."""
    messages = bus_messages()
    for call in messages:
        if call.get("member") != "Notify" or call["type"] != "method_call":
            continue
        name, _, _, summary, body, actions, *_ = call["payload"]["data"]
        if (name, summary, body) != ("YT Downloader", title, text):
            continue
        for reply in messages:
            if reply["type"] == "method_return" and (reply["destination"], reply["reply_cookie"]) == (
                    call["sender"], call["cookie"]):
                return reply["payload"]["data"][0], dict(zip(actions[1::2], actions[::2]))
    return None


def expect_notification(title, text, *buttons):
    pump(lambda: notification(title, text))
    number, found = notification(title, text) or (None, {})
    check(f"notification: {title}, {text}", number and list(found) == list(buttons), (number, found))
    return number, found


def press(shown, button):
    """Has Plasma report the button as pressed, the way its own popups do."""
    number, buttons = shown
    out = subprocess.run(["busctl", "--user", "call", "org.freedesktop.Notifications", "/org/freedesktop/Notifications",
                          "org.kde.NotificationManager", "InvokeAction", "us", str(number), buttons.get(button, "")],
                         capture_output=True, text=True, timeout=10)
    check(f"Plasma accepts pressing {button}", out.returncode == 0, out.stderr)


def start_tray_service_late():
    global kded
    pump(lambda: False, 1.5)
    kded = subprocess.Popen(["kded6"], stderr=subprocess.DEVNULL)


check("test window has focus", pump(window.isActiveWindow))
no_wayland = subprocess.run([f"{BIN}/yt-downloader"], capture_output=True, text=True, timeout=10,
                            env={k: v for k, v in os.environ.items() if not k.startswith("WAYLAND_")})
check("without a Wayland session the app says it needs one",
      no_wayland.stderr == "YT Downloader needs a Wayland session\n", no_wayland)
start(start_tray_service_late)
copy("https://youtu.be/FIRSTCOPY01")
expect_saved("first link copied into an empty clipboard is saved", "FIRSTCOPY01")
check("yt-dlp is updated in the data folder", pump(
    (Path.home() / ".local/share/yt-downloader/yt-dlp/2026.12.24/yt-dlp").exists))
click("Quit")
check("Quit ends the app", pump(lambda: downloader.poll() is not None))

copy("https://youtu.be/BEFORESTART")
start()
copy("https://www.youtube.com/watch?v=AAAAAAAAAAA")
expect_saved("link copied before start is ignored, new link is saved", "FIRSTCOPY01", "AAAAAAAAAAA")
for text in ("just some text", "https://www.youtube.com/playlist?list=PL123",
             "https://www.youtube.com/@channel", "see https://youtu.be/XXXXXXXXXXX"):
    copy(text)
copy("https://www.youtube.com/watch?v=BBBBBBBBBBB&list=PL123")
expect_saved("other text is ignored, link with playlist is saved", "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB")

frozen = subprocess.Popen([sys.executable, "/app/tests/kde/frozen_app.py"])
pump(lambda: not window.isActiveWindow())
press_ctrl_c()
check("another app freezes while handing over its text", pump(
    lambda: Path(f"/proc/{frozen.pid}/stat").read_text().rsplit(") ", 1)[1][0] == "T"))
check("test window has focus again", pump(window.isActiveWindow))
copy("https://youtu.be/AFTERFROZEN")
expect_saved("Watching continues after an app froze",
             "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB", "AFTERFROZEN")
frozen.kill()

check("no window is shown at start", not windows(), windows())
print(f"INFO  memory before the window was ever open: {memory()}", flush=True)
click("Open")
check("Open in the tray menu shows the window", pump(lambda: len(windows()) == 1), windows())
check("the window comes to the front", pump(lambda: not window.isActiveWindow()))
pump(lambda: False, 1)
print(f"INFO  memory with the window open: {memory()}", flush=True)
focus_test_window()
second = subprocess.run([f"{BIN}/yt-downloader"], timeout=10)
check("a second start brings the window to the front", pump(lambda: not window.isActiveWindow()))
check("a second start shows no second window", pump(lambda: len(windows()) == 1), windows())
check("a second start ends by itself", second.returncode in (0, -15) and downloader.poll() is None, second.returncode)
close_window()
check("the window closes", pump(lambda: not windows()), windows())
check("closing the window keeps the app running", downloader.poll() is None)
pump(lambda: False, 2)
print(f"INFO  memory with the window closed again: {memory()}", flush=True)
focus_test_window()
copy("https://youtu.be/AFTERCLOSED")
expect_saved("Watching continues after the window is closed",
             "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB", "AFTERFROZEN", "AFTERCLOSED")

WATCHING_MENU = ("Open", "Pause", "15 minutes", "1 hour", "Until resumed", "Quit")
PAUSED_MENU = ("Open", "Resume", "Quit")
before = saved()
check("the tray menu offers to pause", offers(*WATCHING_MENU), menu_items())
for length, video_id in (("15 minutes", "PAUSED15MIN"), ("1 hour", "PAUSED1HOUR"),
                         ("Until resumed", "PAUSEDUNTIL")):
    click(length)
    check(f"the tray menu offers Resume after pausing: {length}", offers(*PAUSED_MENU), menu_items())
    copy(f"https://youtu.be/{video_id}")
    pump(lambda: False, 1)
    check("link copied while Paused is ignored", saved() == before, saved())
    if length != "Until resumed":
        click("Resume")
        check("the tray menu offers to pause again", offers(*WATCHING_MENU), menu_items())
click("Quit")
check("Quit ends the app while Paused", pump(lambda: downloader.poll() is not None))
start()
check("the pause until resumed survives a restart", offers(*PAUSED_MENU), menu_items())
copy("https://youtu.be/PAUSEDAGAIN")
# the app knows about the copy by then, but cannot read the text while this process sleeps
time.sleep(0.2)
click("Resume")
check("the tray menu offers to pause after resuming", offers(*WATCHING_MENU), menu_items())
pump(lambda: False, 1)
check("link copied while Paused is ignored after resuming", saved() == before, saved())

shell_started = time.monotonic()
shell = subprocess.Popen(["plasmashell"], env=os.environ | {"QT_QUICK_BACKEND": "software"},
                         stdout=subprocess.DEVNULL, stderr=open("/tmp/plasmashell.log", "w"))
check("icon joins the Plasma tray that started after us",
      pump(lambda: tray_property("IsStatusNotifierHostRegistered") is True and tray_item(), 20))
pump(window.isActiveWindow)
copy("https://www.youtube.com/shorts/DDDDDDDDDDD")
expect_saved("short is saved with the full Plasma desktop running",
             "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB", "AFTERFROZEN", "AFTERCLOSED", "DDDDDDDDDDD")

check("Klipper is running", pump(
    lambda: QDBusConnection.sessionBus().interface().isServiceRegistered("org.kde.klipper").value(), 40))
print(f"INFO  Klipper after {time.monotonic() - shell_started:.0f} s", flush=True)
link = "https://youtu.be/WITHKLIPPER"
copy(link)
expect_saved("link is saved with Klipper running", "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB",
             "AFTERFROZEN", "AFTERCLOSED", "DDDDDDDDDDD", "WITHKLIPPER")
before = saved()
# klipper reads from this process, so give it time without blocking on a call to it
pump(lambda: False, 2)
app.clipboard().clear()
pump(lambda: False, 2)
check("Klipper puts the text back when its owner is gone", app.clipboard().text() == link, app.clipboard().text())
check("text put back by Klipper is not a new copy", saved() == before, saved())
check("test window kept focus throughout", window.isActiveWindow())

check("engine is not running while idle", not engine_processes(), engine_processes())
copy("https://youtu.be/SLOWSLOWSLO")
check("engine runs during a Download", pump(lambda: len(engine_processes()) == 2), engine_processes())
copy("https://youtu.be/FLAKYFLAKYF")
pump(lambda: False, 1)
check("a second Download waits for the first", len(engine_processes()) == 2, engine_processes())
click("Quit")
check("Quit ends the app during a Download", pump(lambda: downloader.poll() is not None))
check("Quit stops the engine and its children", pump(lambda: not engine_processes()), engine_processes())
check("Quit keeps the partial file", (FOLDER / ".partial/SLOWSLOWSLO/SLOWSLOWSLO.part").exists(), saved())
start()
expect_saved("unfinished Downloads continue after a restart, and one that fails at first is retried",
             "FIRSTCOPY01", "AAAAAAAAAAA", "BBBBBBBBBBB", "AFTERFROZEN", "AFTERCLOSED", "DDDDDDDDDDD",
             "WITHKLIPPER", "SLOWSLOWSLO", "FLAKYFLAKYF", timeout=15)

BUS_LOG = Path("/tmp/notifications.log")
monitor = subprocess.Popen(["busctl", "--user", "--json=short", "monitor", "org.freedesktop.Notifications"],
                           stdout=BUS_LOG.open("w"), stderr=subprocess.DEVNULL)
pump(lambda: False, 1)
check("no window is open while notifications are tested", not windows(), windows())
before = saved()
copy("https://youtu.be/SLOWCANCEL1")
started = expect_notification("Video SLOWCANCEL1", "Download started", "Cancel", "Pause 1 hour")
check("the Download runs until cancelled", (FOLDER / ".partial/SLOWCANCEL1/SLOWCANCEL1.part").exists())
press(started, "Cancel")
check("Cancel in the notification stops the engine", pump(lambda: not engine_processes()), engine_processes())
check("Cancel in the notification removes the partial file", pump(lambda: saved() == before), saved())

copy("https://youtu.be/BRIEFPAUSED")
started = expect_notification("Video BRIEFPAUSED", "Download started", "Cancel", "Pause 1 hour")
press(started, "Pause 1 hour")
check("Pause 1 hour in the notification pauses Watching", offers(*PAUSED_MENU), menu_items())
check("the Download goes on while Paused", engine_processes() and "BRIEFPAUSED [1080p].mp4" not in saved(), saved())
copy("https://youtu.be/PAUSEDBYBTN")
finished = expect_notification("Video BRIEFPAUSED", "Download finished", "Open folder")
press(finished, "Open folder")
check("Open folder in the notification opens the folder",
      pump((FOLDER.parent / f"{FOLDER.name}.opened").exists))
check("only the Download from before the pause is saved",
      saved() == sorted([*before, "BRIEFPAUSED [1080p].mp4"]), saved())
click("Resume")
check("the tray menu offers to pause after the notification paused", offers(*WATCHING_MENU), menu_items())
before = saved()
copy("https://youtu.be/BRIEFPAUSED")
expect_notification("Video BRIEFPAUSED", "Already downloaded")
check("a link copied again is not downloaded again", saved() == before, saved())

copy("https://youtu.be/PRIVATEVIDE")
expect_notification("youtu.be/PRIVATEVIDE", "Download failed: This video is private")

copy("https://youtu.be/SLOWATQUIT1")
number, _ = expect_notification("Video SLOWATQUIT1", "Download started", "Cancel", "Pause 1 hour")
click("Quit")
check("Quit ends the app while a notification is shown", pump(lambda: downloader.poll() is not None))
check("Quit closes the notification, whose buttons would do nothing", pump(lambda: closed_by_app(number)))

SETTINGS = Path.home() / ".local/share/yt-downloader/settings.json"
SETTINGS.write_text('{"downloads_at_once": 2, "quit_on_close": true}')
start()
check("the Download from before quitting is finished", pump(lambda: "SLOWATQUIT1 [1080p].mp4" in saved()), saved())
copy("https://youtu.be/SLOWBOTH001")
copy("https://youtu.be/SLOWBOTH002")
copy("https://youtu.be/SLOWBOTH003")
check("two Downloads run at once when set to", pump(lambda: len(engine_processes()) == 4), engine_processes())
pump(lambda: False, 0.5)
check("a third one waits", len(engine_processes()) == 4, engine_processes())
click("Open")
check("the window opens", pump(lambda: len(windows()) == 1), windows())
click("Open")
pump(lambda: False, 1)
check("opening it again does not quit", downloader.poll() is None and len(windows()) == 1, windows())
close_window()
check("closing the window quits when set to", pump(lambda: downloader.poll() is not None))
check("closing the window stops the engine", pump(lambda: not engine_processes()), engine_processes())

for outcome, uri, expected in ((0, "file:///tmp/My%20videos", 'Ok(Some("/tmp/My videos"))'), (1, "", "Ok(None)")):
    portal = subprocess.Popen([sys.executable, "/app/tests/kde/portal.py", str(outcome), uri],
                              stdout=subprocess.PIPE, text=True)
    portal.stdout.readline()
    chosen = subprocess.run([f"{BIN}/examples/choose_folder"], capture_output=True, text=True, timeout=10)
    check(f"the folder dialog answers {expected}", chosen.stdout.strip() == expected, chosen)
    portal.kill()
    asked = portal.stdout.read().strip()
    check("the dialog is asked for a folder", asked == r"Choose the download folder True b'/tmp\x00'", asked)

for process in (monitor, downloader, shell, kded):
    process.terminate()
print(f"RESULT {'FAILED' if failures else 'PASSED'} ({failures} failures)", flush=True)
