#!/usr/bin/env bash
# builds the spike and tests it on a headless KDE Wayland session, all in docker
set -euo pipefail
cd "$(dirname "$0")"

docker build -q --target toolchain -t yt-spike-toolchain . >/dev/null
docker build -q --target kde -t yt-spike-kde . >/dev/null

docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/spike" -w /spike \
  -e CARGO_HOME=/spike/target/cargo-home yt-spike-toolchain \
  sh -c 'cargo build -q --release --bins --examples && cargo test -q --release --lib'

out=$(timeout 60 docker run --rm --init --cap-add SYS_NICE -v "$PWD:/spike:ro" yt-spike-kde bash -c '
  mkdir -p ~/.local/share/applications
  printf "[Desktop Entry]\nType=Application\nName=ctrl_c\nExec=/spike/target/release/examples/ctrl_c\nX-KDE-Wayland-Interfaces=org_kde_kwin_fake_input\n" \
    > ~/.local/share/applications/ctrl_c.desktop
  kwin_wayland --version
  KDE_FULL_SESSION=true KDE_SESSION_VERSION=6 XDG_MENU_PREFIX=plasma- KWIN_COMPOSE=Q QT_QPA_PLATFORM=wayland dbus-run-session -- sh -c "kbuildsycoca6 2>/dev/null; exec kwin_wayland --virtual --width 1280 --height 720 --no-lockscreen --exit-with-session \"python3 /spike/session_test.py\"" 2>/tmp/kwin.log
  tail -n 15 /tmp/kwin.log | sed "s/^/kwin: /"
') || true
echo "$out"
grep -q "^RESULT PASSED" <<<"$out"
