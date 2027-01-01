# Steps that are the same for all distributions. They run in the container of each, see README.md. Whoever sources this has the
# variables of brand.conf, and says with WORK where it may write.
# shellcheck shell=sh

say() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }

fail() {
  echo "$*" >&2
  exit 1
}

# The lines of a list without what people read, and those with ? only if that is wanted: names <file> [needed|recommended]
names() {
  sed -e 's/#.*//' -e '/^ *$/d' "$1" | case $2 in
    needed) grep -v '^?' ;;
    recommended) sed -n 's/^? *//p' ;;
  esac
}

# The source is shared with the computer that this runs on. On a Mac, that is slow, and not all it has may be read, so there is a
# copy, which also keeps what was built out of the way.
copy_source() {
  say "Copying the source"
  mkdir -p "$WORK/src"
  rsync -a --delete --exclude /target --exclude .git --exclude /distro/out --exclude /result \
    --exclude /assets/fonts/noto --exclude '/assets/nudge/*/' --exclude '/assets/nudge/*.ttf' /src/ "$WORK/src/"
  # What was fetched already doesn't have to be again.
  for folder in assets/fonts assets/nudge; do
    [ ! -d "/src/$folder" ] || rsync -a "/src/$folder/" "$WORK/src/$folder/"
  done
}

compile() {
  say "Building the programs"
  export CARGO_TARGET_DIR="$WORK/target"
  # Also what is only for other platforms, as the list of licenses is made without a network.
  (cd "$WORK/src" && cargo fetch --locked && cargo build --workspace --release --locked)
}

# All that install.sh installs, in "$WORK/stage"
stage() {
  say "Installing into a folder"
  rm -rf "${WORK:?}/stage"
  mkdir -p "$WORK/stage"
  (cd "$WORK/src" && BUILD=no system/boot/install.sh "$WORK/stage")
  find "$WORK/stage" -type f \( -path '*/bin/*' -o -name '*.so' \) -exec sh -c '
    for file; do
      if [ "$(head -c 4 "$file" | tail -c 3)" = ELF ]; then strip --strip-unneeded "$file"; fi
    done' sh {} +
}

# Programs and data of others that have no package, for everyone on the computer. What is there already stays.
bundle() {
  say "Getting components"
  # The ID is of what runs them: without a home folder, they would be in that of root.
  # shellcheck disable=SC2086
  "$WORK/stage/usr/bin/byo-components" --download "$WORK/components/byo" $COMPONENTS
}

# A folder that becomes the file system of the live system: unpacked <to>/LiveOS/squashfs.img, and its kernel in <to>/boot
squash() {
  root=$1 to=$2
  say "Compressing the system"
  mkdir -p "$to/LiveOS"
  rm -f "$to/LiveOS/squashfs.img"
  mksquashfs "$root" "$to/LiveOS/squashfs.img" -noappend -no-progress -b 1M -comp zstd -Xcompression-level "${COMPRESSION:-15}" \
    -wildcards -e 'proc/*' 'sys/*' 'dev/*' 'run/*' 'tmp/*' 'var/tmp/*' 'var/cache/apt/archives/*.deb' 'var/cache/pacman/pkg/*'
  # Both together would take twice the space.
  rm -rf --one-file-system "${root:?}"
}

# Where the modules of GRUB for the processor of this computer are, and what its programs are called
case $(uname -m) in
  x86_64) grub_efi=x86_64-efi efi_name=x64 ;;
  aarch64) grub_efi=arm64-efi efi_name=aa64 ;;
  *) fail "There is no boot loader for $(uname -m)" ;;
esac

# The boot loader of a disc that starts from <folder>, and the disc itself: image <folder> <file>
#
# With UEFI, a signed shim and GRUB are used if the distribution has them, so that Secure Boot can stay on.
image() {
  disc=$1 file=$2
  say "Making the disc"
  arguments="root=live:CDLABEL=$LABEL rd.live.image rd.live.overlay.overlayfs=1"
  mkdir -p "$disc/boot/grub/fonts" "$disc/.disk"
  echo "$NAME $VERSION" >"$disc/.disk/info"
  cp -r "$WORK/brand/usr/share/grub/themes/$ID" "$disc/boot/grub/theme"
  sed -e "s|@NAME@|$NAME|g" -e "s|@ARGUMENTS@|$arguments|g" -e "s|@COLOR@|$COLOR|g" "$DISTRO/common/grub/grub.cfg" \
    >"$disc/boot/grub/grub.cfg"

  esp=$WORK/efi.img
  modules=$disc/boot/grub/$grub_efi
  mkdir -p "$modules"
  cp "/usr/lib/grub/$grub_efi"/*.mod "/usr/lib/grub/$grub_efi"/*.lst "$modules/"
  signed=/usr/lib/grub/$grub_efi-signed
  shim=$(find /usr/lib/shim -name "shim$efi_name.efi.signed*" ! -name '*previous*' ! -name '*.nx.*' 2>/dev/null | head -n 1)
  work=$(mktemp -d)
  big=$(echo "boot$efi_name.efi" | tr '[:lower:]' '[:upper:]')
  if [ -n "$shim" ] && [ -f "$signed/gcd$efi_name.efi.signed" ]; then
    cp "$shim" "$work/$big"
    cp "$signed/gcd$efi_name.efi.signed" "$work/grub$efi_name.efi"
    cp "/usr/lib/shim/mm$efi_name.efi" "$work/"
  else
    echo "There is no signed boot loader here, so Secure Boot has to be off"
    # shellcheck disable=SC2016
    printf 'search --set=root --file /.disk/info\nset prefix=($root)/boot/grub\nconfigfile $prefix/grub.cfg\n' >"$work/first.cfg"
    grub-mkimage -O "$grub_efi" -o "$work/$big" -p /boot/grub -c "$work/first.cfg" \
      part_gpt part_msdos fat iso9660 search search_fs_file search_label configfile normal linux all_video gfxterm
  fi
  mkdir -p "$disc/EFI/BOOT"
  cp "$work"/*.[eE][fF][iI] "$disc/EFI/BOOT/"
  # A disc has it again in a file system of its own, as firmware only reads FAT.
  rm -f "$esp"
  truncate -s 12M "$esp"
  mkfs.vfat -n ESP "$esp" >/dev/null
  mmd -i "$esp" ::EFI ::EFI/BOOT
  mcopy -i "$esp" "$disc"/EFI/BOOT/* ::EFI/BOOT/
  rm -rf "$work"

  set -- -as mkisofs -r -J -joliet-long -iso-level 3 -V "$LABEL" -o "$file" \
    -partition_offset 16 -append_partition 2 28732ac11ff8d211ba4b00a0c93ec93b "$esp" -appended_part_as_gpt
  # Computers without UEFI
  if [ -d /usr/lib/grub/i386-pc ]; then
    mkdir -p "$disc/boot/grub/i386-pc"
    cp /usr/lib/grub/i386-pc/*.mod /usr/lib/grub/i386-pc/*.lst "$disc/boot/grub/i386-pc/"
    grub-mkimage -O i386-pc-eltorito -o "$disc/boot/grub/i386-pc/eltorito.img" -p /boot/grub \
      biosdisk iso9660 search search_fs_file configfile normal
    set -- "$@" --grub2-mbr /usr/lib/grub/i386-pc/boot_hybrid.img --mbr-force-bootable \
      -iso_mbr_part_type a2a0d0ebe5b9334487c068b6b72699c7 -c /boot/boot.cat \
      -b /boot/grub/i386-pc/eltorito.img -no-emul-boot -boot-load-size 4 -boot-info-table --grub2-boot-info -eltorito-alt-boot
  fi
  set -- "$@" -e '--interval:appended_partition_2:all::' -no-emul-boot
  mkdir -p "$(dirname "$file")"
  rm -f "$file"
  xorriso "$@" "$disc" 2>&1 | grep -v '% done' | tail -n 8
  [ -s "$file" ] || fail "The disc couldn’t be made"
  (cd "$(dirname "$file")" && sha256sum "$(basename "$file")" >"$(basename "$file").sha256")
  rm -rf "${disc:?}"
}
