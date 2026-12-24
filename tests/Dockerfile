FROM ubuntu:26.04 AS toolchain
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      cargo rustc gcc libc6-dev pkg-config ca-certificates >/dev/null

FROM toolchain AS engine
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends ffmpeg unzip >/dev/null
ARG YT_DLP=2026.12.12
ARG DENO=2.9.10
# the one that this Deno contains, as "deno --version" prints it
ARG V8=15.8.62.23
ADD https://github.com/yt-dlp/yt-dlp/releases/download/$YT_DLP/yt-dlp_linux /usr/local/bin/yt-dlp
ADD https://github.com/denoland/deno/releases/download/v$DENO/deno-x86_64-unknown-linux-gnu.zip /tmp/deno.zip
ADD https://raw.githubusercontent.com/yt-dlp/yt-dlp/$YT_DLP/THIRD_PARTY_LICENSES.txt /usr/local/share/licenses/yt-dlp-third-party.txt
ADD https://raw.githubusercontent.com/denoland/deno/v$DENO/LICENSE.md /usr/local/share/licenses/deno.md
ADD https://raw.githubusercontent.com/v8/v8/$V8/LICENSE /usr/local/share/licenses/v8.txt
RUN echo "57fb976d662123be366065e364f0f4a8924007c2988c7b1ca3b309201333cc7a  /usr/local/bin/yt-dlp" | sha256sum -c \
 && echo "8ce63c0f2940d01c56d01c24669876398f2308ace98791f0648e882e09cb2b63  /tmp/deno.zip" | sha256sum -c \
 && echo "510233b06ab5222b087d3384ac82ee3f369fde9991fb71e08175d88b72383584  /usr/local/share/licenses/yt-dlp-third-party.txt" | sha256sum -c \
 && echo "f62497fffecc0852960c8d3e6934b9db86d16396e9b604072e923892cae3a588  /usr/local/share/licenses/deno.md" | sha256sum -c \
 && echo "6ab33af8774a0f396ee3aeeb761e3229057682d6f9fa7f572e390c2cb3a6e509  /usr/local/share/licenses/v8.txt" | sha256sum -c \
 && chmod 644 /usr/local/share/licenses/* \
 && chmod 755 /usr/local/bin/yt-dlp && unzip -q /tmp/deno.zip -d /usr/local/bin \
 && deno --version | grep -q "^v8 $V8-"

# only checks that the code for Windows compiles; GitHub builds and tests it
FROM ubuntu:26.04 AS windows
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      rustup gcc libc6-dev gcc-mingw-w64-x86-64-win32 ca-certificates >/dev/null
ENV RUSTUP_HOME=/opt/rustup
RUN rustup toolchain install 1.93.1 --profile minimal --target x86_64-pc-windows-gnu \
 && rustup default 1.93.1

FROM ubuntu:26.04 AS kde
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      kwin-wayland plasma-workspace dbus dbus-user-session python3-pyqt6 qt6-wayland fonts-dejavu-core >/dev/null
RUN useradd --create-home tester && install -d -m 700 -o tester /run/tester
ENV XDG_RUNTIME_DIR=/run/tester XDG_CURRENT_DESKTOP=KDE XDG_SESSION_TYPE=wayland LANG=C.UTF-8
USER root
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends plasma-desktop >/dev/null
USER tester
WORKDIR /home/tester

FROM ubuntu:26.04 AS gnome
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      gnome-shell dbus dbus-user-session python3-pyqt6 qt6-wayland fonts-dejavu-core >/dev/null
RUN useradd --create-home tester && install -d -m 700 -o tester /run/tester
ENV XDG_RUNTIME_DIR=/run/tester XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland LANG=C.UTF-8
USER tester
WORKDIR /home/tester

# still a clean Ubuntu: the packages that tests/deb needs are only downloaded, not installed
FROM ubuntu:26.04 AS clean
RUN rm /etc/apt/apt.conf.d/docker-clean && apt-get update -qq \
 && apt-get install -y -qq --download-only ffmpeg xdg-desktop-portal xdg-utils libwayland-client0 \
      libxkbcommon0 systemd desktop-file-utils librsvg2-bin fonts-dejavu-core dbus sway wl-clipboard >/dev/null
