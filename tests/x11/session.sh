#!/bin/sh
# starts an X server and runs the test on it
Xwayland :5 -geometry 1280x720 2>/tmp/xwayland.log &
for _ in $(seq 100); do [ -S /tmp/.X11-unix/X5 ] && break; sleep 0.05; done
env -u WAYLAND_DISPLAY DISPLAY=:5 QT_QPA_PLATFORM=xcb python3 /app/tests/x11/session_test.py
kill $!
