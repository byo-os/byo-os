# Download the library of sherpa-onnx into ~/.local/share/byo/sherpa-onnx/<version>. This is for Linux and macOS, and for
# `sh -c`.
#
# It is from the package that the project itself has on PyPI, which is a zip file. While it downloads, it writes
# `progress <done> <all>`, in bytes. The folder is only there once all of it is, and the checksum is right. If there is an older
# version, it is replaced.
set -eu

# `services/dictation/src/sherpa.rs` has to fit exactly this one.
version=2.0.4

fail() {
  echo "$1" >&2
  exit 1
}

files=https://files.pythonhosted.org/packages
case "$(uname -s) $(uname -m)" in
  "Linux x86_64")
    all=11797675 end=so
    sum=085a997fd0d12f1b0dcc98c72dfeed8127be31d88399fb28122c524cb4585698
    url=$files/eb/49/72fc824414b42d3f0729f9b6ed7f43c1c506b085b0f927f6217ebcbe6c02/sherpa_onnx_core-2.0.4-py3-none-manylinux2014_x86_64.whl
    ;;
  "Linux aarch64")
    all=14456127 end=so
    sum=a3660eb06de68740740877fc9362ef871f2ea37f9bc4b9daf1b6309f5ede54a0
    url=$files/5a/70/2f2e7e829a55e445dd63ab1833e4fdb7853f22eb35d165dff7175356ffec/sherpa_onnx_core-2.0.4-py3-none-manylinux2014_aarch64.whl
    ;;
  "Darwin arm64")
    all=10553817 end=dylib
    sum=e5ee190b0ec1ffb00b8bacb1b4b3aed1ad6ae4d4d16b9a4f245244cfe9c18e4a
    url=$files/23/9b/28d6b76762ced68a3f90328b14117edece2e833f276526b4ef24a1d1197e/sherpa_onnx_core-2.0.4-py3-none-macosx_11_0_arm64.whl
    ;;
  "Darwin x86_64")
    all=11987278 end=dylib
    sum=aa987e6d3bc75b09608cb15b77d6310f5ca68e20c0ed0fd47cf973b1b3f852ca
    url=$files/45/a3/2f56430a1ee89285ff7777d340a1ea243cec3344e72d2c57b8987477fdb2/sherpa_onnx_core-2.0.4-py3-none-macosx_10_15_x86_64.whl
    ;;
  *) fail "sherpa-onnx isn’t available for this computer" ;;
esac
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

to=$new/sherpa-onnx.zip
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
  fail "sherpa-onnx can’t be downloaded from files.pythonhosted.org"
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

mkdir -p "$new/files/$version"
for name in sherpa-onnx-c-api onnxruntime; do
  file=$new/unpacked/sherpa_onnx/lib/lib$name.$end
  [ -f "$file" ] || fail "The downloaded file doesn’t contain sherpa-onnx"
  mv "$file" "$new/files/$version/"
done
if [ -e "$data/sherpa-onnx" ]; then
  mv "$data/sherpa-onnx" "$new/old"
fi
mv "$new/files" "$data/sherpa-onnx"
