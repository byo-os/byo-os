#!/bin/sh
# Get the Nudge emoji font, icon theme and symbols (90 MB). They aren't in this repository.
#
#   assets/nudge/fetch.sh             the version that is known to work
#   assets/nudge/fetch.sh <checkout>  what is in a checkout of coreh/emoji-font
#   assets/nudge/fetch.sh --user      also use them in the desktop that this runs in
#
# Everything works without them: emoji are those of Noto then, and icons those of the themes
# that are installed.
set -eu

dir=$(cd "$(dirname "$0")" && pwd)
nudge=https://raw.githubusercontent.com/coreh/emoji-font/ec723794437d41e8b38afe2740cbbae8d70c5e53/dist
font=f4742b55ac15de21b9d85bd852a9081c17e1ca287b751e6ded4b6f6e334130eb
icons=b9f6696ebc01875825fa1606ee205fef53435e7060ea35f19b596a020b1e6cac
# These came later.
later=https://raw.githubusercontent.com/coreh/emoji-font/5573c7362ea15a12b031a7d45072ab40bdbfca0a/dist
ofl=6199db6073c21bf08ecf0aa312e29818011c742c88f210f27046440d235e6207
mit=4bbb49d089e73132a9a98ca082f7b791cab8edcb1c4b74372617d3fd2a26fb53
symbols=5f9a723b248c27e02ac4bb9ce2e7dc4d446cac8004725076549f47d79091813d

if [ "${1:-}" = --user ]; then
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  mkdir -p "$data/icons" "$data/symbols" "$data/fonts"
  ln -sfn "$dir/icons/Nudge" "$data/icons/Nudge"
  ln -sfn "$dir/symbols/Nudge" "$data/symbols/Nudge"
  ln -sf "$dir/NudgeEmoji.ttf" "$data/fonts/NudgeEmoji.ttf"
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

if [ -n "${1:-}" ]; then
  cp "$1/dist/NudgeEmoji.ttf" "$1/LICENSE" "$1/OFL.txt" "$dir/"
  unpack "$1/dist/NudgeIcons.tar.xz" "$1" icons index.theme
  if [ -f "$1/dist/NudgeSymbols.tar.xz" ]; then
    unpack "$1/dist/NudgeSymbols.tar.xz" "$1" symbols names.json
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
  get "$icons" NudgeIcons.tar.xz
  unpack "$part/NudgeIcons.tar.xz" "$icons" icons index.theme
fi
if [ "$(cat "$dir/symbols/version" 2>/dev/null)" != "$symbols" ]; then
  get "$symbols" NudgeSymbols.tar.xz "$later"
  unpack "$part/NudgeSymbols.tar.xz" "$symbols" symbols names.json
fi
