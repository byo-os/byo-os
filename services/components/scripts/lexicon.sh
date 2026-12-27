# Download a dictionary into a folder of its own in ~/.local/share/byo/lexicon, where `byo-dictionary` looks. This is for
# Linux and macOS, and for `sh -c`.
#
# lexicon.sh <id> <bytes of all> <files|zip|tar> <name> <from> <to> <license> <website> [<SHA-256> <URL>]...
#
# With `files`, the files are what is needed. With the others, there is one, with a folder in it. `from` and `to` are
# languages such as `en`. While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only there once all
# of it is, and all checksums are right. If there is an older one, it is replaced.
set -eu

fail() {
  echo "$1" >&2
  exit 1
}

lexicon=${XDG_DATA_HOME:-$HOME/.local/share}/byo/lexicon
folder=$lexicon/$1 all=$2 kind=$3
name=$4 from=$5 to=$6 license=$7 website=$8
shift 8

if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
fi
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"

mkdir -p "$lexicon"
# Next to it, so that moving it is all or nothing
new=$(mktemp -d "$lexicon/.new.XXXXXX")
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM HUP

mkdir "$new/files" "$new/unpacked"
done=0
while [ $# -gt 0 ]; do
  sum=$1 url=$2 file=$new/files/$(basename "$2")
  shift 2
  curl -fsSL --proto '=https' --retry 3 --connect-timeout 30 -o "$file" "$url" &
  curl=$!
  while kill -0 "$curl" 2>/dev/null; do
    if [ -e "$file" ]; then
      echo "progress $((done + $(wc -c <"$file"))) $all"
    fi
    sleep 0.3
  done
  if ! wait "$curl"; then
    curl=
    fail "The dictionary can’t be downloaded from $(echo "$url" | cut -d / -f 3)"
  fi
  curl=
  echo "$sum  $file" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
  done=$((done + $(wc -c <"$file")))
done
echo "progress $done $all"

# Not everyone has the same programs for it. The tar of macOS can do all of this.
unzip_it() {
  if command -v unzip >/dev/null; then
    unzip -q "$file" -d "$new/unpacked"
  elif command -v bsdtar >/dev/null; then
    bsdtar -xf "$file" -C "$new/unpacked"
  elif command -v python3 >/dev/null; then
    python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$file" "$new/unpacked"
  else
    fail "Unpacking requires unzip, which isn’t installed"
  fi
}

case $kind in
  files) result=$new/files ;;
  zip) unzip_it >&2 || fail "The dictionary can’t be unpacked" ;;
  tar) tar -xJf "$file" -C "$new/unpacked" >&2 || fail "The dictionary can’t be unpacked. This requires xz." ;;
esac
if [ "$kind" != files ]; then
  # All is in one folder there.
  result=
  for inside in "$new/unpacked"/*; do
    result=$inside
  done
  [ -d "$result" ] || fail "The dictionary can’t be unpacked"
fi

cat >"$result/about.toml" <<END
name = "$name"
from = "$from"
to = "$to"
license = "$license"
website = "$website"
END

chmod 755 "$result"
if [ -e "$folder" ]; then
  mv "$folder" "$new/old"
fi
mv "$result" "$folder"
