#!/bin/bash
# Make the balloons of the start page again: 25 pictures of each letter, turned from the left to the right.
#
#   website/balloons/render.sh <environment.hdr>
#
# Needs Python with `bpy` and `shapely` (PYTHON says which one) and ImageMagick. The environment that was used is
# “Studio Small 09” by Sergej Majboroda, from Poly Haven (CC0): https://polyhaven.com/a/studio_small_09
# It takes about half an hour with 4 cores. SIZE and SAMPLES make it faster or better. OUT keeps what is in between.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
python=${PYTHON:-python3} out=${OUT:-$(mktemp -d)} size=${SIZE:-800} samples=${SAMPLES:-64}
light=$(realpath "$1")
mkdir -p "$out"
for letter in B Y O; do
  [ -f "$out/$letter.blend" ] || "$python" "$here/balloon.py" inflate $letter "$out/$letter.blend"
  "$python" "$here/balloon.py" render "$out/$letter.blend" "$out" "$light" 0 24 "$size" "$samples"
done
pictures=$here/../public/balloons
mkdir -p "$pictures"
for file in "$out"/?-??.png; do
  name=$(basename "$file" .png)
  convert "$file" -resize 720x720 -quality 84 -define webp:alpha-quality=90 -define webp:method=6 "$pictures/$name.webp"
done
"$python" - "$out" "$here/../src/data/knots.json" <<'END'
import json, sys
all_ = {n: [p for _, p in sorted(json.load(open(f"{sys.argv[1]}/{n}-00.json")).items(), key=lambda i: int(i[0]))] for n in "BYO"}
json.dump(all_, open(sys.argv[2], "w"))
END
