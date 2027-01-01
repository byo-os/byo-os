#!/bin/bash
# Render our wallpapers that are scenes in Blender. They are in Settings > Desktop then, at “On This Computer”.
#
#   assets/wallpapers/blender/make.sh                all of them, 3840 x 2160
#   assets/wallpapers/blender/make.sh ducks clay     only these
#
# SIZE is another size, such as 5120x2880, SAMPLES how carefully light is traced, and OUT another folder. Each takes a few
# minutes, so only the scenes are in our repository. Blender 4.0 or newer can do it. That of some distributions has no
# denoiser, so pictures are a bit grainy there unless SAMPLES is higher.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
size=${SIZE:-3840x2160}
out=${OUT:-${XDG_DATA_HOME:-$HOME/.local/share}/byo-os/wallpapers}
blender=${BLENDER:-$(command -v blender || echo /Applications/Blender.app/Contents/MacOS/Blender)}

if [ ! -x "$blender" ]; then
  echo "Please install Blender, or say where it is with BLENDER." >&2
  exit 1
fi
# The files with the names that people see
names="letters=toy-letters silk=silk-bands diorama=corner-office clay=clay-hills ducks=odd-duck marbles=marbles
  arches=evening-arches hexagons=hexagons"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"
for pair in $names; do
  scene=${pair%%=*} file=${pair#*=}.jpg
  [ $# -eq 0 ] || [[ " $* " == *" $scene "* ]] || continue
  echo "Rendering $file…"
  # It says a line for each tile.
  if ! "$blender" -b --factory-startup --python-exit-code 1 -P "$here/render.py" -- \
    "$work" "${size%x*}" "${size#*x}" "${SAMPLES:-256}" "$scene" >"$work/log" 2>&1; then
    tail -n 20 "$work/log" >&2
    exit 1
  fi
  # Nobody should see half a picture.
  mv "$work/$scene.jpg" "$out/$file"
done
