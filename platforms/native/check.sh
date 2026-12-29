#!/bin/sh
# Run from the workspace root on Linux.
set -eu
cargo build --locked -p byo-native --example trails_native
lib=$(realpath "${CARGO_TARGET_DIR:-target}/debug/examples")
tmp=$(mktemp -d)
trap 'rm -f "$tmp/static" "$tmp/shared"; rmdir "$tmp"' EXIT
cc -std=c11 -Wall -Wextra -Werror platforms/native/check.c "$lib/libtrails_native.a" -ldl -lpthread -lm -o "$tmp/static"
cc -std=c11 -Wall -Wextra -Werror platforms/native/check.c -L"$lib" -ltrails_native -o "$tmp/shared"
"$tmp/static"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" "$tmp/shared"
echo "Native static and shared checks passed"
