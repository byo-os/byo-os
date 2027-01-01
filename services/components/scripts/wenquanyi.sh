# Download WenQuanYi Bitmap Song into ~/.local/share/byo/fonts/wenquanyi. This is for Linux and macOS, and for `sh -c`.
#
# While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only there once all of it is, and the
# checksum is right. If there is an older one, it is replaced.
set -eu

url=https://downloads.sourceforge.net/project/wqy/wqy-bitmapfont/1.0.0-RC1/wqy-bitmapsong-pcf-1.0.0-RC1.tar.gz
sum=d2ebf091151bbc9d2b7a64e794ff1d12546368155dea2ba435805313f0933bbb
all=4041184

fail() {
  echo "$1" >&2
  exit 1
}

if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
fi
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"

data=${XDG_DATA_HOME:-$HOME/.local/share}/byo/fonts
mkdir -p "$data"
# Next to it, so that moving it is all or nothing
new=$(mktemp -d "$data/.new.XXXXXX")
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM HUP

to=$new/song.tar.gz
# It sends us on to a server near here.
curl -fsSL --proto '=https' --retry 3 --connect-timeout 30 -o "$to" "$url" &
curl=$!
while kill -0 "$curl" 2>/dev/null; do
  if [ -e "$to" ]; then
    echo "progress $(($(wc -c <"$to"))) $all"
  fi
  sleep 0.3
done
if ! wait "$curl"; then
  curl=
  fail "WenQuanYi Bitmap Song can’t be downloaded from sourceforge.net"
fi
curl=
echo "$sum  $to" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
echo "progress $all $all"

mkdir "$new/files"
# Only the sizes that the compositor uses, and what the license wants to be there
tar --no-same-owner -xzf "$to" -C "$new/files" wqy-bitmapsong/wenquanyi_10pt.pcf wqy-bitmapsong/wenquanyi_13px.pcf \
  wqy-bitmapsong/wenquanyi_11pt.pcf wqy-bitmapsong/COPYING wqy-bitmapsong/README wqy-bitmapsong/AUTHORS
chmod 755 "$new/files/wqy-bitmapsong"
if [ -e "$data/wenquanyi" ]; then
  mv "$data/wenquanyi" "$new/old"
fi
mv "$new/files/wqy-bitmapsong" "$data/wenquanyi"
