#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
xcrun clang -Wall -Wextra -O2 -Iplatforms/apple platforms/apple/tools/measure.c \
    target/debug/libbyo_apple.a -o target/apple/measure -Wl,-dead_strip \
    -framework Security -framework CoreFoundation -framework SystemConfiguration \
    -framework Foundation -framework AudioToolbox -framework CoreAudio \
    -lc++ -lz -liconv -lresolv
target/apple/measure
