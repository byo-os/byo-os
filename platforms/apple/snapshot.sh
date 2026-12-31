#!/bin/sh
set -eu
here=$(dirname "$0")
out=target/apple
TEST_HOME=$(mktemp -d)
export TEST_HOME
trap 'python3 -c "import os,shutil; shutil.rmtree(os.environ[\"TEST_HOME\"])"' EXIT
xcrun swiftc -D SNAPSHOT -parse-as-library -swift-version 5 -import-objc-header "$here/Apple.h" "$here"/*.swift target/debug/libbyo_apple.a -o "$out/snapshot"
"$out/snapshot" "$out" "$@"
