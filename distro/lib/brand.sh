#!/bin/sh
# Write what makes a distribution ours into a folder: its names, what one sees while it starts, and the menu of the boot loader.
#
#   lib/brand.sh <folder> <os-release of the base>
#
# It needs the variables of brand.conf, rsvg-convert, magick or convert, and grub-mkfont.
set -eu

root=$1
base=$2
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
magick=$(command -v magick || command -v convert)

# -- Names. What is based on something says so with ID_LIKE, as scripts of others look at that.
value() { sed -n "s/^$1=//p" "$base" | tr -d '"'; }
like=$(echo "$(value ID) $(value ID_LIKE)" | xargs)
mkdir -p "$root/usr/lib" "$root/etc"
{
  echo "PRETTY_NAME=\"$NAME $VERSION\""
  echo "NAME=\"$NAME\""
  echo "VERSION_ID=\"$VERSION\""
  echo "VERSION=\"$VERSION\""
  echo "ID=$ID"
  echo "ID_LIKE=\"$like\""
  echo "HOME_URL=\"$HOME_URL\""
  echo "SUPPORT_URL=\"$HOME_URL\""
  echo "BUG_REPORT_URL=\"$BUG_REPORT_URL\""
  echo "LOGO=$ID-logo"
  # Shown by the installer: no standard field is only about this.
  base_name=$(value PRETTY_NAME)
  [ -z "$base_name" ] || echo "BYO_BASE=\"$base_name\""
  echo "DEFAULT_HOSTNAME=\"$COMPUTER\""
  # What repositories are called after
  for name in VERSION_CODENAME UBUNTU_CODENAME BUILD_ID; do
    [ -z "$(value $name)" ] || echo "$name=$(value $name)"
  done
} >"$root/usr/lib/os-release"
printf '%s \\n \\l\n\n' "$NAME $VERSION" >"$root/etc/issue"
echo "$NAME $VERSION" >"$root/etc/issue.net"

# -- The logo, without the edge around it
"$magick" "$here/$LOGO" -shave "$LOGO_TRIM" +repage "$work/logo.png"
mkdir -p "$root/usr/share/pixmaps"
"$magick" "$work/logo.png" -resize 256x "$root/usr/share/pixmaps/$ID-logo.png"

# -- What one sees while it starts and ends
theme=$root/usr/share/plymouth/themes/$ID
mkdir -p "$theme"
"$magick" "$work/logo.png" -resize 360x "$theme/watermark.png"
# A ring that goes around
frames=30
for i in $(seq 1 $frames); do
  number=$(printf '%04d' "$i")
  angle=$(((i - 1) * 360 / frames))
  sed "s/ANGLE/$angle/" "$here/common/plymouth/ring.svg" | rsvg-convert -o "$theme/throbber-$number.png"
done
# At the end, it only goes away.
rsvg-convert "$here/common/plymouth/nothing.svg" -o "$theme/animation-0001.png"
for name in entry bullet lock capslock keyboard; do
  rsvg-convert "$here/common/plymouth/$name.svg" -o "$theme/$name.png"
done
"$magick" "$theme/keyboard.png" "$theme/keymap-render.png"
color=0x${COLOR#"#"}
sed -e "s|@NAME@|$NAME|g" -e "s|@ID@|$ID|g" -e "s|@COLOR@|$color|g" "$here/common/plymouth/theme.plymouth" \
  >"$theme/$ID.plymouth"

# -- The boot loader
grub=$root/usr/share/grub/themes/$ID
mkdir -p "$grub"
"$magick" "$work/logo.png" -resize 300x "PNG32:$grub/logo.png"
font=$here/../assets/fonts/Inter.ttf
for size in 16 20; do
  grub-mkfont --name "BYO $size" --size "$size" --range 0x20-0x7e,0xa0-0x24f,0x2013-0x2026 --output "$grub/byo-$size.pf2" "$font" \
    2>"$work/log" || { cat "$work/log" >&2; exit 1; }
done
"$magick" -size 4x4 "xc:#ffffff30" "PNG32:$grub/select_c.png"
sed "s|@COLOR@|$COLOR|g" "$here/common/grub/theme.txt" >"$grub/theme.txt"
