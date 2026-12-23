FROM ubuntu:26.04 AS toolchain
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      cargo rustc gcc libc6-dev pkg-config ca-certificates >/dev/null

FROM toolchain AS engine
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends ffmpeg unzip >/dev/null
ADD https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_linux /usr/local/bin/yt-dlp
ADD https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-unknown-linux-gnu.zip /tmp/deno.zip
RUN echo "57fb976d662123be366065e364f0f4a8924007c2988c7b1ca3b309201333cc7a  /usr/local/bin/yt-dlp" | sha256sum -c \
 && echo "8ce63c0f2940d01c56d01c24669876398f2308ace98791f0648e882e09cb2b63  /tmp/deno.zip" | sha256sum -c \
 && chmod 755 /usr/local/bin/yt-dlp && unzip -q /tmp/deno.zip -d /usr/local/bin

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
