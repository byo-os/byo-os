# `services.byo-os.enable = true` makes BYO/OS the desktop of a computer with NixOS, with our login screen.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.byo-os;

  # What our programs can use is in the same files for all distributions. Each [[component]] has the names of its packages.
  folder = ../../services/components/list;
  files = lib.filter (lib.hasSuffix ".toml") (lib.attrNames (builtins.readDir folder));
  entries = map (file: lib.importTOML (folder + "/${file}")) files;
  named = lib.filter (name: name != null) (map (entry: entry.packages.nix or null) entries);
  wanted = lib.subtractLists cfg.withoutComponents (lib.unique named);
  components = lib.filter (lib.meta.availableOn pkgs.stdenv.hostPlatform) (
    map (name: lib.getAttrFromPath (lib.splitString "." name) pkgs) wanted
  );

  toml = pkgs.formats.toml { };
  branding = pkgs.callPackage ./branding.nix { };
  keyboard = config.services.xserver.xkb;
  # Whoever shows our compositor only has the layout from these.
  start =
    program:
    "${pkgs.writeShellScript program ''
      export XKB_DEFAULT_LAYOUT=${lib.escapeShellArg keyboard.layout} XKB_DEFAULT_VARIANT=${lib.escapeShellArg keyboard.variant}
      exec ${cfg.package}/bin/${program}
    ''}";
in
{
  options.services.byo-os = {
    enable = lib.mkEnableOption "BYO/OS as the desktop";
    package = lib.mkPackageOption pkgs "byo-os" { };
    withoutComponents = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ "whisper-cpp" ];
      description = "Programs of others that our apps could use, but that shouldn't be installed";
    };
    settings = lib.mkOption {
      type = lib.types.attrsOf toml.type;
      default = { };
      example.night.remove = [ "wallpapers" ];
      description = "Files for /etc/byo-os/system.d, which change what runs";
    };
    user = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Who is logged in when the computer starts";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [
      cfg.package
      # The layouts that there are, for the settings and the installer
      pkgs.xkeyboard_config
      # The logo that os-release names
      branding
    ]
    ++ components;
    environment.pathsToLink = [
      "/share/byo-os"
      "/share/pixmaps"
      "/share/symbols"
      "/share/X11"
    ];
    environment.etc = lib.mapAttrs' (
      name: value: lib.nameValuePair "byo-os/system.d/${name}.toml" { source = toml.generate name value; }
    ) cfg.settings;
    services.displayManager.sessionPackages = [ cfg.package ];

    services.greetd = {
      enable = true;
      settings = {
        terminal.vt = lib.mkDefault 1;
        default_session = {
          command = lib.mkDefault (start "byo-greeter");
          user = lib.mkDefault "greeter";
        };
      }
      // lib.optionalAttrs (cfg.user != null) {
        initial_session = {
          command = start "byo-session";
          inherit (cfg) user;
        };
      };
    };
    systemd.tmpfiles.rules = [ "d /var/cache/byo-greeter 0750 greeter greeter -" ];
    security.pam.services.byo-lock = { };
    boot.plymouth = {
      enable = lib.mkDefault true;
      theme = lib.mkDefault branding.brand.ID;
      themePackages = [ branding ];
      # Show it at once, before the driver of the graphics card is there.
      extraConfig = "UseSimpledrm=1";
    };
    boot.loader.grub = {
      theme = lib.mkDefault "${branding}/share/grub/themes/${branding.brand.ID}";
      # NixOS has one as a default itself.
      splashImage = lib.mkOverride 900 null;
    };
    boot.kernelParams = [ "quiet" ];
    boot.consoleLogLevel = lib.mkDefault 3;
    system.nixos.distroName = lib.mkDefault branding.brand.NAME;
    # The installer shows these.
    system.nixos.extraOSReleaseArgs = {
      LOGO = lib.mkDefault "${branding.brand.ID}-logo";
      BYO_VERSION = branding.brand.VERSION;
      BYO_BASE = "NixOS ${config.system.nixos.release}";
    };

    fonts.packages = [ cfg.package ];
    hardware.graphics.enable = true;
    hardware.bluetooth.enable = lib.mkDefault true;
    networking.networkmanager.enable = lib.mkDefault true;
    security.polkit = {
      enable = true;
      # For what needs the rights of root, such as the installer
      enablePkexecWrapper = true;
    };
    security.rtkit.enable = true;
    services.pipewire = {
      enable = true;
      alsa.enable = true;
      pulse.enable = true;
    };
    services.udisks2.enable = true;
    services.upower.enable = true;
    # The screen reader reads apps with GTK and Qt with it.
    services.gnome.at-spi2-core.enable = true;
    services.printing.enable = lib.mkDefault true;
    services.avahi.enable = lib.mkDefault true;
    programs.xwayland.enable = true;
    xdg.portal = {
      enable = true;
      wlr.enable = true;
      configPackages = [ cfg.package ];
      extraPortals = [
        pkgs.xdg-desktop-portal-gtk
        cfg.package
      ];
    };
  };
}
