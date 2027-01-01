# What the image for NixOS is made in. Nix gets the compiler and everything else by itself.
FROM nixos/nix:latest
# Certificates of a proxy, if there is one between here and the internet, see ../build.sh
COPY ca/ /etc/extra-ca/
COPY rust-toolchain.toml /tmp/
RUN for file in /etc/extra-ca/*.crt; do [ ! -f "$file" ] || cat "$file" >>/etc/extra-ca/all; done; \
  echo 'experimental-features = nix-command flakes' >>/etc/nix/nix.conf
