# All of our programs. They find each other and their data from where they are, so nothing has to be changed for the store.
{
  lib,
  stdenv,
  rustPlatform,
  rustc,
  cargo,
  pkg-config,
  cmake,
  wayland-scanner,
  makeWrapper,
  patchelf,
  alsa-lib,
  curl,
  cacert,
  fontconfig,
  gtk3,
  gtk4,
  libinput,
  libx11,
  libxkbcommon,
  qt6,
  seatd,
  udev,
  vulkan-loader,
  wayland,
  cage,
  runCommand,
  revision ? "",
}:
let
  # Fonts and icons that aren't in the repository. Their scripts check each file, and the hash here all of them.
  assets =
    runCommand "byo-os-assets"
      {
        nativeBuildInputs = [
          curl
          cacert
        ];
        impureEnvVars = lib.fetchers.proxyImpureEnvVars;
        SSL_CERT_FILE = "${cacert}/etc/ssl/certs/ca-bundle.crt";
        outputHashMode = "recursive";
        outputHash = "sha256-pKpsCwVe2IzYcZwiDP6SdNDpE5bJsvK7WfF6JcE6IP0=";
      }
      ''
        cp -r ${../../assets/fonts/fetch.sh} fonts.sh
        cp -r ${../../assets/nudge} nudge
        chmod -R u+w nudge
        mkdir -p $out
        sh fonts.sh $out/noto
        sh nudge/fetch.sh
        mv nudge $out/nudge
      '';
  # Letters in whole pixels, which are separate because they change more often. Whoever changes the version in fetch-tuned.sh has to
  # change this hash, too: put `lib.fakeHash` here, and `nix build` says the right one.
  tuned =
    runCommand "byo-os-tuned-letters"
      {
        nativeBuildInputs = [
          curl
          cacert
        ];
        impureEnvVars = lib.fetchers.proxyImpureEnvVars;
        SSL_CERT_FILE = "${cacert}/etc/ssl/certs/ca-bundle.crt";
        outputHashMode = "recursive";
        outputHash = "sha256-J7Ta2qyOR7fpOmQplvv3ufWuEfPCSAmsTRrxHB9aobw=";
      }
      ''
        cp ${../../assets/fonts/fetch-tuned.sh} fetch-tuned.sh
        sh fetch-tuned.sh
        mv tuned $out
      '';
  # What they open while they run, which is in no usual place here
  opened = lib.makeLibraryPath [
    alsa-lib
    fontconfig
    libinput
    libxkbcommon
    seatd
    udev
    vulkan-loader
    wayland
  ];
in
rustPlatform.buildRustPackage {
  pname = "byo-os";
  version = "0.1.0";

  src = lib.cleanSourceWith {
    src = ../..;
    # Changes to these don't build everything again.
    filter =
      path: type:
      lib.cleanSourceFilter path type
      && !(lib.elem (lib.removePrefix (toString ../.. + "/") path) [
        "target"
        "distro"
        "flake.nix"
        "flake.lock"
        ".github"
      ]);
  };
  cargoLock.lockFile = ../../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    cmake
    wayland-scanner
    patchelf
    rustPlatform.bindgenHook
  ];
  buildInputs = [
    alsa-lib
    fontconfig
    gtk3
    gtk4
    libx11
    libxkbcommon
    qt6.qtbase
    qt6.qtwayland
    udev
    wayland
  ];
  # cmake is only for the style of Qt, which install.sh builds.
  dontUseCmakeConfigure = true;
  dontWrapQtApps = true;

  # The channel that we use has another version than nixpkgs.
  postPatch = ''
    rm -f rust-toolchain.toml
    cp -r ${assets}/noto assets/fonts/noto
    cp -r ${tuned} assets/fonts/tuned
    chmod -R u+w assets
    cp -r --no-preserve=mode ${assets}/nudge/. assets/nudge/
  '';

  cargoBuildFlags = [ "--workspace" ];
  # They need a screen, files of a home folder and so on. `cargo test --workspace` has them.
  doCheck = false;

  installPhase = ''
    runHook preInstall
    patchShebangs system services assets
    PREFIX=$out SYSCONFDIR=$out/etc UNITDIR=$out/lib/systemd/system QT_PLUGINS=${qt6.qtbase.qtPluginPrefix} \
      BUILD=no FETCH=no PROFILE=${stdenv.hostPlatform.rust.rustcTarget}/release REVISION=${revision} \
      system/boot/install.sh
    install -Dm755 ${./install-nixos} $out/lib/byo-os/install-nixos
    mkdir -p $out/share/byo-os/installer
    substitute ${./flavor.toml} $out/share/byo-os/installer/flavor.toml --subst-var out
    runHook postInstall
  '';
  postFixup = ''
    for program in $out/bin/byo-*; do
      if isELF "$program"; then patchelf --add-rpath ${opened} "$program"; fi
    done
    substituteInPlace $out/bin/byo-session \
      --replace-fail "\''${bus:-} cage" "\''${bus:-} ${lib.getExe cage}" \
      --replace-fail "command -v cage" "command -v ${lib.getExe cage}"
  '';

  passthru = {
    # `nix build .#byo-os.tuned` only gets these.
    inherit tuned;
    inherit assets;
    providedSessions = [ "byo-os" ];
  };

  meta = {
    description = "A desktop whose programs talk to each other over their standard input and output";
    homepage = "https://github.com/byo-os/byo-os";
    license = with lib.licenses; [
      mit
      asl20
    ];
    platforms = lib.platforms.linux;
    mainProgram = "byo-session";
  };
}
