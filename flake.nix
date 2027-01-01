# BYO/OS for Nix and NixOS. See distro/nix.
#
#   nix build github:byo-os/byo-os        the programs
#   nix build github:byo-os/byo-os#iso    a disc to try and install, which distro/build.sh nix also makes
{
  description = "A desktop whose programs talk to each other over their standard input and output";

  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      each = make: nixpkgs.lib.genAttrs systems (system: make nixpkgs.legacyPackages.${system});
      live =
        system:
        nixpkgs.lib.nixosSystem {
          inherit system;
          modules = [
            self.nixosModules.default
            ./distro/nix/live.nix
          ];
          specialArgs.source = self;
        };
    in
    {
      packages = each (pkgs: rec {
        default = byo-os;
        byo-os = pkgs.callPackage ./distro/nix/package.nix { revision = self.rev or ""; };
        iso = (live pkgs.stdenv.hostPlatform.system).config.system.build.isoImage;
      });
      nixosModules.default = {
        imports = [ ./distro/nix/module.nix ];
        config.nixpkgs.overlays = [ self.overlays.default ];
      };
      overlays.default = final: _: {
        byo-os = self.packages.${final.stdenv.hostPlatform.system}.default;
      };
      nixosConfigurations.live = live "x86_64-linux";
      formatter = each (pkgs: pkgs.nixfmt);
    };
}
