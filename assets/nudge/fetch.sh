#!/bin/sh
# Get the Nudge emoji font, icon theme and symbols, crayons, pieces of games,
# icons for Wine and images for a theme (about 200 MB). They aren't in this repository.
#
#   assets/nudge/fetch.sh             the version that is known to work
#   assets/nudge/fetch.sh <checkout>  what is in a checkout of coreh/emoji-font
#   assets/nudge/fetch.sh --user      also use them in the desktop that this runs in
#
# Everything works without them: emoji are those of Noto then, icons those of the themes that are
# installed, and games and crayons have simpler drawings.
set -eu

dir=$(cd "$(dirname "$0")" && pwd)
nudge=https://raw.githubusercontent.com/coreh/emoji-font/ec723794437d41e8b38afe2740cbbae8d70c5e53/dist
font=f4742b55ac15de21b9d85bd852a9081c17e1ca287b751e6ded4b6f6e334130eb
# These came later.
later=https://raw.githubusercontent.com/coreh/emoji-font/5573c7362ea15a12b031a7d45072ab40bdbfca0a/dist
ofl=6199db6073c21bf08ecf0aa312e29818011c742c88f210f27046440d235e6207
mit=4bbb49d089e73132a9a98ca082f7b791cab8edcb1c4b74372617d3fd2a26fb53
# And these last. Those without a sum aren't published yet, and are left out.
newest=https://raw.githubusercontent.com/coreh/emoji-font/bcf0d1c693bdb31eabb9ce7a070d04b523664ec4/dist
signs=https://raw.githubusercontent.com/coreh/emoji-font/a43d5a1c5f5b6d890678046fed408ce210416c15/dist
symbols=da091aa23b1528d305b149b77003d10fea99530e980975a379ca2ae3eefc27c1
apps=https://raw.githubusercontent.com/coreh/emoji-font/a43d5a1c5f5b6d890678046fed408ce210416c15/dist
icons=cd9e625059509498b897ad4b14f4e366dadecf439acc06bacc1f8f53b1a94b3f
crayons=8d7067e86155c26caf2d51ca632a33ed68199310f5eec3e8f81520e8b8780f73
games=dd8c6329995ca7df144f3a358115108a9874a07781571e269f3be53d64d34416
wine=d366f3a85a3cb89575942cd418915e2f889c84758175ef6ec54dd2fdd16e1b32
looks=https://raw.githubusercontent.com/coreh/emoji-font/b975bbdf478b2fa03e501b4e8f5d0b102e9c5263/dist
theme=a4d4d0c023c55732a311491b864a2a043b33d8fcd73521bf1d8c9b5a896dab70
# Flat icons and symbols, for the icon theme Paper. They have no sum yet, as they aren't published.
flats=$newest
flat=

if [ "${1:-}" = --user ]; then
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  mkdir -p "$data/icons" "$data/symbols" "$data/fonts"
  ln -sfn "$dir/icons/Nudge" "$data/icons/Nudge"
  ln -sfn "$dir/symbols/Nudge" "$data/symbols/Nudge"
  ln -sf "$dir/NudgeEmoji.ttf" "$data/fonts/NudgeEmoji.ttf"
  # Paper is in this repository, and shows the flat ones if they are there.
  ln -sfn "${dir%/*}/icons/paper" "$data/icons/paper"
  for name in icons symbols; do
    if [ -d "$dir/flat/$name/NudgeFlat" ]; then
      ln -sfn "$dir/flat/$name/NudgeFlat" "$data/$name/NudgeFlat"
    fi
  done
  for name in games crayons wine-icons; do
    if [ -d "$dir/$name" ]; then
      mkdir -p "$data/byo-os"
      ln -sfn "$dir/$name" "$data/byo-os/$name"
    fi
  done
  if [ -d "$dir/themes" ]; then
    mkdir -p "$data/byo-os"
    ln -sfn "$dir/themes" "$data/byo-os/theme-images"
  fi
  exit
fi

# unpack <file> <version> <folder> <something that is in it>
unpack() {
  rm -rf "$dir/$3.new"
  mkdir -p "$dir/$3.new"
  tar -xJf "$1" -C "$dir/$3.new" --no-same-owner
  [ -f "$dir/$3.new/Nudge/$4" ]
  # Which one it is, so that it isn't fetched again
  echo "$2" >"$dir/$3.new/version"
  rm -rf "$dir/$3"
  mv "$dir/$3.new" "$dir/$3"
}

# unpack_part <file> <version> <folder> <something that is in it>
# The same for those where the folder that we want can be anywhere in the archive. It is the one
# that has the file.
unpack_part() {
  new=$dir/$3.new
  rm -rf "$new"
  mkdir -p "$new"
  tar -xJf "$1" -C "$new" --no-same-owner
  found=$(find "$new" -path "*/$4" | head -n 1)
  [ -n "$found" ]
  found=${found%"/$4"}
  # They can be next to it.
  for file in "$found"/../LICENSE* "$found"/../OFL*; do
    if [ "$found" != "$new" ] && [ -f "$file" ]; then cp "$file" "$found/"; fi
  done
  echo "$2" >"$found/version"
  rm -rf "$dir/$3"
  mv "$found" "$dir/$3"
  rm -rf "$new"
}

# unpack_theme <file> <version>
# The images for one of our themes, and those for its other colors, which are next to them there
unpack_theme() {
  new=$dir/themes.new
  rm -rf "$new"
  mkdir -p "$new/redmond-blue"
  tar -xJf "$1" -C "$new" --no-same-owner
  cp -R "$new/Meadow/byo/blue/." "$new/Meadow/byo/olive" "$new/Meadow/byo/silver" \
    "$new/Meadow/wallpaper.jpg" "$new/Meadow/LICENSE" "$new/redmond-blue/"
  rm -rf "$new/Meadow" "$dir/themes"
  echo "$2" >"$new/version"
  mv "$new" "$dir/themes"
}

# unpack_flat <file> <version>
# Two folders, `icons/NudgeFlat` with an index.theme, and maybe `symbols/NudgeFlat`
unpack_flat() {
  new=$dir/flat.new
  rm -rf "$new"
  mkdir -p "$new"
  tar -xJf "$1" -C "$new" --no-same-owner
  [ -f "$new/icons/NudgeFlat/index.theme" ]
  echo "$2" >"$new/version"
  rm -rf "$dir/flat"
  mv "$new" "$dir/flat"
}

# part_of <name of the archive>: the folder, and a file in it
part_of() {
  case $1 in
    NudgeGames) echo games cards/384/spades-a.png ;;
    NudgeCrayons) echo crayons 256/crayon-0.png ;;
    # Only the icons by number. The rest is for those who build Wine.
    NudgeWine) echo wine-icons shell32.dll/4.ico ;;
  esac
}

if [ -n "${1:-}" ]; then
  cp "$1/dist/NudgeEmoji.ttf" "$1/LICENSE" "$1/OFL.txt" "$dir/"
  unpack "$1/dist/NudgeIcons.tar.xz" "$1" icons index.theme
  if [ -f "$1/dist/NudgeSymbols.tar.xz" ]; then
    unpack "$1/dist/NudgeSymbols.tar.xz" "$1" symbols names.json
  fi
  for name in NudgeGames NudgeCrayons NudgeWine; do
    if [ -f "$1/dist/$name.tar.xz" ]; then
      # shellcheck disable=SC2046 # These are two words.
      unpack_part "$1/dist/$name.tar.xz" "$1" $(part_of "$name")
    fi
  done
  if [ -f "$1/dist/NudgeTheme.tar.xz" ]; then
    unpack_theme "$1/dist/NudgeTheme.tar.xz" "$1"
  fi
  if [ -f "$1/dist/NudgeFlat.tar.xz" ]; then
    unpack_flat "$1/dist/NudgeFlat.tar.xz" "$1"
  fi
  exit
fi

if command -v sha256sum >/dev/null; then sum=sha256sum; else sum="shasum -a 256"; fi
is() { echo "$1  $2" | $sum -c - >/dev/null 2>&1; }
part=$(mktemp -d)
trap 'rm -rf "$part"' EXIT
get() {
  echo "$2"
  curl -fsSL --retry 3 -o "$part/$2" "${3:-$nudge}/$2"
  is "$1" "$part/$2" || {
    echo "$2 isn't what it should be" >&2
    exit 1
  }
}

# The font has the one, and all else the other.
for file in "$ofl OFL.txt" "$mit LICENSE"; do
  name=${file#* }
  if ! is "${file%% *}" "$dir/$name"; then
    get "${file%% *}" "$name" "${later%/dist}"
    chmod 644 "$part/$name"
    mv "$part/$name" "$dir/$name"
  fi
done
if ! is "$font" "$dir/NudgeEmoji.ttf"; then
  get "$font" NudgeEmoji.ttf
  chmod 644 "$part/NudgeEmoji.ttf"
  mv "$part/NudgeEmoji.ttf" "$dir/NudgeEmoji.ttf"
fi
if [ "$(cat "$dir/icons/version" 2>/dev/null)" != "$icons" ]; then
  get "$icons" NudgeIcons.tar.xz "$apps"
  unpack "$part/NudgeIcons.tar.xz" "$icons" icons index.theme
fi
if [ "$(cat "$dir/symbols/version" 2>/dev/null)" != "$symbols" ]; then
  get "$symbols" NudgeSymbols.tar.xz "$signs"
  unpack "$part/NudgeSymbols.tar.xz" "$symbols" symbols names.json
fi
for file in "$games NudgeGames" "$crayons NudgeCrayons" "$wine NudgeWine"; do
  hash=${file% *}
  name=${file#* }
  # shellcheck disable=SC2046 # The folder, and a file in it
  set -- $(part_of "$name")
  if [ -n "$hash" ] && [ "$(cat "$dir/$1/version" 2>/dev/null)" != "$hash" ]; then
    get "$hash" "$name.tar.xz" "$newest"
    unpack_part "$part/$name.tar.xz" "$hash" "$@"
  fi
done
if [ "$(cat "$dir/themes/version" 2>/dev/null)" != "$theme" ]; then
  get "$theme" NudgeTheme.tar.xz "$looks"
  unpack_theme "$part/NudgeTheme.tar.xz" "$theme"
fi
if [ -n "$flat" ] && [ "$(cat "$dir/flat/version" 2>/dev/null)" != "$flat" ]; then
  get "$flat" NudgeFlat.tar.xz "$flats"
  unpack_flat "$part/NudgeFlat.tar.xz" "$flat"
fi
