#!/bin/sh
# Get letters in whole pixels for small text on screens with few colors (22 MB), from https://github.com/byo-os/tuned-fonts.
# They aren't in this repository. Everything works without them, but small letters without smooth edges are less good.
#
#   assets/fonts/fetch-tuned.sh              the version that is known to work
#   assets/fonts/fetch-tuned.sh <checkout>   what is in a checkout of byo-os/tuned-fonts
set -eu

dir=$(cd "$(dirname "$0")" && pwd)/tuned
# If this changes, `tuned` in distro/nix/package.nix needs another hash, too.
commit=5d52fd4725edbbb9a8c8d3db2c1d3d0a37131212
# Of all files in there. The checkout that one works on has another one.
known=4413355c0840047fa3ac839e7f83a2ac963b709623ad6cf49543d83c799f3405

if command -v sha256sum >/dev/null; then sum=sha256sum; else sum="shasum -a 256"; fi
# The same for the same files, as archives of GitHub can be packed in another way one day
sum_of() {
  (cd "$1" && find . -type f | LC_ALL=C sort | while read -r file; do $sum "$file"; done | $sum | cut -d' ' -f1)
}

new=$dir.new
trap 'rm -rf "$new"' EXIT
rm -rf "$new"
mkdir -p "$new"
if [ $# -gt 0 ]; then
  cp -R "$1/tuned/." "$new"
else
  if [ -d "$dir" ] && [ "$(sum_of "$dir")" = "$known" ]; then exit; fi
  curl -fsSL --retry 3 "https://github.com/byo-os/tuned-fonts/archive/$commit.tar.gz" |
    tar -xz -C "$new" --strip-components=2 "tuned-fonts-$commit/tuned"
  if [ "$(sum_of "$new")" != "$known" ]; then
    echo "The tuned letters aren't what they should be" >&2
    exit 1
  fi
fi
rm -rf "$dir"
mv "$new" "$dir"
