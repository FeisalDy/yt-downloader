#!/usr/bin/env bash
# puts the built app into target/deb/yt-downloader.deb, together with yt-dlp and Deno
# run by tests/run.sh in the engine image, which has both
set -euo pipefail
cd "$(dirname "$0")/.."

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
app=target/release/yt-downloader
own=$root/usr/lib/yt-downloader
doc=$root/usr/share/doc/yt-downloader

install -Dm755 -s "$app" "$own/yt-downloader"
# not stripped, because yt-dlp and Deno keep their code behind the end of the program
install -m755 /usr/local/bin/yt-dlp /usr/local/bin/deno "$own"
install -d "$root/usr/bin"
ln -s ../lib/yt-downloader/yt-downloader "$root/usr/bin/yt-downloader"
install -Dm644 packaging/yt-downloader.desktop -t "$root/usr/share/applications"
install -Dm644 packaging/yt-downloader.svg -t "$root/usr/share/icons/hicolor/scalable/apps"

yt_dlp=$("$own/yt-dlp" --version)
deno=$("$own/deno" --version | sed -n 's/^deno \([0-9.]*\).*/\1/p')
install -Dm644 /usr/local/share/licenses/* -t "$doc"
gzip -9n "$doc/yt-dlp-third-party.txt"
sed "s/@YT_DLP@/$yt_dlp/g; s/@DENO@/$deno/g" packaging/copyright > "$doc/copyright"
chmod 644 "$doc/copyright"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
glibc=$(objdump -T "$app" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)
# apart from the first two, the app loads these libraries only once it runs
install -d "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<END
Package: yt-downloader
Version: $version
Architecture: amd64
Maintainer: FeisalDy <FeisalDy@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= ${glibc#GLIBC_}), libgcc-s1, libwayland-client0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, ffmpeg, xdg-desktop-portal, xdg-utils
Section: video
Priority: optional
Homepage: https://github.com/FeisalDy/yt-downloader
Description: downloads the YouTube videos whose links you copy
 Sits in the system tray and downloads any YouTube video as soon as its link is
 copied, as an MP4 or as an M4A with only the audio.
END

mkdir -p target/deb
dpkg-deb --root-owner-group --build "$root" target/deb/yt-downloader.deb
