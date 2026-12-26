#!/bin/sh
# Download the engine of the browser, which is a release of Ladybird (https://ladybird.org), to
# ~/.local/share/byo/ladybird-<version>, or the folder that is given. The version has to be the one of the schema next to
# this file, as others speak another language.
set -eu

version=2026.52.0
folder=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/byo/ladybird-$version}
case $(uname -m) in
  x86_64)
    arch=amd64
    sum=e1c109e171b4823e6c3787ed115e298590d44a332598a8ac2ab6bfda1a68c242
    ;;
  aarch64)
    arch=arm64
    sum=0a2133b4fe84bca557b63e610fe57da60ed7a906261bb8a88b055843ae8c362a
    ;;
  *)
    echo "There is no Ladybird for $(uname -m)" >&2
    exit 1
    ;;
esac
hub=$folder/libexec/ladybird-hub
if [ -x "$hub" ]; then
  exit 0
fi
mkdir -p "$(dirname "$folder")"
new=$(mktemp -d "$folder.XXXXXX")
trap 'rm -rf "$new"' EXIT INT TERM
url=https://apt.ladybird.org/pool/main/l/ladybird/ladybird_$version-1~ubuntu24.04_$arch.deb
curl -fsSL --retry 3 -o "$new/ladybird.deb" "$url"
if ! echo "$sum  $new/ladybird.deb" | sha256sum -c - >/dev/null 2>&1; then
  echo "What was downloaded isn't what it should be" >&2
  exit 1
fi
# A .deb is an archive of `ar`, with one of `tar` in it.
mkdir "$new/out"
if command -v dpkg-deb >/dev/null; then
  dpkg-deb -x "$new/ladybird.deb" "$new/out"
else
  (cd "$new" && ar x ladybird.deb)
  tar -xf "$new"/data.tar.* -C "$new/out"
fi
mv "$new/out/opt/ladybird" "$folder"
"$hub" --version >&2 || {
  echo "It can't be started here. It needs glibc 2.39 or newer" >&2
  rm -rf "$folder"
  exit 1
}
