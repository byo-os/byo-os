# Download a dictionary for spelling into ~/.local/share/byo/dictionaries, where the text daemon looks. They are those of
# LibreOffice, as they were at one commit. The licenses are put next to them. This is for Linux and macOS, and for `sh -c`.
#
# dictionary.sh <name> <bytes of all> [<SHA-256> <path there>]...
#
# The first is the .aff, the second the .dic, and the others are about the license. While it downloads, it writes
# `progress <done> <all>`, in bytes.
set -eu

from=https://raw.githubusercontent.com/LibreOffice/dictionaries/79195b017e6d70151337856c59e7d13d311d6630
folder=${XDG_DATA_HOME:-$HOME/.local/share}/byo/dictionaries
name=$1 all=$2
shift 2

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

mkdir -p "$folder/licenses"
# Next to them, so that moving them is all or nothing
new=$(mktemp -d "$folder/licenses/.new.XXXXXX")
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM HUP

mkdir "$new/licenses"
done=0
number=0
while [ $# -gt 0 ]; do
  sum=$1 path=$2
  shift 2
  number=$((number + 1))
  case $number in
    1) to=$new/$name.aff ;;
    2) to=$new/$name.dic ;;
    *) to=$new/licenses/$(basename "$path") ;;
  esac
  curl -fsSL --retry 3 --connect-timeout 30 -o "$to" "$from/$path" &
  curl=$!
  while kill -0 "$curl" 2>/dev/null; do
    if [ -e "$to" ]; then
      echo "progress $((done + $(wc -c <"$to"))) $all"
    fi
    sleep 0.3
  done
  if ! wait "$curl"; then
    curl=
    fail "The dictionary can’t be downloaded from raw.githubusercontent.com"
  fi
  curl=
  echo "$sum  $to" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
  done=$((done + $(wc -c <"$to")))
done
echo "progress $done $all"

rm -rf "$folder/licenses/$name"
mv "$new/licenses" "$folder/licenses/$name"
mv -f "$new/$name.aff" "$folder/"
# It counts once this is there.
mv -f "$new/$name.dic" "$folder/"
