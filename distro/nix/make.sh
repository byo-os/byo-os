#!/bin/sh
# Make a disc for NixOS. build.sh runs this in the container of the Dockerfile next to it. With Nix on this computer, this is
# the same: nix build .#iso
set -eu
main() {
  [ ! -f /etc/extra-ca/all ] || export NIX_SSL_CERT_FILE=/etc/extra-ca/all
  target=iso
  [ "${ONLY:-}" != packages ] || target=default
  rm -rf /tmp/source
  mkdir -p /tmp/source
  # A flake has to be in a folder with nothing else in it, or all of that is copied into the store.
  tar -C /src -c --exclude=./target --exclude=./.git --exclude=./distro/out . | tar -C /tmp/source -x
  nix build --print-build-logs --out-link /work/result "path:/tmp/source#$target"
  if [ "$target" = iso ]; then
    cp -L /work/result/iso/*.iso /out/
  else
    echo "It is $(readlink /work/result) in the store of the container."
  fi
  [ -z "${OWNER:-}" ] || chown -R "$OWNER" /out
  exit 0
}
main
