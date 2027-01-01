# A disc that one can try BYO/OS from, and install NixOS with it. What distro/LIVE.md says holds here, too, but all of it is
# written down here instead of being done while it starts.
{
  lib,
  modulesPath,
  pkgs,
  source,
  ...
}:
let
  name = "BYO/OS";
  user = "live";
in
{
  imports = [ "${modulesPath}/installer/cd-dvd/installation-cd-base.nix" ];

  services.byo-os = {
    enable = true;
    inherit user;
    settings."50-live" = {
      remove = [ "lock" ];
      process = [
        {
          name = "installer";
          command = "byo-installer";
        }
      ];
    };
  };
  # If the session ends, it begins again.
  services.greetd.settings.default_session = {
    command = "byo-session";
    inherit user;
  };

  users.users.${user} = {
    isNormalUser = true;
    description = "Live User";
    initialHashedPassword = "";
    extraGroups = [
      "wheel"
      "networkmanager"
      "video"
    ];
  };
  security.sudo.wheelNeedsPassword = false;
  security.polkit.extraConfig = ''
    polkit.addRule(function (action, subject) {
      if (subject.user === "${user}" && subject.local) return polkit.Result.YES;
    });
  '';
  systemd.tmpfiles.rules = [
    "d /run/byo-os 0755 root root -"
    "f /run/byo-os/live 0644 root root -"
  ];
  systemd.sleep.settings.Sleep.AllowSuspend = false;

  # What the installer puts into the new system
  environment.etc."byo-os-source".source = source;

  networking.hostName = "byo";
  system.nixos.distroName = name;
  image.baseName = lib.mkForce "byo-os-nixos-${pkgs.stdenv.hostPlatform.linuxArch}";
  isoImage.volumeID = lib.mkForce "BYO_OS";
  isoImage.squashfsCompression = "zstd -Xcompression-level 15";
}
