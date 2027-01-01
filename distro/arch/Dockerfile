# What the packages and images for Arch Linux are made in. There are no versions, so it is as new as the day it was made on:
# build.sh --clean has the next build begin anew.
FROM archlinux:latest
ENV LC_ALL=C.UTF-8
# Certificates of a proxy, if there is one between here and the internet, see ../build.sh
COPY ca/ /etc/ca-certificates/trust-source/anchors/
# Landlock doesn't work in all containers. What is downloaded is checked with signatures either way.
RUN trust extract-compat && sed -i 's/^\[options\]/[options]\nDisableSandbox/' /etc/pacman.conf
RUN pacman -Syu --noconfirm --needed base-devel clang cmake git rustup rsync python \
    libx11 alsa-lib systemd-libs wayland libxkbcommon fontconfig wayland-protocols gtk3 gtk4 qt6-base qt6-wayland qt5-base \
    arch-install-scripts squashfs-tools libisoburn mtools dosfstools grub librsvg imagemagick kmod cpio \
    libpulse libpipewire libatomic \
  && pacman -Scc --noconfirm && useradd --create-home build

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/cache/cargo
COPY rust-toolchain.toml /tmp/rust/
RUN cd /tmp/rust && CARGO_HOME=/opt/cargo rustup toolchain install --profile minimal
