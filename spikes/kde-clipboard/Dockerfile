# syntax=docker/dockerfile:1
FROM ubuntu:26.04 AS toolchain
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      cargo rustc gcc libc6-dev pkg-config ca-certificates >/dev/null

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
