#!/bin/sh
# Build what is loaded into apps with GTK 3 and 4: build.sh <folder>. That is GTK_PATH for GTK 4, and
# byo-gtk3.so in it one of the GTK_MODULES. See ../TOOLKITS.md.
set -e
to=$1
here=$(dirname "$0")
xml=$here/../../wayland/protocols/byo-window-controls-v1.xml
mkdir -p "$to"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
wayland-scanner client-header "$xml" "$work/byo-window-controls-v1-client-protocol.h"
wayland-scanner private-code "$xml" "$work/protocol.c"
build() {
  # shellcheck disable=SC2046
  ${CC:-cc} -shared -fPIC -O2 -Wall -fvisibility=hidden -I"$work" "$here/controls.c" "$work/protocol.c" \
    $(pkg-config --cflags --libs "$1" wayland-client gmodule-2.0) -o "$2"
}
if pkg-config --exists gtk+-wayland-3.0; then
  build gtk+-wayland-3.0 "$to/libbyo-gtk3.so"
else
  echo "There is no GTK 3 to build for, so its apps have their own buttons"
fi
if pkg-config --exists gtk4-wayland; then
  mkdir -p "$to/4.0.0/immodules"
  build gtk4-wayland "$to/4.0.0/immodules/libbyo-gtk4.so"
else
  echo "There is no GTK 4 to build for, so its apps have their own buttons"
fi
