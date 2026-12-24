#!/usr/bin/env bash
# installs, upgrades, uses and uninstalls the package on a clean Ubuntu, as root in a container
set -uo pipefail
export DEBIAN_FRONTEND=noninteractive
deb=/app/target/deb/yt-downloader.deb
own=/usr/lib/yt-downloader
failures=0

check() {
  local name=$1 out
  shift
  if out=$("$@" 2>&1); then echo "PASS  $name"; else echo "FAIL  $name  $out"; failures=$((failures + 1)); fi
}
finish() {
  echo "RESULT $([[ $failures == 0 ]] && echo PASSED || echo FAILED) ($failures failures)"
  exit "$failures"
}
as_user() { runuser -u user -- env HOME=/home/user "$@"; }
eventually() { for _ in $(seq "$1"); do "${@:2}" && return; sleep 0.5; done; return 1; }

useradd --create-home user
dpkg-deb -R "$deb" /tmp/old
sed -i 's/^Version: .*/Version: 0.0.1/' /tmp/old/DEBIAN/control
dpkg-deb -Zzstd -z1 --build /tmp/old /tmp/old.deb >/dev/null
check "an older version installs with nothing else set up" apt-get install -y -qq --no-install-recommends /tmp/old.deb
[[ $failures == 0 ]] || finish

as_user mkdir -p /home/user/.local/share/yt-downloader "/home/user/Downloads/YT Downloader" /home/user/.config/autostart
as_user cp /usr/share/applications/yt-downloader.desktop /home/user/.config/autostart
data=/home/user/.local/share/yt-downloader
echo '{"notify_finished": false}' > $data/settings.json
echo '[{"video_id": "AAAAAAAAAAA", "title": "From before", "file": "/videos/old.mp4"}]' > $data/history.json
echo video > "/home/user/Downloads/YT Downloader/kept.mp4"
check "it upgrades" apt-get install -y -qq --no-install-recommends "$deb"
check "the new version is installed" bash -c '[[ $(dpkg-query -W -f "\${Version}" yt-downloader) == $(dpkg-deb -f '$deb' Version) ]]'

linked_libraries() { local out; out=$(ldd $own/yt-downloader) && ! grep "not found" <<<"$out"; }
check "every linked library is there" linked_libraries
for library in libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6 libxcb.so.1 libxkbcommon.so.0 \
  libxkbcommon-x11.so.0 libwayland-client.so.0; do
  check "$library is there" bash -c "ldconfig -p | grep -F '$library '"
done
check "yt-dlp runs" as_user $own/yt-dlp --version
check "Deno runs" as_user $own/deno --version
check "ffmpeg runs" as_user ffmpeg -version
for file in copyright deno.md v8.txt yt-dlp-third-party.txt.gz; do
  # the container leaves out documentation, so look into the package
  check "the package has $file" bash -c "dpkg-deb -c $deb | grep -F './usr/share/doc/yt-downloader/$file'"
done

# only now, so that nothing above works because of these
apt-get install -y -qq --no-install-recommends systemd desktop-file-utils librsvg2-bin fonts-dejavu-core \
  dbus xvfb xclip x11-utils >/dev/null 2>&1
check "the menu entry is valid" desktop-file-validate /usr/share/applications/yt-downloader.desktop
check "the menu entry is named YT Downloader" grep -qx "Name=YT Downloader" /usr/share/applications/yt-downloader.desktop
check "the icon can be drawn" rsvg-convert -w 128 /usr/share/icons/hicolor/scalable/apps/yt-downloader.svg -o /tmp/icon.png

# what KDE and GNOME use to start apps at login
login() {
  rm -rf /tmp/units
  install -d -o user /tmp/units
  as_user XDG_CONFIG_DIRS=/nonexistent XDG_CURRENT_DESKTOP=KDE \
    /usr/lib/systemd/user-generators/systemd-xdg-autostart-generator /tmp/units /tmp/units /tmp/units
}
started_at_login() { grep -rhs '^ExecStart=' /tmp/units | grep -F /usr/bin/yt-downloader; }
login
check "the desktop starts the app at login" started_at_login

as_user Xvfb :5 -screen 0 1280x720x24 >/dev/null 2>&1 &
eventually 20 test -S /tmp/.X11-unix/X5
in_session() { as_user DISPLAY=:5 XDG_SESSION_TYPE=x11 "$@"; }
# these must not be used instead of the ones in the package
mkdir /tmp/others
for program in yt-dlp deno; do
  printf '#!/bin/sh\ntouch /tmp/used-other-%s\nexit 1\n' $program > /tmp/others/$program
done
chmod 755 /tmp/others/*
in_session PATH="/tmp/others:$PATH" dbus-run-session -- /usr/bin/yt-downloader >/tmp/app.log 2>&1 &
running() { pgrep -u user -f '^/usr/bin/yt-downloader' >/dev/null; }
window() { in_session xwininfo -root -tree 2>/dev/null | grep -q '"YT Downloader"'; }
sleep 3
check "the app runs" running
check "it starts without a window" bash -c "! DISPLAY=:5 xwininfo -root -tree | grep '\"YT Downloader\"'"
in_session timeout 10 /usr/bin/yt-downloader
check "opening it again shows the window" eventually 20 window

printf https://youtu.be/jNQXAC9IVRw | in_session xclip -selection clipboard >/dev/null 2>&1
video() { compgen -G "/home/user/Downloads/YT Downloader/Me at the zoo*.mp4" >/dev/null; }
# youtube refuses the machines of github
if [[ -z ${CI:-} ]]; then
  check "a copied Video Link becomes an MP4" eventually 120 video
  video || { tail -n 20 /tmp/app.log; cat $data/*.json; }
fi
check "no other yt-dlp or Deno was used" bash -c '! ls /tmp/used-other-*'
in_history() { grep -q "$1" $data/history.json; }
check "the new Download is in the history" eventually 20 in_history jNQXAC9IVRw
check "upgrading keeps the history" in_history "From before"
check "upgrading keeps the settings" grep -q '"notify_finished": false' $data/settings.json

pkill -u user -f yt-downloader
check "it uninstalls" apt-get remove -y -qq yt-downloader
gone() { [[ ! -e $own && ! -e /usr/bin/yt-downloader && ! -e /usr/share/applications/yt-downloader.desktop ]]; }
check "uninstalling removes the app" gone
check "uninstalling keeps downloaded files" test -e "/home/user/Downloads/YT Downloader/kept.mp4"
check "uninstalling keeps the settings" test -e $data/settings.json
check "the desktop looks for apps to start again" login
check "the desktop no longer starts it at login" bash -c "! grep -rs yt-downloader /tmp/units"
finish
