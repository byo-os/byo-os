# The variables of brand.conf, with those of the environment that have BYO_ in front instead. Scripts source this.
# shellcheck shell=sh
. "$DISTRO/brand.conf"
for brand_name in NAME ID VERSION LABEL HOME_URL BUG_REPORT_URL LOGO LOGO_TRIM COLOR COMPUTER APT_REPOSITORY COMPONENTS; do
  eval "$brand_name=\${BYO_$brand_name:-\$$brand_name}; export $brand_name"
done
unset brand_name
