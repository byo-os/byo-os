#!/bin/sh
# Get the Nudge emoji font, icon theme and symbols, crayons, pieces of games,
# icons for Wine and images for a theme (about 200 MB). They aren't in this repository.
#
#   assets/nudge/fetch.sh             the version that is known to work
#   assets/nudge/fetch.sh <checkout>  what is in a checkout of coreh/emoji-font
#   assets/nudge/fetch.sh --user      also use them in the desktop that this runs in
#   assets/nudge/fetch.sh --into <folder>   put links to them into a folder for data, as ./build.sh does for our programs
#
# Everything works without them: emoji are those of Noto then, icons those of the themes that are
# installed, and games and crayons have simpler drawings.
set -eu

dir=$(cd "$(dirname "$0")" && pwd)
nudge=https://raw.githubusercontent.com/coreh/emoji-font/28eef6dca617d09a4521116ecbea157094c2c4d9/dist
font=771a34128b1d63ae5086ad20147fc3e53ab1a175f39490be307505f3c95d895b
icons=ee1d2bc32f156633844035969a5b3e9cf24425c8543ea43f58f01cfd5bcb4941
wine=f983dad4c9b7e5ebcec8c073d677ff2dd6be37a420999097b7ac04fe66c11889
# Flat icons, and symbols that are flat or have one color
flat=abbca0d743531341e899ccc07a0109dacf5526f2161ba7ec8973aed7689f63e5
# These came later.
later=https://raw.githubusercontent.com/coreh/emoji-font/5573c7362ea15a12b031a7d45072ab40bdbfca0a/dist
ofl=6199db6073c21bf08ecf0aa312e29818011c742c88f210f27046440d235e6207
mit=4bbb49d089e73132a9a98ca082f7b791cab8edcb1c4b74372617d3fd2a26fb53
# These haven't changed since then.
newest=https://raw.githubusercontent.com/coreh/emoji-font/bcf0d1c693bdb31eabb9ce7a070d04b523664ec4/dist
signs=https://raw.githubusercontent.com/coreh/emoji-font/c06c2f6a76e5ace3d4fba5afcc570dee7edaa71c/dist
# The symbols and the flat ones, also by the names of Material and Fluent
named=https://raw.githubusercontent.com/coreh/emoji-font/3f4f65abdc514f3310970cef1d1086f6a8d99624/dist
symbols=ff9c34d8d127d20ba6a9e01aa2538bb55caf950954c43b19d65a8ff44f6de4c9
crayons=8d7067e86155c26caf2d51ca632a33ed68199310f5eec3e8f81520e8b8780f73
games=dd8c6329995ca7df144f3a358115108a9874a07781571e269f3be53d64d34416
looks=https://raw.githubusercontent.com/coreh/emoji-font/b975bbdf478b2fa03e501b4e8f5d0b102e9c5263/dist
theme=a4d4d0c023c55732a311491b864a2a043b33d8fcd73521bf1d8c9b5a896dab70

data=
case ${1:-} in
  --user) data=${XDG_DATA_HOME:-$HOME/.local/share} ;;
  --into) data=${2:?"Which folder?"} ;;
esac
if [ -n "$data" ]; then
  mkdir -p "$data/icons" "$data/symbols" "$data/fonts"
  for name in icons/Nudge symbols/Nudge; do
    if [ -d "$dir/$name" ]; then ln -sfn "$dir/$name" "$data/$name"; fi
  done
  if [ -f "$dir/NudgeEmoji.ttf" ]; then ln -sf "$dir/NudgeEmoji.ttf" "$data/fonts/NudgeEmoji.ttf"; fi
  # What was in here before there were flat ones
  if [ "$(readlink "$data/icons/paper" || :)" = "${dir%/*}/icons/paper" ]; then rm "$data/icons/paper"; fi
  for name in icons/NudgeFlat symbols/NudgeFlat symbols/NudgeMonochrome; do
    if [ -d "$dir/flat/$name" ]; then ln -sfn "$dir/flat/$name" "$data/$name"; fi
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

# extract <file> <folder>
extract() {
  case $(uname -s) in
    MINGW* | MSYS*)
      # Links are copies there, which can only be made once there is what they are of, and that can be a link, too.
      tar -xJf "$1" -C "$2" --no-same-owner 2>/dev/null || tar -xJf "$1" -C "$2" --no-same-owner 2>/dev/null ||
        tar -xJf "$1" -C "$2" --no-same-owner
      ;;
    *) tar -xJf "$1" -C "$2" --no-same-owner ;;
  esac
}

# unpack <file> <version> <folder> <something that is in it>
unpack() {
  rm -rf "$dir/$3.new"
  mkdir -p "$dir/$3.new"
  extract "$1" "$dir/$3.new"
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
  extract "$1" "$new"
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
  extract "$1" "$new"
  cp -R "$new/Meadow/byo/blue/." "$new/Meadow/byo/olive" "$new/Meadow/byo/silver" \
    "$new/Meadow/wallpaper.jpg" "$new/Meadow/LICENSE" "$new/redmond-blue/"
  rm -rf "$new/Meadow" "$dir/themes"
  echo "$2" >"$new/version"
  mv "$new" "$dir/themes"
}

# unpack_flat <file> <version>
# An icon theme, and symbols with several colors or one, which go where the others are: `icons/NudgeFlat`,
# `symbols/NudgeFlat` and `symbols/NudgeMonochrome`.
unpack_flat() {
  new=$dir/flat.new
  rm -rf "$new"
  mkdir -p "$new/icons" "$new/symbols/NudgeFlat" "$new/symbols/NudgeMonochrome"
  extract "$1" "$new"
  sed 's/^Name=NudgeFlat$/Name=Nudge Flat/' "$new/NudgeFlat/index.theme" >"$new/index"
  mv "$new/index" "$new/NudgeFlat/index.theme"
  mv "$new/NudgeFlat" "$new/icons/"
  for name in NudgeFlat NudgeMonochrome; do cp "$new/NudgeFlatSymbols/LICENSE" "$new/symbols/$name/"; done
  mv "$new/NudgeFlatSymbols/color" "$new/symbols/NudgeFlat/scalable"
  mv "$new/NudgeFlatSymbols/mono" "$new/symbols/NudgeMonochrome/symbolic"
  rm -rf "$new/NudgeFlatSymbols"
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
  get "$font" NudgeEmoji.ttf "$signs"
  chmod 644 "$part/NudgeEmoji.ttf"
  mv "$part/NudgeEmoji.ttf" "$dir/NudgeEmoji.ttf"
fi
if [ "$(cat "$dir/icons/version" 2>/dev/null)" != "$icons" ]; then
  get "$icons" NudgeIcons.tar.xz
  unpack "$part/NudgeIcons.tar.xz" "$icons" icons index.theme
fi
if [ "$(cat "$dir/symbols/version" 2>/dev/null)" != "$symbols" ]; then
  get "$symbols" NudgeSymbols.tar.xz "$named"
  unpack "$part/NudgeSymbols.tar.xz" "$symbols" symbols names.json
fi
for file in "$games NudgeGames" "$crayons NudgeCrayons" "$wine NudgeWine"; do
  hash=${file% *}
  name=${file#* }
  # shellcheck disable=SC2046 # The folder, and a file in it
  set -- $(part_of "$name")
  if [ "$(cat "$dir/$1/version" 2>/dev/null)" != "$hash" ]; then
    from=$newest
    if [ "$name" = NudgeWine ]; then from=$nudge; fi
    get "$hash" "$name.tar.xz" "$from"
    unpack_part "$part/$name.tar.xz" "$hash" "$@"
  fi
done
if [ "$(cat "$dir/themes/version" 2>/dev/null)" != "$theme" ]; then
  get "$theme" NudgeTheme.tar.xz "$looks"
  unpack_theme "$part/NudgeTheme.tar.xz" "$theme"
fi
if [ "$(cat "$dir/flat/version" 2>/dev/null)" != "$flat-2" ]; then
  get "$flat" NudgeFlat.tar.xz "$named"
  # What is made of it has changed since the first version.
  unpack_flat "$part/NudgeFlat.tar.xz" "$flat-2"
fi
