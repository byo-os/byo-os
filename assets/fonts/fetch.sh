#!/bin/sh
# Get the fonts for emoji, symbols and the scripts that the fonts here don't have. They
# are too large for the repository (70 MB). Without them, those characters look the way
# that the system's fonts make them, if it has any.
#
#   assets/fonts/fetch.sh [directory]
#
# All are under the SIL Open Font License, see LICENSE-Noto.txt.
set -eu

dir=${1:-$(dirname "$0")/noto}
fonts=https://raw.githubusercontent.com/google/fonts/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl
# A release, as commits of theirs can be gone later
emoji=https://raw.githubusercontent.com/googlefonts/noto-emoji/v2.051/fonts
# The one that Google Fonts has of version 3.100 and later joins letters wrongly, as rules were lost when Latin letters
# were added to it. This is the same version without those. See VERTICAL.md of the compositor.
noto=https://raw.githubusercontent.com/notofonts/notofonts.github.io/noto-monthly-release-2027.01.01/fonts

if command -v sha256sum >/dev/null; then sum=sha256sum; else sum="shasum -a 256"; fi
mkdir -p "$dir"
missing=

while read -r hash name url; do
  file=$dir/$name
  if [ -f "$file" ] && echo "$hash  $file" | $sum -c - >/dev/null 2>&1; then
    continue
  fi
  echo "$name"
  case $url in
    emoji/*) url=$emoji/${url#emoji/} ;;
    noto/*) url=$noto/${url#noto/} ;;
    *) url=$fonts/$url ;;
  esac
  # The others don't have to wait until this one can be had again.
  if ! curl -fsSL --retry 3 -o "$file.part" "$url"; then
    missing="$missing $name"
  elif ! echo "$hash  $file.part" | $sum -c - >/dev/null 2>&1; then
    echo "$name isn't what it should be" >&2
    missing="$missing $name"
  else
    mv "$file.part" "$file"
  fi
  rm -f "$file.part"
done <<END
72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b NotoColorEmoji.ttf emoji/NotoColorEmoji.ttf
63111b5b2e074dd48cc67692e0a2726d86ee94c1c37fe8598257b7b4e87e869e NotoSansArabic.ttf notosansarabic/NotoSansArabic%5Bwdth,wght%5D.ttf
0870908d8318435a5daf1cd280ae15063f990cd9ad60f3e94c734ce9e1ffef71 NotoSansArmenian.ttf notosansarmenian/NotoSansArmenian%5Bwdth,wght%5D.ttf
dcd42978094e584a849c84a51450eeac40c8826057d566ea6d4b9627a403a05a NotoSansBengali.ttf notosansbengali/NotoSansBengali%5Bwdth,wght%5D.ttf
14ec4af41f27482216d1c2229f417ff9b1425e1babb014e57d1d40d03229853e NotoSansDevanagari.ttf notosansdevanagari/NotoSansDevanagari%5Bwdth,wght%5D.ttf
0dbccc00b22d180ebd6a4bd8a733918a29e709fa6798023adc3e6cd40da65077 NotoSansEthiopic.ttf notosansethiopic/NotoSansEthiopic%5Bwdth,wght%5D.ttf
dc591156f36842d38996c4a7a17fee9bb58e45da3e2cac7a31b7d33de700adb9 NotoSansGeorgian.ttf notosansgeorgian/NotoSansGeorgian%5Bwdth,wght%5D.ttf
9901d8552f1dd5d2c50dbd4caa6f6e174e74e8264f06594ab259ae6e7b1ac428 NotoSansGujarati.ttf notosansgujarati/NotoSansGujarati%5Bwdth,wght%5D.ttf
1e6f728fa620e566f842d81e220265813faa12771214765d289c98e035adc5f2 NotoSansGurmukhi.ttf notosansgurmukhi/NotoSansGurmukhi%5Bwdth,wght%5D.ttf
7ef36a2c3593758cdb622e1bdef4f84523e92fbc3ccc667438dd80ff54c2de88 NotoSansHebrew.ttf notosanshebrew/NotoSansHebrew%5Bwdth,wght%5D.ttf
c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f NotoSansJP.ttf notosansjp/NotoSansJP%5Bwght%5D.ttf
194018e6b2b293a7964f037b25c0249ce1418bc9ab3c971060a03aa57861e252 NotoSansKR.ttf notosanskr/NotoSansKR%5Bwght%5D.ttf
cca4f3b3a8cb12fb261f1b43baf5d2f7f59d90fe123d41f0065ed3a183997ec9 NotoSansKannada.ttf notosanskannada/NotoSansKannada%5Bwdth,wght%5D.ttf
f37a8431a0c5d5ed2f81a767417546aca576a81fb7eff9c924d46aecf828f2ca NotoSansKhmer.ttf notosanskhmer/NotoSansKhmer%5Bwdth,wght%5D.ttf
9608b94603a82d09a8038946f9775242f99e3b3459b7f1e4d5b335b578cd7ab3 NotoSansLao.ttf notosanslao/NotoSansLao%5Bwdth,wght%5D.ttf
312e0e7c3cc15fa09eb42a8f749eeb246b593ed420e3c81aafe8d910c3a6fb56 NotoSansMalayalam.ttf notosansmalayalam/NotoSansMalayalam%5Bwdth,wght%5D.ttf
3f495fe933c06786e4d5f6d86b8ee70b6753a68ee3b9d87528726de0f6e2c47d NotoSansMath.ttf notosansmath/NotoSansMath-Regular.ttf
2986e50b7c66b7cbc42a0d82cc8143697a25ef56e134fe19adfd685c5f4ea57f NotoSansMongolian.ttf noto/NotoSansMongolian/unhinted/ttf/NotoSansMongolian-Regular.ttf
7abbbfbe2514105d7ce94937aee3feb2ba89b73a256c8b77b5866bd9b83e32ec NotoSansMyanmar.ttf notosansmyanmar/NotoSansMyanmar%5Bwdth,wght%5D.ttf
910342275d619081b896b4ed25fd9ad6ff320c25591b810de1fcc4beb153ba82 NotoSansOriya.ttf notosansoriya/NotoSansOriya%5Bwdth,wght%5D.ttf
a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da NotoSansSC.ttf notosanssc/NotoSansSC%5Bwght%5D.ttf
9bd93e407a278075be403324063bc94a7e306c44de4df81214e932330c22eecf NotoSansSinhala.ttf notosanssinhala/NotoSansSinhala%5Bwdth,wght%5D.ttf
f7e7e04b4a24b6c78893d50cbfd2b2f6cae49617ab047bfef668d252adb128f7 NotoSansSymbols.ttf notosanssymbols/NotoSansSymbols%5Bwght%5D.ttf
7d5fb73b7ca67a6798101741f5d280a3d016a56a197afcd4199dbb57b4b82a21 NotoSansSymbols2.ttf notosanssymbols2/NotoSansSymbols2-Regular.ttf
864727d210d54f2537bbe23b3a839436c3992af72de9322af5270897246bd44f NotoSansTC.ttf notosanstc/NotoSansTC%5Bwght%5D.ttf
aa3a9b321f4b0bb2c40203ffbde9af89713227866e0e13f76e5b9eeea727cf88 NotoSansTamil.ttf notosanstamil/NotoSansTamil%5Bwdth,wght%5D.ttf
e618af7bf999df192ed4f388eba2e563f2b5015034e9cbb317b5bd793bd7334d NotoSansTelugu.ttf notosanstelugu/NotoSansTelugu%5Bwdth,wght%5D.ttf
5a1c559bb539583c8a1fd99d1c5b9491e5e14478c9cd2bd0970d5c3096cc9ef8 NotoSansThai.ttf notosansthai/NotoSansThai%5Bwdth,wght%5D.ttf
END

if [ -n "$missing" ]; then
  echo "Couldn't get:$missing" >&2
  exit 1
fi
