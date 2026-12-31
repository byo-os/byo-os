#!/bin/sh
# Makes a static library of the Swift part of the host. Cargo calls this, see build.rs.
#
#   build.sh macos|ios-simulator|ios <library.a> [arm64|x86_64] [release|debug]
set -eu

if [ $# -lt 2 ]; then
    echo "usage: build.sh macos|ios-simulator|ios <library.a> [arm64|x86_64] [release|debug]" >&2
    exit 2
fi
arch=${3:-arm64}
case "$1" in
    macos)         sdk=macosx          target="$arch-apple-macos14.0"          own=Mac ;;
    ios-simulator) sdk=iphonesimulator target="$arch-apple-ios17.0-simulator" own=Phone ;;
    ios)           sdk=iphoneos        target="$arch-apple-ios17.0"           own=Phone ;;
    *) echo "build.sh: “$1” is none of macos, ios-simulator and ios" >&2; exit 2 ;;
esac
case "${4:-release}" in
    release) how=-O ;;
    debug)   how=-Onone ;;
    *) echo "build.sh: “$4” is neither release nor debug" >&2; exit 2 ;;
esac

out=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$(dirname "$0")"
# All in one module, so that there is one object with everything in it
exec xcrun --sdk "$sdk" swiftc \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" -target "$target" \
    -swift-version 5 $how -whole-module-optimization -parse-as-library \
    -module-name ByoHost -import-objc-header Host.h \
    -emit-library -static -o "$out" \
    App.swift Engine/*.swift Drawing/*.swift Widgets/*.swift "$own"/*.swift
