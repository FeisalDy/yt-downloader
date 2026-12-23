#!/bin/sh
# starts GNOME Shell without a screen and runs the test in it; unsafe mode lets the test look inside
# the shell does not start without a system bus, but nothing on it is needed
export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
gnome-shell --headless --unsafe-mode --virtual-monitor 1280x720 --wayland-display wayland-test >/tmp/shell.log 2>&1 &
for _ in $(seq 200); do [ -S "$XDG_RUNTIME_DIR/wayland-test" ] && break; sleep 0.05; done
WAYLAND_DISPLAY=wayland-test QT_QPA_PLATFORM=wayland python3 /app/tests/gnome/session_test.py
kill $!
tail -n 15 /tmp/shell.log | sed "s/^/shell: /"
