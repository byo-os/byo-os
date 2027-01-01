# The packages for Ubuntu and Debian, out of one folder with everything. make.sh sources this.
# shellcheck shell=sh

architecture=$(dpkg --print-architecture)
maintainer="$NAME <$BUG_REPORT_URL>"
# Each build is newer than the one before, so that apt takes it.
package_version=$VERSION+$(date -u +%Y%m%d%H%M)

with_commas() { sort -u | paste -sd, - | sed 's/,/, /g'; }

# package <name> <architecture> <summary> <explanation>, with other fields as input. What it has is in "$WORK/packages/<name>".
package() {
  name=$1
  folder=$WORK/packages/$name
  mkdir -p "$folder/DEBIAN"
  {
    printf 'Package: %s\nVersion: %s\nArchitecture: %s\nMaintainer: %s\n' "$name" "$package_version" "$2" "$maintainer"
    printf 'Installed-Size: %s\nSection: x11\nPriority: optional\nHomepage: %s\n' \
      "$(du -sk --exclude=DEBIAN "$folder" | cut -f1)" "$HOME_URL"
    cat
    printf 'Description: %s\n %s\n' "$3" "$4"
  } >"$folder/DEBIAN/control"
  # What people may have changed isn't overwritten.
  if [ -d "$folder/etc" ] && [ ! -f "$folder/DEBIAN/conffiles" ]; then (cd "$folder" && find etc -type f -printf '/%p\n' | sort) >"$folder/DEBIAN/conffiles"; fi
  chmod -R u=rwX,go=rX "$folder"
  for script in preinst postinst prerm postrm; do
    [ ! -f "$folder/DEBIAN/$script" ] || chmod 755 "$folder/DEBIAN/$script"
  done
  [ ! -d "$folder/etc/sudoers.d" ] || chmod 440 "$folder/etc/sudoers.d/"*
  dpkg-deb --root-owner-group -Zzstd -z"${COMPRESSION:-12}" --build "$folder" "$WORK/repository/" >/dev/null
  echo "$name"
}

# What our programs are linked with
libraries() {
  (
    rm -rf "${WORK:?}/shlibs" && mkdir -p "${WORK:?}/shlibs/debian" && cd "${WORK:?}/shlibs"
    printf 'Source: byo-os\n\nPackage: byo-os\nArchitecture: any\n' >debian/control
    find "$WORK/packages/byo-os/usr" -type f \( -path '*/bin/byo-*' -o -name '*.so' \) ! -name 'byo-remote-helper-*' ! -name byo-session \
      ! -name byo-greeter >files
    # The plugins for GTK and Qt are only loaded by what has these libraries anyway.
    grep -v '\.so$' files | xargs dpkg-shlibdeps --ignore-missing-info -O 2>/dev/null | sed 's/^shlibs:Depends=//'
  )
}

# What programs open by themselves while they run, so that nobody can see that from outside
OPENED="libxkbcommon0, libwayland-client0, libfontconfig1, libasound2t64, libudev1, libvulkan1, libseat1, libinput10"

make_packages() {
  say "Making packages"
  rm -rf "${WORK:?}/packages" "${WORK:?}/repository"
  mkdir -p "$WORK/packages" "$WORK/repository"
  ours=$WORK/packages

  # Everything that is the same for all processors is in a package of its own.
  cp -a "$WORK/stage" "$ours/byo-os"
  mkdir -p "$ours/byo-os-data/usr/share"
  mv "$ours/byo-os/usr/share/byo-os" "$ours/byo-os/usr/share/fonts" "$ours/byo-os/usr/share/icons" "$ours/byo-os-data/usr/share/"
  [ ! -d "$ours/byo-os/usr/share/symbols" ] || mv "$ours/byo-os/usr/share/symbols" "$ours/byo-os-data/usr/share/"
  package byo-os-data all "$NAME: fonts, icons and themes" \
    "What the programs of $NAME show, and the fonts and icons for all others." </dev/null
  package byo-os "$architecture" "$NAME: the desktop and its apps" \
    "A desktop environment whose programs talk to each other over their standard input and output." <<END
Depends: byo-os-data (= $package_version), $(libraries), $OPENED
Recommends: byo-os-desktop
END

  mkdir -p "$ours/byo-os-components/usr/lib"
  cp -a "$WORK/components/byo" "$ours/byo-os-components/usr/lib/byo"
  package byo-os-components "$architecture" "$NAME: programs and data that have no package" \
    "What Settings > Components would otherwise download: $COMPONENTS." <<END
Depends: libpulse0, libpipewire-0.3-0t64
Enhances: byo-os
END

  # shellcheck disable=SC2086
  "$WORK/stage/usr/bin/byo-components" --packages apt $WITHOUT >"$WORK/optional.list"
  cp -a "$DISTRO/common/system" "$ours/byo-os-desktop"
  cp -a "$DISTRO/ubuntu/system/." "$ours/byo-os-desktop/"
  mkdir -p "$ours/byo-os-desktop/DEBIAN"
  cat >"$ours/byo-os-desktop/DEBIAN/postinst" <<'END'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
  systemd-sysusers byo-os.conf
  systemd-tmpfiles --create byo-os.conf || true
  # Only the first time, so that what someone has chosen since then stays
  if [ -z "$2" ]; then
    systemctl preset greetd.service NetworkManager.service bluetooth.service firewalld.service byo-os.service \
      ssh.service ssh.socket transmission-daemon.service 2>/dev/null || true
    systemctl set-default graphical.target
  fi
fi
END
  package byo-os-desktop all "$NAME: a whole desktop" \
    "Starts $NAME when the computer starts, and has all that it can use." <<END
Depends: byo-os, $(names "$DISTRO/ubuntu/desktop.list" needed | with_commas)
Recommends: byo-os-branding, byo-os-components, $({ names "$DISTRO/ubuntu/desktop.list" recommended; cat "$WORK/optional.list"; } | with_commas)
END

  branding=$ours/byo-os-branding
  cp -a "$WORK/brand" "$branding"
  mkdir -p "$branding/etc/default/grub.d" "$branding/DEBIAN"
  sed -e "s|@NAME@|$NAME|g" -e "s|@ID@|$ID|g" "$DISTRO/ubuntu/grub.cfg" >"$branding/etc/default/grub.d/50-$ID.cfg"
  install -D -m 755 "$DISTRO/ubuntu/grub-menu.sh" "$branding/etc/grub.d/31_$ID"
  # Programs of others look at the first ones to know which packages fit. The last one is for people.
  sed "s|^DISTRIB_DESCRIPTION=.*|DISTRIB_DESCRIPTION=\"$NAME $VERSION\"|" /etc/lsb-release >"$branding/etc/lsb-release"
  # The others say what this is, so they always come from us. dpkg would ask about them, as base-files has them, too.
  printf '%s\n' "/etc/default/grub.d/50-$ID.cfg" "/etc/grub.d/31_$ID" >"$branding/DEBIAN/conffiles"
  # These belong to other packages, which keep theirs under another name.
  diverted="/usr/lib/os-release /etc/lsb-release /etc/issue /etc/issue.net /etc/legal /etc/update-motd.d/10-help-text /etc/update-motd.d/50-motd-news"
  cat >"$branding/DEBIAN/preinst" <<END
#!/bin/sh
set -e
for file in $diverted; do
  dpkg-divert --package byo-os-branding --add --rename --divert "\$file.ubuntu" "\$file" >/dev/null
done
END
  cat >"$branding/DEBIAN/postrm" <<END
#!/bin/sh
set -e
if [ "\$1" = remove ] || [ "\$1" = disappear ]; then
  for file in $diverted; do
    dpkg-divert --package byo-os-branding --remove --rename --divert "\$file.ubuntu" "\$file" >/dev/null
  done
fi
END
  cat >"$branding/DEBIAN/postinst" <<END
#!/bin/sh
set -e
if [ "\$1" = configure ]; then
  update-alternatives --install /usr/share/plymouth/themes/default.plymouth default.plymouth \\
    /usr/share/plymouth/themes/$ID/$ID.plymouth 200
  if [ -e /boot/grub/grub.cfg ] && command -v update-grub >/dev/null; then update-grub; fi
fi
END
  cat >"$branding/DEBIAN/prerm" <<END
#!/bin/sh
set -e
if [ "\$1" = remove ]; then
  update-alternatives --remove default.plymouth /usr/share/plymouth/themes/$ID/$ID.plymouth
fi
END
  package byo-os-branding all "$NAME: its name and how it starts" \
    "Calls the system $NAME, and shows its logo while it starts." <<END
Depends: plymouth, plymouth-theme-spinner, plymouth-label
END

  live=$ours/byo-os-live
  mkdir -p "$live/DEBIAN"
  cp -a "$DISTRO/common/live/." "$DISTRO/ubuntu/live/." "$live/"
  cat >"$live/DEBIAN/postinst" <<'END'
#!/bin/sh
set -e
if [ "$1" = configure ]; then systemctl enable byo-os-live.service; fi
END
  cat >"$live/DEBIAN/prerm" <<'END'
#!/bin/sh
set -e
if [ "$1" = remove ]; then systemctl disable byo-os-live.service; fi
END
  package byo-os-live all "$NAME: for a disc that one can try it from" \
    "Logs someone in, and has an installer. It isn’t for computers that it is installed on." <<END
Depends: byo-os-desktop, dracut, squashfs-tools, cryptsetup, systemd-cryptsetup
END

  (cd "$WORK/repository" && dpkg-scanpackages --multiversion . 2>/dev/null >Packages)
}
