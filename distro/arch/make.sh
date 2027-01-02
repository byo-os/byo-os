#!/bin/bash
# Make the packages for Arch Linux, and a disc with them. build.sh runs this in the container of the Dockerfile next to it.
set -eu

DISTRO=$(cd "$(dirname "$0")/.." && pwd)
WORK=${WORK:-/work}
root=${WORK:?}/root
. "$DISTRO/lib/brand-of.sh"
. "$DISTRO/lib/steps.sh"

WITHOUT=${WITHOUT-"opensnitch whisper"}
package_version=$VERSION.$(date -u +%Y%m%d%H%M)

make_packages() {
  say "Making packages"
  rm -rf "${WORK:?}/packages" "${WORK:?}/repository"
  mkdir -p "$WORK/packages" "$WORK/repository"
  cd "$WORK/packages"
  names "$DISTRO/arch/desktop.list" needed | sort -u >needed
  # shellcheck disable=SC2086
  { names "$DISTRO/arch/desktop.list" recommended; "$WORK/stage/usr/bin/byo-components" --packages pacman $WITHOUT; } | sort -u >optional
  for name in PKGBUILD desktop.install branding.install; do
    sed -e "s|@NAME@|$NAME|g" -e "s|@ID@|$ID|g" -e "s|@VERSION@|$package_version|g" -e "s|@URL@|$HOME_URL|g" \
      "$DISTRO/arch/$name" >"$name"
  done
  chown -R build "$WORK/packages" "$WORK/repository"
  # It only copies, so it needs nothing of what the programs need.
  runuser -u build -- env PKGDEST="$WORK/repository" STAGE="$WORK/stage" BRAND="$WORK/brand" PARTS="$WORK/components/byo" DISTRO="$DISTRO" \
    PKGEXT=.pkg.tar.zst makepkg --force --nodeps --noconfirm
  repo-add -q "$WORK/repository/byo-os.db.tar.gz" "$WORK/repository/"*.pkg.tar.zst
}

make_root() {
  say "Installing Arch Linux"
  for place in proc sys dev; do
    if mountpoint -q "$root/$place"; then umount -R "$root/$place"; fi
  done
  rm -rf "${root:?}"
  mkdir -p "$root" /cache/pacman
  # Containers leave out manuals, translations and the settings of pacman, which a whole system needs.
  # Ours are made right here, so they have no signature.
  { sed '/^NoExtract/d' /etc/pacman.conf; printf '\n[byo-os]\nSigLevel = Optional TrustAll\nServer = file://%s\n' "$WORK/repository"; } >"$WORK/pacman.conf"
  wanted=$(names "$DISTRO/arch/hardware.list" needed; cat "$WORK/packages/optional"; echo byo-os-desktop byo-os-branding byo-os-components byo-os-live)
  # shellcheck disable=SC2086
  pacstrap -C "$WORK/pacman.conf" -c -M "$root" $wanted
  # They go away with what recommends them.
  # shellcheck disable=SC2046
  arch-chroot "$root" pacman -D --asdeps byo-os $(cat "$WORK/packages/optional") >/dev/null
  grep -h '^Server' /etc/pacman.d/mirrorlist | head -n 3 >"$root/etc/pacman.d/mirrorlist"
  arch-chroot "$root" sh -c 'pacman-key --init && pacman-key --populate archlinux' >/dev/null 2>&1
  # Until someone chooses a language, as in the installer
  sed -i 's/^# *\(en_US.UTF-8 UTF-8\)/\1/' "$root/etc/locale.gen"
  arch-chroot "$root" locale-gen >/dev/null
  echo 'LANG=en_US.UTF-8' >"$root/etc/locale.conf"
  : >"$root/etc/machine-id"
  ln -sf ../run/systemd/resolve/stub-resolv.conf "$root/etc/resolv.conf"
}

make_disc() {
  disc=${WORK:?}/disc
  rm -rf "${disc:?}"
  mkdir -p "$disc/boot"
  cp "$root/boot/vmlinuz-linux" "$disc/boot/vmlinuz"
  # The processor wants its own updates first.
  cat "$root/boot/"*-ucode.img "$root/boot/initramfs-linux.img" >"$disc/boot/initrd"
  # An installed system makes its own, and this one is large.
  rm -f "${root:?}/boot/initramfs-linux.img"
  squash "$root" "$disc"
  file=/out/$ID-$VERSION-arch-$(uname -m).iso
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
  "$DISTRO/lib/brand.sh" "$WORK/brand" /usr/lib/os-release
  make_packages
  mkdir -p /out/packages-arch
  rm -f /out/packages-arch/*.pkg.tar.zst
  cp "$WORK/repository/"*.pkg.tar.zst /out/packages-arch/
  if [ "${ONLY:-}" != packages ]; then
    make_root
    make_disc
    say "Done: distro/out/$(basename "$file"), $(du -h "$file" | cut -f1)"
  fi
  [ -z "${OWNER:-}" ] || chown -R "$OWNER" /out
  exit 0
}
main
