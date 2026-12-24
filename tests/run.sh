#!/usr/bin/env bash
# builds the app and target/deb/yt-downloader.deb, and runs every test in docker: unit tests, the
# engine against YouTube, headless KDE and GNOME sessions, and the .deb on a clean Ubuntu
# the code for Windows is only compiled here; tests/windows has its tests, which GitHub runs
# usage: tests/run.sh [cargo|kde|gnome|deb|windows]    runs only that part
set -euo pipefail
cd "$(dirname "$0")/.."
[[ ${1:-cargo} =~ ^(cargo|kde|gnome|deb|windows)$ ]] || { echo "unknown part: $1" >&2; exit 2; }

tag=$(sha256sum tests/Dockerfile | cut -c1-12)
case ${1:-} in
  cargo) targets=(engine) ;;
  deb) targets=(engine clean) ;;
  kde) targets=(engine kde) ;;
  gnome) targets=(engine gnome) ;;
  windows) targets=(windows) ;;
  *) targets=(engine clean kde gnome windows) ;;
esac
for target in "${targets[@]}"; do
  docker image inspect "yt-downloader-$target:$tag" >/dev/null 2>&1 \
    || docker build -q --target "$target" -t "yt-downloader-$target:$tag" tests
done

in_docker() {
  docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/app" -w /app \
    -e HOME=/tmp -e PATH=/app/tests/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    -e CARGO_HOME=/app/target/cargo-home "yt-downloader-engine:$tag" "$@"
}

# runs a command in the image of a desktop, which has to print that the test passed
session() {
  local out
  out=$(timeout 120 docker run --rm --init --cap-add SYS_NICE -v "$PWD:/app:ro" "yt-downloader-$1:$tag" bash -c "$2") || true
  echo "$out"
  grep -q "^RESULT PASSED" <<<"$out"
}

kde_session() {
  session kde '
    mkdir -p ~/.local/share/applications
    printf "[Desktop Entry]\nType=Application\nName=ctrl_c\nExec=/app/target/release/examples/ctrl_c\nX-KDE-Wayland-Interfaces=org_kde_kwin_fake_input\n" \
      > ~/.local/share/applications/ctrl_c.desktop
    KDE_FULL_SESSION=true KDE_SESSION_VERSION=6 XDG_MENU_PREFIX=plasma- KWIN_COMPOSE=Q QT_QPA_PLATFORM=wayland dbus-run-session -- sh -c "kbuildsycoca6 2>/dev/null; exec kwin_wayland --virtual --width 1280 --height 720 --no-lockscreen --exit-with-session \"python3 /app/tests/kde/session_test.py\"" 2>/tmp/kwin.log
    tail -n 15 /tmp/kwin.log | sed "s/^/kwin: /"
  '
}

gnome_session() {
  session gnome 'dbus-run-session -- /app/tests/gnome/session.sh'
}

deb() {
  local out
  out=$(timeout 600 docker run --rm --init -e CI -v "$PWD:/app:ro" "yt-downloader-clean:$tag" /app/tests/deb/install_test.sh 2>&1) || true
  echo "$out"
  grep -q "^RESULT PASSED" <<<"$out"
}

# one after another, because they start too slowly for the tests when they share the processor
desktops() {
  local failed=0
  for desktop in kde gnome; do
    [[ ${1:-$desktop} != "$desktop" ]] || "${desktop}_session" || failed=1
  done
  return $failed
}

# next to the build for Linux, which takes longer
windows() {
  docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/app" -w /app -e HOME=/tmp \
    -e CARGO_HOME=/app/target/cargo-home "yt-downloader-windows:$tag" \
    cargo check -q --target-dir target/windows --target x86_64-pc-windows-gnu --lib --bins --tests --example stand_in_yt_dlp
}
if [[ ${1:-} == windows ]]; then windows; exit; fi
windows_pid=
[[ -n ${1:-} ]] || { windows & windows_pid=$!; }

in_docker cargo build -q --release --bins --examples --tests
# not next to the desktops either, because compressing takes every processor
[[ ${1:-deb} == deb ]] && in_docker packaging/build-deb.sh
# youtube refuses the machines of github
youtube=(--include-ignored)
[[ -z ${CI:-} ]] || youtube=()
pids=($windows_pid)
[[ ! ${1:-} =~ ^(cargo|deb)$ ]] && { desktops "$@" & pids+=($!); }
[[ ${1:-cargo} == cargo ]] && { in_docker cargo test -q --release --lib --test window --test yt_dlp --test engine -- "${youtube[@]}" & pids+=($!); }
[[ ${1:-deb} == deb ]] && { deb & pids+=($!); }
failed=0
for pid in "${pids[@]}"; do wait "$pid" || failed=1; done
exit $failed
