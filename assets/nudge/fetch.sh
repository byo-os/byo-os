#!/bin/sh
# Get the Nudge emoji font and icon theme (56 MB). They aren't in this repository.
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

if [ "${1:-}" = --user ]; then
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  mkdir -p "$data/icons" "$data/fonts"
  ln -sfn "$dir/icons/Nudge" "$data/icons/Nudge"
  ln -sf "$dir/NudgeEmoji.ttf" "$data/fonts/NudgeEmoji.ttf"
  exit
fi

unpack() {
  rm -rf "$dir/icons.new"
  mkdir -p "$dir/icons.new"
  tar -xJf "$1" -C "$dir/icons.new" --no-same-owner
  [ -f "$dir/icons.new/Nudge/index.theme" ]
  # Which one it is, so that it isn't fetched again
  echo "$2" >"$dir/icons.new/version"
  rm -rf "$dir/icons"
  mv "$dir/icons.new" "$dir/icons"
}

if [ -n "${1:-}" ]; then
  cp "$1/dist/NudgeEmoji.ttf" "$dir/NudgeEmoji.ttf"
  unpack "$1/dist/NudgeIcons.tar.xz" "$1"
  exit
fi

if command -v sha256sum >/dev/null; then sum=sha256sum; else sum="shasum -a 256"; fi
is() { echo "$1  $2" | $sum -c - >/dev/null 2>&1; }
part=$(mktemp -d)
trap 'rm -rf "$part"' EXIT
get() {
  echo "$2"
  curl -fsSL --retry 3 -o "$part/$2" "$nudge/$2"
  is "$1" "$part/$2" || {
    echo "$2 isn't what it should be" >&2
    exit 1
  }
}

if ! is "$font" "$dir/NudgeEmoji.ttf"; then
  get "$font" NudgeEmoji.ttf
  chmod 644 "$part/NudgeEmoji.ttf"
  mv "$part/NudgeEmoji.ttf" "$dir/NudgeEmoji.ttf"
fi
if [ "$(cat "$dir/icons/version" 2>/dev/null)" != "$icons" ]; then
  get "$icons" NudgeIcons.tar.xz
  unpack "$part/NudgeIcons.tar.xz" "$icons"
fi
