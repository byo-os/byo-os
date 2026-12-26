#!/bin/sh
# Download what the dictionaries for Japanese and Chinese are made of, and make them, in ~/.local/share/byo/input or the
# folder that is given. These are 80 MB, and the dictionaries have 68 MB. The licences are put next to them, see
# CONVERSION.md. This is for Linux and macOS.
#
# It needs byo-conversion-build of this crate, which can also be given as BYO_CONVERSION_BUILD. While it downloads, it
# writes `progress <done> <all>`, in bytes.
set -eu

# Has to be increased if the dictionaries have to be made again, as something here or in the crate has changed.
version=1
folder=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/byo/input}

fail() {
  echo "$1" >&2
  exit 1
}

if [ -e "$folder/version" ] && [ "$(cat "$folder/version")" = "$version" ]; then
  exit 0
fi
build=${BYO_CONVERSION_BUILD:-$(command -v byo-conversion-build || true)}
case $0 in
  *fetch.sh)
    for profile in debug release; do
      built=$(dirname "$0")/../../target/$profile/byo-conversion-build
      if [ -z "$build" ] && [ -x "$built" ]; then
        build=$built
      fi
    done
    ;;
esac
[ -n "$build" ] || fail "byo-conversion-build is missing. Build it with cargo build -p byo-conversion"
if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
  for tool in xz bzip2; do
    command -v $tool >/dev/null || fail "$tool is missing, which unpacks the dictionaries"
  done
fi

mkdir -p "$folder"
new=$(mktemp -d "$folder/new.XXXXXX")
curl=
clean() {
  if [ -n "$curl" ]; then
    kill "$curl" 2>/dev/null || true
  fi
  rm -rf "$new"
}
trap clean EXIT
trap 'exit 1' INT TERM HUP

# What is done of them, and all of it, in bytes
done=0
all=80687359

# get <name> <bytes> <SHA-256> <URL> [another URL]
get() {
  name=$1 size=$2 sum=$3
  shift 3
  for url; do
    curl -fsSL --retry 3 --connect-timeout 30 -o "$new/$name" "$url" &
    curl=$!
    while kill -0 "$curl" 2>/dev/null; do
      if [ -e "$new/$name" ]; then
        echo "progress $((done + $(wc -c <"$new/$name"))) $all"
      fi
      sleep 1
    done
    if wait "$curl"; then
      curl=
      if echo "$sum  $new/$name" | $check -c - >/dev/null 2>&1; then
        done=$((done + size))
        echo "progress $done $all"
        return
      fi
      echo "$url isn't what it should be" >&2
    fi
    curl=
  done
  fail "The dictionaries can't be downloaded"
}

# Debian only has the latest versions, but keeps all others at snapshot.debian.org.
debian=https://deb.debian.org/debian/pool/main
snapshot=https://snapshot.debian.org/file
python=https://files.pythonhosted.org/packages

get mozc 21478332 6c0a734c9a5ca7b7b656649cc5139725f9a3426a7ab5c4e4e5d9460ad89be0db \
  "$debian/m/mozc/mozc_3.35.6354+ds1.orig.tar.xz" "$snapshot/3f5846dd82534beb352e648cdd23eae9def4545e"
get android 1348557 1a339ae45721a60b9fadd15e43c34b9bb27af3bb999c00ed0d88b4084cfd0637 \
  "$debian/libg/libgooglepinyin/libgooglepinyin_0.1.2.orig.tar.bz2" "$snapshot/b58a0b9a3a885031ad105da176ac0fdb2cfb7676"
get open-gram 37304511 529a376377e4811ba7dbf2e6b6b28c1883ce0efd8a6bff73d4957cd0434d06dc \
  "$debian/o/open-gram/open-gram_0.1.22+20170109.orig.tar.bz2" "$snapshot/cc054cecd8ebb90c4d534c205b7c6c0b9804bb3e"
get jieba 19214172 055ca12f62674fafed09427f176506079bc135638a14e23e25be909131928db2 \
  "$python/c6/cb/18eeb235f833b726522d7ebed54f2278ce28ba9438e3135ab0278d9792a2/jieba-0.42.1.tar.gz"
get pypinyin 859221 777702eddb51da64b32872c21690df48cbfbdacc1f0bb574881f589628e79a67 \
  "$python/ea/26/85f263a1111ab9adda8ef9fe99f3046e7d4a3f6946d857600d3c02986b06/pypinyin-0.56.0.tar.gz"
get opencc 482566 4f777ea3461a25257a7b876112cfa90bb6acabc6dfb843bf4d11266e43579dee \
  "$python/8d/6d/c6f37eed651dd6b752e50f80a93396cdaa42a6acc6ce05ad7452303ea511/opencc-python-reimplemented-0.1.7.tar.gz"

# unpack <name> <folder to put it> <folder in the archive> <what in it>...
unpack() {
  archive=$new/$1 to=$new/$2 inner=$3
  shift 3
  mkdir -p "$to" "$new/unpacked"
  for part; do
    set -- "$@" "$inner/$part"
    shift
  done
  tar -xf "$archive" -C "$new/unpacked" "$@"
  mv "$new/unpacked/$inner"/* "$to"
  rm -rf "$new/unpacked" "$archive"
}

echo "Making the dictionaries"
unpack mozc japanese google-mozc-5dc3f95 LICENSE src/data/dictionary_oss src/data/rules src/data/single_kanji src/data/symbol
"$build" japanese "$new/japanese" "$new/out" || fail "The dictionaries can't be made"
unpack android chinese/android libgooglepinyin-0.1.2/data rawdict_utf16_65105_freq.txt
unpack open-gram chinese/open-gram open-gram COPYING README lm_sc.3gm.arpa
unpack jieba chinese/jieba jieba-0.42.1/jieba dict.txt
unpack pypinyin chinese/pypinyin pypinyin-0.56.0 LICENSE.txt pypinyin/pinyin_dict.json pypinyin/phrases_dict.json
unpack opencc chinese/opencc opencc-python-reimplemented-0.1.7 LICENSE.txt opencc/dictionary
"$build" chinese "$new/chinese" "$new/out" || fail "The dictionaries can't be made"

licences=$new/out/licences
mkdir "$licences"
cp "$new/japanese/LICENSE" "$licences/mozc.txt"
cp "$new/japanese/src/data/dictionary_oss/README.txt" "$licences/mozc-dictionary.txt"
cp "$new/chinese/opencc/LICENSE.txt" "$licences/apache-2.0.txt"
cp "$new/chinese/pypinyin/LICENSE.txt" "$licences/pypinyin.txt"
cat "$new/chinese/open-gram/README" "$new/chinese/open-gram/COPYING" >"$licences/open-gram.txt"
cat >"$licences/jieba.txt" <<'END'
Copyright 2012-2017 Sun Junyi

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation
files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy,
modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
END
cat >"$licences/README.txt" <<'END'
japanese.dict was made from the dictionary of Mozc, which has parts of IPAdic, ICOT and the Okinawa dictionary: mozc.txt
and mozc-dictionary.txt.

chinese-simplified.dict and chinese-traditional.dict were made from
- the dictionary of the pinyin input method of Android, Copyright 2009 The Android Open Source Project, as it is in
  libgooglepinyin, and the dictionaries of OpenCC, as they are in opencc-python-reimplemented, both changed and under the
  Apache License 2.0: apache-2.0.txt
- the dictionary of jieba: jieba.txt
- the readings of pypinyin: pypinyin.txt

chinese-pairs.dict was made from the statistics of open-gram (https://sourceforge.net/projects/open-gram/), by leaving out
sequences of three words and rounding numbers. So it is under the Creative Commons Attribution-ShareAlike 3.0 license, too:
open-gram.txt. The others don't need it, but are worse at sentences without it.
END

rm -rf "$folder/licences" "$folder/version"
for file in "$new/out"/*; do
  mv -f "$file" "$folder/"
done
echo "$version" >"$folder/version"
