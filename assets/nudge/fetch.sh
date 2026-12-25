#!/bin/sh
# Get the Nudge emoji font and icon theme. They aren't in this repository.
#
#   assets/nudge/fetch.sh <checkout or git URL> [branch]
#   assets/nudge/fetch.sh --user      also use them in the desktop that this runs in
#
# Everything works without them: emoji are those of Noto then, and icons those of the themes
# that are installed.
set -eu

dir=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" = --user ]; then
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  mkdir -p "$data/icons" "$data/fonts"
  ln -sfn "$dir/icons/Nudge" "$data/icons/Nudge"
  ln -sf "$dir/NudgeEmoji.ttf" "$data/fonts/NudgeEmoji.ttf"
  exit
fi

from=${1:?"say where they are: a checkout, or the URL of a repository"}
if [ ! -d "$from" ]; then
  clone=$(mktemp -d)
  trap 'rm -rf "$clone"' EXIT
  git clone --depth 1 ${2:+--branch "$2"} "$from" "$clone/nudge"
  from=$clone/nudge
fi
rm -rf "$dir/icons.new"
mkdir -p "$dir/icons.new"
tar -xJf "$from/dist/NudgeIcons.tar.xz" -C "$dir/icons.new" --no-same-owner
[ -f "$dir/icons.new/Nudge/index.theme" ]
cp "$from/dist/NudgeEmoji.ttf" "$dir/NudgeEmoji.ttf"
rm -rf "$dir/icons"
mv "$dir/icons.new" "$dir/icons"
