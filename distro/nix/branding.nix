# Our logo while it starts and in the menu of the disc, made from brand.conf as for the other distributions
{
  runCommand,
  grub2,
  imagemagick,
  librsvg,
  lib,
}:
let
  # Lines such as NAME="BYO/OS". Those that go on in the next one aren't needed here.
  lines = lib.splitString "\n" (builtins.readFile ../brand.conf);
  pairs = map (builtins.match "([A-Z_]+)=\"([^\"]*)\"") lines;
  brand = lib.listToAttrs (
    map (pair: lib.nameValuePair (lib.elemAt pair 0) (lib.elemAt pair 1)) (lib.filter (pair: pair != null) pairs)
  );
  # The store doesn't take all names.
  logo = builtins.path {
    name = "logo.png";
    path = ./.. + "/${brand.LOGO}";
  };
in
runCommand "${brand.ID}-branding"
  {
    nativeBuildInputs = [
      grub2
      imagemagick
      librsvg
    ];
    passthru = { inherit brand; };
  }
  ''
    # Its scripts look for these where they are in the repository.
    mkdir -p top/assets/fonts
    cp -r --no-preserve=mode ${../common} top/distro
    mkdir -p top/distro/common
    mv top/distro/plymouth top/distro/grub top/distro/common/
    mkdir top/distro/lib
    cp ${../lib/brand.sh} top/distro/lib/brand.sh
    cp ${../../assets/fonts/Inter.ttf} top/assets/fonts/Inter.ttf
    cp ${../../assets/fonts/FiraMono-Regular.ttf} top/assets/fonts/FiraMono-Regular.ttf
    touch os-release
    set -a
    . ${../brand.conf}
    set +a
    cp ${logo} "top/distro/$LOGO"
    HOME=$PWD sh top/distro/lib/brand.sh "$PWD/root" os-release
    mkdir $out
    mv root/usr/share $out/share
    # It shows the name of the layout, which is a path in the store here.
    rm $out/share/plymouth/themes/*/keyboard.png $out/share/plymouth/themes/*/keymap-render.png
    sed -i "s|/usr/share/plymouth|$out/share/plymouth|" $out/share/plymouth/themes/*/*.plymouth
    # The menu on computers without UEFI
    magick -size 800x600 "xc:$COLOR" $out/share/grub/themes/$ID/logo.png -gravity north -geometry +0+40 -composite $out/menu.png
  ''
