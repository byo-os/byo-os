# What the packages and images for Ubuntu are made in. It has the same version as what it makes, so that programs are linked
# with the libraries that are there later.
ARG RELEASE=26.04
FROM ubuntu:${RELEASE}
ENV DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
# Certificates of a proxy, if there is one between here and the internet, see ../build.sh
COPY ca/ /usr/local/share/ca-certificates/
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && update-ca-certificates

# For building the programs
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential clang cmake git pkg-config rsync xz-utils python3 \
    libx11-dev libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev libfontconfig1-dev \
    wayland-protocols libgtk-3-dev libgtk-4-dev qt6-base-dev qt6-base-private-dev qt6-wayland-dev

# For making packages and images. GRUB for another processor than this one isn't there.
RUN apt-get update && apt-get install -y --no-install-recommends \
    dpkg-dev fakeroot mmdebstrap ubuntu-keyring squashfs-tools xorriso mtools dosfstools librsvg2-bin imagemagick \
    zstd cpio kmod grub-common \
    $(case $(dpkg --print-architecture) in \
        amd64) echo grub-pc-bin grub-efi-amd64-bin grub-efi-amd64-signed shim-signed ;; \
        arm64) echo grub-efi-arm64-bin grub-efi-arm64-signed shim-signed ;; \
      esac)

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/cache/cargo PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN curl -fsSL https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
COPY rust-toolchain.toml /tmp/rust/
RUN cd /tmp/rust && CARGO_HOME=/opt/cargo rustup toolchain install --profile minimal

# Components are tried out after they were downloaded, so what they are linked with has to be here.
RUN apt-get install -y --no-install-recommends libpulse0 libpipewire-0.3-0t64
