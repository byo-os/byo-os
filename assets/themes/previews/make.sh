#!/bin/bash
# Take the pictures that people choose themes by: a small window (`demo.sh`) in each of our themes, as it really looks.
#
#   assets/themes/previews/make.sh                       all of them
#   assets/themes/previews/make.sh ceramic default-dark  only these
#
# It needs Xvfb, xdotool and ImageMagick, a driver for Vulkan (such as lavapipe of Mesa), and what ./build.sh has built, or
# programs in the folder that BYO_BIN says. Nothing of whoever runs it is in the pictures, as it has a home folder of its
# own. With what assets/nudge/fetch.sh gets, themes that have images look as they do with these.
#
# WAIT is how many seconds the desktop gets to draw everything once the window is there. 4 is enough on most computers.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
bin=${BYO_BIN:-$root/target/$(cat "$root/target/byo-profile" 2>/dev/null || echo debug)}

# In logical pixels: the picture, and how much of the desktop is above and at the left of the window. The window goes
# on below the picture. There are two pixels for each.
width=256 height=160 margin=14
scale=2
# Larger files get fewer colors.
most=40000

for program in Xvfb xdotool; do
  command -v $program >/dev/null || { echo "Please install $program." >&2; exit 1; }
done
# Version 7 of ImageMagick has only one program.
if command -v magick >/dev/null; then
  convert="magick" import="magick import"
elif command -v convert >/dev/null && command -v import >/dev/null; then
  convert="convert" import="import"
else
  echo "Please install ImageMagick." >&2
  exit 1
fi
if [ ! -x "$bin/byo-orchestrator" ]; then
  echo "There are no programs in $bin. Please run ./build.sh first, or say where they are with BYO_BIN." >&2
  exit 1
fi

if [ $# -eq 0 ]; then
  set -- default-light default-dark
  for file in "$here"/../*.toml; do
    file=${file##*/}
    set -- "$@" "${file%.toml}"
  done
fi

work=$(mktemp -d)
screen= desktop=
stop_desktop() {
  [ -n "$desktop" ] || return 0
  # The orchestrator ends all others.
  kill "$desktop" 2>/dev/null || true
  for _ in $(seq 50); do
    kill -0 "$desktop" 2>/dev/null || break
    sleep 0.2
  done
  kill -9 "$desktop" 2>/dev/null || true
  wait "$desktop" 2>/dev/null || true
  desktop=
}
clean() {
  stop_desktop
  [ -z "$screen" ] || kill "$screen" 2>/dev/null || true
  rm -rf "$work"
}
trap clean EXIT
trap 'exit 1' INT TERM

mkdir -p "$work/home" "$work/data/byo-os" "$work/cache"
mkdir -m 700 "$work/run"
ln -s "$root/assets/themes" "$work/data/byo-os/themes"
[ ! -d "$root/assets/nudge/themes" ] || ln -s "$root/assets/nudge/themes" "$work/data/byo-os/theme-images"

unset WAYLAND_DISPLAY WAYLAND_SOCKET XDG_SESSION_TYPE BYO_SESSION
# Fonts that themes were made for, if they are installed
fonts=${XDG_DATA_HOME:-$HOME/.local/share}/byo/fonts
mkdir -p "$work/data/byo"
[ -d "$fonts" ] && ln -s "$fonts" "$work/data/byo/fonts"
export HOME=$work/home XDG_DATA_HOME=$work/data XDG_CACHE_HOME=$work/cache XDG_RUNTIME_DIR=$work/run
export XDG_CONFIG_HOME=$work/config XDG_DATA_DIRS=/usr/local/share:/usr/share XDG_CURRENT_DESKTOP=BYO
# None of the person's own programs should be asked for anything.
export DBUS_SESSION_BUS_ADDRESS=unix:path=$work/none
export PATH=$bin:$PATH LANG=C.UTF-8 NO_COLOR=1 RUST_LOG=${RUST_LOG:-warn}
export BYO_ASSETS=$root/assets BYO_CONFIG=$work/system.toml WINIT_X11_SCALE_FACTOR=$scale

# Only what draws something, with the rules that it always has
awk 'BEGIN { RS = ""; ORS = "\n\n" }
  /(^|\n)name = "(compositor|settings|controls|text|windows|icons|desktop)"/' \
  "$root/system/orchestrator/config/system.toml" |
  sed 's/"cargo run -p \(byo-[a-z-]*\)"/"\1"/' >"$BYO_CONFIG"
cat >>"$BYO_CONFIG" <<EOF

[[process]]
name = "demo"
command = "bash"
args = ['$here/demo.sh', '$work/place', '$((width - 2 * margin))', '$((height + 60))']
EOF

# The window of the compositor is 1280 x 720 without --fullscreen.
Xvfb -displayfd 3 -screen 0 $((1280 * scale))x$((720 * scale))x24 -nolisten tcp 3>"$work/display" 2>/dev/null &
screen=$!
for _ in $(seq 50); do
  [ ! -s "$work/display" ] || break
  sleep 0.2
done
[ -s "$work/display" ] || { echo "Xvfb doesn't start." >&2; exit 1; }
DISPLAY=:$(cat "$work/display")
export DISPLAY

# take <name>
take() {
  local name=$1 theme=$1 scheme=light x y colors
  case $name in
    default-light) theme= ;;
    default-dark) theme= scheme=dark ;;
    *) [ -f "$here/../$name.toml" ] || { echo "There is no theme $name." >&2; return 1; } ;;
  esac
  # Each has a desktop of its own, as windows keep some of what they had in the last theme.
  rm -rf "$XDG_CONFIG_HOME" "$work/place"
  mkdir -p "$XDG_CONFIG_HOME"
  byo-settings write appearance color-scheme "$scheme"
  byo-settings write appearance reduced-motion -bool true
  byo-settings write desktop icons -bool false
  [ -z "$theme" ] || byo-settings write appearance theme "$theme"
  byo-orchestrator >"$work/log" 2>&1 </dev/null &
  desktop=$!
  for _ in $(seq 120); do
    [ ! -s "$work/place" ] || break
    kill -0 $desktop 2>/dev/null || break
    sleep 0.5
  done
  if [ ! -s "$work/place" ]; then
    echo "The window for $name didn't come up:" >&2
    tail -n 20 "$work/log" >&2
    return 1
  fi
  # Nobody else gives it the focus here. The pointer should be on nothing.
  xdotool search --onlyvisible --name 'BYO/OS' windowfocus >/dev/null 2>&1 || true
  xdotool mousemove $((1000 * scale)) $((600 * scale))
  sleep "${WAIT:-4}"
  read -r x y <"$work/place"
  # Its place has fractions, and pixels don't.
  x=$(awk "BEGIN { printf \"%d\", ($x - $margin) * $scale + 0.5 }")
  y=$(awk "BEGIN { printf \"%d\", ($y - $margin) * $scale + 0.5 }")
  $import -window root "$work/all.png" || return 1
  stop_desktop
  for colors in 256 128 64 32; do
    $convert "$work/all.png" -crop "$((width * scale))x$((height * scale))+$x+$y" +repage -strip \
      +dither -colors $colors -define png:compression-level=9 -define png:exclude-chunks=date,time \
      "PNG8:$work/small.png" || return 1
    [ "$(wc -c <"$work/small.png")" -gt $most ] || break
  done
  mv "$work/small.png" "$here/$name.png"
  echo "$name.png: $(($(wc -c <"$here/$name.png") / 1024)) KB"
}

failed=
for name; do
  take "$name" || failed="$failed $name"
  stop_desktop
done
[ -z "$failed" ] || { echo "Not made:$failed" >&2; exit 1; }
