#!/bin/sh
# Make the packages for Ubuntu, and a disc with them. build.sh runs this in the container of the Dockerfile next to it.
set -eu

DISTRO=$(cd "$(dirname "$0")/.." && pwd)
WORK=${WORK:-/work}
. "$DISTRO/lib/brand-of.sh"
. "$DISTRO/lib/steps.sh"
. "$DISTRO/ubuntu/packages.sh"
. /etc/os-release
codename=$VERSION_CODENAME
# os-release has these, too.
. "$DISTRO/lib/brand-of.sh"

# Not in the image: OpenSnitch asks about each connection, which is too much for most. whisper isn't a package here.
WITHOUT=${WITHOUT-"opensnitch whisper"}

case $architecture in
  amd64) mirror=http://archive.ubuntu.com/ubuntu security=http://security.ubuntu.com/ubuntu ;;
  *) mirror=http://ports.ubuntu.com/ubuntu-ports security=$mirror ;;
esac
mirror=${BYO_APT_MIRROR:-$mirror}

sources() {
  cat <<END
Types: deb
URIs: $1
Suites: $codename $codename-updates
Components: main universe restricted multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg

Types: deb
URIs: $2
Suites: $codename-security
Components: main universe restricted multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
END
}

# Run something in the new system, which has no services that run.
inside() { chroot "$root" env DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8 HOME=/root "$@"; }

unmount() {
  for place in run/packages var/cache/apt/archives dev/pts dev proc sys; do
    if mountpoint -q "$root/$place"; then umount -l "$root/$place"; fi
  done
}

make_root() {
  say "Installing Ubuntu $codename"
  root=$WORK/root
  unmount
  rm -rf "${root:?}"
  sources "$mirror" "${BYO_APT_MIRROR:-$security}" >"$WORK/build.sources"
  mmdebstrap --variant=minbase --architectures="$architecture" --include=ca-certificates,systemd-sysv \
    "$codename" "$root" "$WORK/build.sources"
  trap unmount EXIT
  mount --bind /dev "$root/dev"
  mount --bind /dev/pts "$root/dev/pts"
  mount -t proc proc "$root/proc"
  mount -t sysfs sys "$root/sys"
  # Downloads are kept for the next time.
  mkdir -p /cache/apt/partial "$root/var/cache/apt/archives" "$root/run/packages"
  mount --bind /cache/apt "$root/var/cache/apt/archives"
  mount --bind "$WORK/repository" "$root/run/packages"

  rm -f "${root:?}/etc/apt/sources.list" "${root:?}/etc/apt/sources.list.d/"*
  cp "$WORK/build.sources" "$root/etc/apt/sources.list.d/ubuntu.sources"
  echo "deb [trusted=yes] file:/run/packages ./" >"$root/etc/apt/sources.list.d/packages.list"
  # Nothing starts in here.
  printf '#!/bin/sh\nexit 101\n' >"$root/usr/sbin/policy-rc.d"
  chmod +x "$root/usr/sbin/policy-rc.d"
  cp /etc/resolv.conf "$root/etc/resolv.conf"
  inside apt-get update

  # What is only recommended is named here, and not that of everything else, which would be a lot more.
  wanted=$({
    names "$DISTRO/ubuntu/hardware.list" needed
    names "$DISTRO/ubuntu/desktop.list" recommended
    cat "$WORK/optional.list"
    case $architecture in
      # Both boot loaders, so that the disk starts in old computers, too
      amd64) echo grub-efi-amd64 grub-efi-amd64-signed shim-signed grub-pc-bin ;;
      arm64) echo grub-efi-arm64 grub-efi-arm64-signed shim-signed ;;
    esac
    echo os-prober byo-os-desktop byo-os-branding byo-os-components byo-os-live
  } | tr '\n' ' ')
  # shellcheck disable=SC2086
  inside apt-get install --yes --no-install-recommends $wanted
  # They go away with what recommends them. The kernel and the boot loader stay.
  # shellcheck disable=SC2046
  inside apt-mark auto byo-os byo-os-data $(names "$DISTRO/ubuntu/desktop.list" recommended) $(cat "$WORK/optional.list") >/dev/null

  # Until someone chooses a language, as in the installer
  sed -i 's/^# *\(en_US.UTF-8 UTF-8\)/\1/' "$root/etc/locale.gen"
  inside locale-gen
  inside update-locale LANG=en_US.UTF-8

  # What is different in each computer, or only for making it
  rm -f "${root:?}/usr/sbin/policy-rc.d" "${root:?}/etc/apt/sources.list.d/packages.list" "${root:?}/etc/ssh/"ssh_host_* \
    "${root:?}/var/lib/systemd/random-seed" "${root:?}/var/lib/dbus/machine-id" "${root:?}/etc/hostname"
  : >"$root/etc/machine-id"
  sources "${mirror%/}" "$security" >"$root/etc/apt/sources.list.d/ubuntu.sources"
  if [ -n "$APT_REPOSITORY" ]; then
    install -Dm644 "$DISTRO/ubuntu/repository.asc" "$root/etc/apt/keyrings/$ID.asc"
    echo "deb [signed-by=/etc/apt/keyrings/$ID.asc] $APT_REPOSITORY" >"$root/etc/apt/sources.list.d/$ID.list"
  fi
  rm -rf "${root:?}/var/lib/apt/lists/"* "${root:?}/var/log/"*.log "${root:?}/var/log/apt" "${root:?}/var/cache/debconf/"*-old "${root:?}/root/.cache"
  ln -sf ../run/systemd/resolve/stub-resolv.conf "$root/etc/resolv.conf"
  unmount
}

make_disc() {
  disc=$WORK/disc
  rm -rf "${disc:?}"
  mkdir -p "$disc/boot"
  cp "$(find "$root/boot" -name 'vmlinuz-*' | sort -V | tail -n 1)" "$disc/boot/vmlinuz"
  cp "$(find "$root/boot" -name 'initrd.img-*' | sort -V | tail -n 1)" "$disc/boot/initrd"
  # An installed system makes its own, and this one is large.
  rm -f "${root:?}/boot/"initrd.img*
  squash "$root" "$disc"
  file=/out/$ID-$VERSION-ubuntu-$architecture.iso
  image "$disc" "$file"
}

# As a whole, so that it doesn't matter if this file changes while it runs
main() {
  copy_source
  compile
  stage
  bundle
  say "Making the boot screen"
  rm -rf "${WORK:?}/brand"
  "$DISTRO/lib/brand.sh" "$WORK/brand" /etc/os-release
  make_packages
  mkdir -p /out/packages-ubuntu
  rm -f /out/packages-ubuntu/*"_$architecture.deb" /out/packages-ubuntu/*_all.deb
  cp "$WORK/repository/"*.deb /out/packages-ubuntu/
  if [ "${ONLY:-}" != packages ]; then
    make_root
    make_disc
    say "Done: distro/out/$(basename "$file"), $(du -h "$file" | cut -f1)"
  fi
  [ -z "${OWNER:-}" ] || chown -R "$OWNER" /out
  exit 0
}
main
