#!/usr/bin/env bash
# Makes bindings/src/bindings.rs again, after types.txt or the version has changed.
set -euo pipefail
cd "$(dirname "$0")"
version=2.6.4
packages=$(mktemp -d)
trap 'rm -r "$packages"' EXIT
for name in Foundation InteractiveExperiences WinUI; do
  curl -fsSL -o "$packages/$name.zip" "https://www.nuget.org/api/v2/package/Microsoft.WindowsAppSDK.$name/$version"
  unzip -q "$packages/$name.zip" '*.winmd' -d "$packages/$name"
done
cargo run -p byo-winui-generate -- "$packages"
