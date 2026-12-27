# Download Piper into ~/.local/share/byo/piper. This is for Linux, and for `sh -c`.
#
# While it downloads, it writes `progress <done> <all>`, in bytes. The folder is only there once all of it is, and the
# checksum is right. If there is an older one, it is replaced.
set -eu

version=2023.11.14-2

fail() {
  echo "$1" >&2
  exit 1
}

case $(uname -m) in
  x86_64)
    name=piper_linux_x86_64 all=26460462
    sum=a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992
    ;;
  aarch64 | arm64)
    name=piper_linux_aarch64 all=26004717
    sum=fea0fd2d87c54dbc7078d0f878289f404bd4d6eea6e7444a77835d1537ab88eb
    ;;
  *) fail "Piper isn’t available for this computer" ;;
esac
command -v curl >/dev/null || fail "Downloading requires curl, which isn’t installed"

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

to=$new/piper.tar.gz
curl -fsSL --proto '=https' --retry 3 --connect-timeout 30 -o "$to" \
  "https://github.com/rhasspy/piper/releases/download/$version/$name.tar.gz" &
curl=$!
while kill -0 "$curl" 2>/dev/null; do
  if [ -e "$to" ]; then
    echo "progress $(($(wc -c <"$to"))) $all"
  fi
  sleep 0.3
done
if ! wait "$curl"; then
  curl=
  fail "Piper can’t be downloaded from github.com"
fi
curl=
echo "$sum  $to" | sha256sum -c - >/dev/null 2>&1 || fail "The downloaded file is damaged: its checksum is wrong"
echo "progress $all $all"

mkdir "$new/files"
tar -xzf "$to" -C "$new/files"
[ -x "$new/files/piper/piper" ] || fail "The downloaded file doesn’t contain Piper"
if [ -e "$data/piper" ]; then
  mv "$data/piper" "$new/old"
fi
mv "$new/files/piper" "$data/piper"
