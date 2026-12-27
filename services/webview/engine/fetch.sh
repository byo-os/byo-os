#!/bin/sh
# Download the engine for websites, which is a release of Ladybird (https://ladybird.org), to
# ~/.local/share/byo/ladybird-<version>, or the folder that is given. The version has to be the one of the schema next to
# this file, as others speak another language. This is for Linux, and for macOS on Apple silicon.
#
# While it downloads, it writes `progress <done> <all>`, in bytes.
set -eu

version=2026.52.0
folder=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/byo/ladybird-$version}
packages=https://apt.ladybird.org/pool/main/l/ladybird
case $(uname -s)-$(uname -m) in
  Linux-x86_64)
    url=$packages/ladybird_$version-1~ubuntu24.04_amd64.deb
    sum=e1c109e171b4823e6c3787ed115e298590d44a332598a8ac2ab6bfda1a68c242
    ;;
  Linux-aarch64)
    url=$packages/ladybird_$version-1~ubuntu24.04_arm64.deb
    sum=0a2133b4fe84bca557b63e610fe57da60ed7a906261bb8a88b055843ae8c362a
    ;;
  Darwin-arm64)
    url=https://download.ladybird.org/macos/$version/ladybird-$version-macOS-arm64.dmg
    sum=7e20ada469e84aa1a3bc729f174030b9f7e64556cc5f8c784dd761d61cb770ff
    ;;
  *)
    echo "There is no Ladybird for $(uname -s) on $(uname -m)" >&2
    exit 1
    ;;
esac
case $(uname -s) in
  Darwin)
    hub=$folder/Ladybird.app/Contents/MacOS/ladybird-hub
    check="shasum -a 256"
    needs="macOS 14.4"
    ;;
  *)
    hub=$folder/libexec/ladybird-hub
    check=sha256sum
    needs="glibc 2.39"
    ;;
esac
if [ -x "$hub" ]; then
  exit 0
fi
mkdir -p "$(dirname "$folder")"
new=$(mktemp -d "$folder.XXXXXX")
is_open=
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  # The disk image on macOS. If it can't be closed, what is in it must not be removed.
  if [ -n "$is_open" ]; then
    hdiutil detach -quiet "$new/disk" || hdiutil detach -quiet -force "$new/disk" || return 0
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM
# Without an answer, nobody knows how much it is, but that is no reason not to try.
all=$(curl -fsSLI --connect-timeout 30 "$url" 2>/dev/null | tr -d '\r' |
  awk 'tolower($1) == "content-length:" { all = $2 } END { print all + 0 }')
curl -fsSL --retry 3 --connect-timeout 30 -o "$new/ladybird" "$url" &
curl=$!
while kill -0 "$curl" 2>/dev/null; do
  if [ "$all" -gt 0 ] && [ -e "$new/ladybird" ]; then
    echo "progress $(($(wc -c <"$new/ladybird"))) $all"
  fi
  sleep 1
done
if ! wait "$curl"; then
  curl=
  echo "It can't be downloaded from $(echo "$url" | cut -d / -f 3)" >&2
  exit 1
fi
curl=
if ! echo "$sum  $new/ladybird" | $check -c - >/dev/null 2>&1; then
  echo "What was downloaded isn't what it should be" >&2
  exit 1
fi
mkdir "$new/out"
if [ "$(uname -s)" = Darwin ]; then
  mkdir "$new/disk"
  hdiutil attach -quiet -readonly -nobrowse -noautoopen -mountpoint "$new/disk" "$new/ladybird"
  is_open=yes
  # This keeps what belongs to the signature.
  ditto "$new/disk/Ladybird.app" "$new/out/Ladybird.app"
  mv "$new/out" "$folder"
else
  # A .deb is an archive of `ar`, with one of `tar` in it.
  if command -v dpkg-deb >/dev/null; then
    dpkg-deb -x "$new/ladybird" "$new/out"
  else
    (cd "$new" && ar x ladybird)
    tar -xf "$new"/data.tar.* -C "$new/out"
  fi
  mv "$new/out/opt/ladybird" "$folder"
fi
"$hub" --version >&2 || {
  echo "It can't be started here. It needs $needs or newer" >&2
  rm -rf "$folder"
  exit 1
}
