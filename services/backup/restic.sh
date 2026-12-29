# Download restic into ~/.local/share/byo/restic-<version>. This is for Linux and macOS, and for `sh -c`.
#
# While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only there once all of it is, and the
# checksum is right. The checksums are those of the file SHA256SUMS of the release.
set -eu

version=0.20.0

fail() {
  echo "$1" >&2
  exit 1
}

case "$(uname -s) $(uname -m)" in
  "Linux x86_64")
    name=linux_amd64 all=12639573
    sum=0ccd9fa7885074a24603b051e01bf9bd8b5e45d6a1791e9d9887e9e9372107f7
    ;;
  "Linux aarch64" | "Linux arm64")
    name=linux_arm64 all=11274882
    sum=1188daded239bccb5952a01d2ad33e77a0d3dc34f9d9fc1e7fdda618d44938ef
    ;;
  "Darwin x86_64")
    name=darwin_amd64 all=13119441
    sum=21f0070ef2bc6f3da2e33c070628e3e026e5237ba5fcddb1f9e0e8cabdd809d5
    ;;
  "Darwin arm64")
    name=darwin_arm64 all=12147949
    sum=0962c515acd9fb6937a658e9d8505200f72a6a0c6a2d334c0290b8002377dfb7
    ;;
  *) fail "restic isn’t available for this computer" ;;
esac
if [ "$(uname -s)" = Darwin ]; then
  check="shasum -a 256"
else
  check=sha256sum
fi
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"
command -v bzip2 >/dev/null || fail "Unpacking restic requires bzip2, which isn’t installed"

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

to=$new/restic.bz2
curl -fsSL --proto '=https' --retry 3 --connect-timeout 30 -o "$to" \
  "https://github.com/restic/restic/releases/download/v$version/restic_${version}_$name.bz2" &
curl=$!
while kill -0 "$curl" 2>/dev/null; do
  if [ -e "$to" ]; then
    echo "progress $(($(wc -c <"$to"))) $all"
  fi
  sleep 0.3
done
if ! wait "$curl"; then
  curl=
  fail "restic can’t be downloaded from github.com"
fi
curl=
echo "$sum  $to" | $check -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
echo "progress $all $all"

mkdir "$new/files"
bzip2 -dc "$to" >"$new/files/restic"
chmod 755 "$new/files" "$new/files/restic"
"$new/files/restic" version >/dev/null 2>&1 || fail "restic doesn’t run on this computer"
if [ -e "$data/restic-$version" ]; then
  mv "$data/restic-$version" "$new/old"
fi
mv "$new/files" "$data/restic-$version"
