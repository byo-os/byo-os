#!/bin/bash
# Render our wallpapers that are scenes in Blender. They are in Settings > Desktop then, at “On This Computer”.
#
#   assets/wallpapers/blender/make.sh                all of them, 3840 x 2160
#   assets/wallpapers/blender/make.sh ducks clay     only these
#
# SIZE is another size, such as 5120x2880, SAMPLES how carefully light is traced, and OUT another folder. Each takes a few
# minutes, so only the scenes are in our repository. Blender 4.0 or newer can do it, but colors are best from 4.2 on. That of
# some distributions has no denoiser, so pictures are a bit grainy there unless SAMPLES is higher, and needs python3-numpy.
#
# Light and surfaces are photos from Poly Haven (CC0), which this gets into ~/.cache/byo-os/blender, about 150 MB for all. Letters
# that were filled with air are kept there, too.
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
  arches=evening-arches hexagons=hexagons neon=neon-sign balloons=foil-balloons pool=pool-day"
export BYO_PHOTOS=${XDG_CACHE_HOME:-$HOME/.cache}/byo-os/blender

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out" "$BYO_PHOTOS"

sum() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Gets the photos that a scene needs, unless they are there.
photos() {
  while read -r name path hash scenes; do
    [[ $name != "#"* && " $scenes " == *" $1 "* && ! -e $BYO_PHOTOS/$name ]] || continue
    echo "Downloading $name…"
    curl -fsSL --proto =https --retry 3 -o "$work/photo" "https://dl.polyhaven.org/file/ph-assets/$path"
    if [ "$(sum "$work/photo")" != "$hash" ]; then
      echo "$name isn’t the file that it was when this was written. Nothing was done with it." >&2
      exit 1
    fi
    mv "$work/photo" "$BYO_PHOTOS/$name"
  done <"$here/photos.txt"
}

for pair in $names; do
  scene=${pair%%=*} file=${pair#*=}.jpg
  [ $# -eq 0 ] || [[ " $* " == *" $scene "* ]] || continue
  photos "$scene"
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
