# Download files into a folder of their own in ~/.local/share/byo. This is for Linux and macOS, and for `sh -c`.
#
# files.sh <folder there> <bytes of all> [<SHA-256> <URL> <name>]...
#
# While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only there once all of them are, and all
# checksums are right. If there is an older one, it is replaced.
set -eu

fail() {
  echo "$1" >&2
  exit 1
}

data=${XDG_DATA_HOME:-$HOME/.local/share}/byo
folder=$data/$1 all=$2
shift 2

if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
fi
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"

mkdir -p "$(dirname "$folder")"
# Next to it, so that moving it is all or nothing
new=$(mktemp -d "$(dirname "$folder")/.new.XXXXXX")
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM HUP

mkdir "$new/files"
done=0
while [ $# -gt 0 ]; do
  sum=$1 url=$2 to=$new/files/$3
  shift 3
  mkdir -p "$(dirname "$to")"
  curl -fsSL --proto '=https' --retry 3 --connect-timeout 30 -o "$to" "$url" &
  curl=$!
  while kill -0 "$curl" 2>/dev/null; do
    if [ -e "$to" ]; then
      echo "progress $((done + $(wc -c <"$to"))) $all"
    fi
    sleep 0.3
  done
  if ! wait "$curl"; then
    curl=
    fail "The files can’t be downloaded from $(echo "$url" | cut -d / -f 3)"
  fi
  curl=
  echo "$sum  $to" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
  done=$((done + $(wc -c <"$to")))
done
echo "progress $done $all"

chmod 755 "$new/files"
if [ -e "$folder" ]; then
  mv "$folder" "$new/old"
fi
mv "$new/files" "$folder"
