# Download lists of common words into ~/.local/share/byo/words, for `byo-keyboard`. This is for Linux and macOS, and for `sh -c`.
#
# They are from the package wordfreq, as the project itself has it on PyPI, which is a zip file. Only its small lists are kept, and
# what it says about where they are from. While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only
# there once all of it is, and the checksum is right.
set -eu

version=3.1.1

fail() {
  echo "$1" >&2
  exit 1
}

all=56834549
sum=4b1c6ecffc6198be3396d5cf871c4423ca71c907c231348d352dd54d62b97473
url=https://files.pythonhosted.org/packages/24/61/62835c475d69872d30689f284497853fe33fe1d6dd18f57346d13305861d/wordfreq-3.1.1-py3-none-any.whl
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"
if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
fi

data=${XDG_DATA_HOME:-$HOME/.local/share}/byo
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

to=$new/words.zip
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
  fail "The lists of words can’t be downloaded from files.pythonhosted.org"
fi
curl=
echo "$sum  $to" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
echo "progress $all $all"

# Not everyone has the same programs for it. The tar of macOS can do this.
mkdir "$new/unpacked"
if command -v unzip >/dev/null; then
  unzip -q "$to" -d "$new/unpacked"
elif command -v bsdtar >/dev/null; then
  bsdtar -xf "$to" -C "$new/unpacked"
elif command -v python3 >/dev/null; then
  python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$to" "$new/unpacked"
else
  fail "Unpacking requires unzip, which isn’t installed"
fi >&2

mkdir "$new/files"
mv "$new/unpacked"/wordfreq/data/small_*.msgpack.gz "$new/files/" || fail "The downloaded file doesn’t contain lists of words"
cp "$new/unpacked/wordfreq-$version.dist-info/LICENSE.txt" "$new/files/LICENSE"
cp "$new/unpacked/wordfreq-$version.dist-info/METADATA" "$new/files/README"
echo "$version" >"$new/files/version"
if [ -e "$data/words" ]; then
  mv "$data/words" "$new/old"
fi
mv "$new/files" "$data/words"
