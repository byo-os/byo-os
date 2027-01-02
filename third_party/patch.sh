#!/bin/sh
# Copies of crates with our changes: the published crate, and then <name>.patch.
#
#   third_party/patch.sh              make the copies again from the patches
#   third_party/patch.sh --check      say whether they are what the patches make
#   third_party/patch.sh --save       write the patches again, after changing a copy
#
# For a new version, change it in `crates` below, with the checksum that crates.io has for it, and run this.
# If a patch doesn't fit any more, `patch` says where.
set -eu
crates="
bevy_text 0.20.1 acee0f4cd88beed48dd1bce01759bc00fc68f9294d34fae4f5f63d881e50fea6
bevy_ui 0.20.1 64c375f27a61de095e49bd0426a5249b91bf72e2ab749680097f4419d5a7f255
bevy_ui_render 0.20.1 f32b47795aa1e5c465246cbf43e010cd75127eeb5ec0c0d0faaf23e98879e1ef
parley 0.11.1 22d2ff88bd3f7d68d1d9b09c7e6209f9a8e8c05088295140a2bcf2e9b17038c5
"
cd "$(dirname "$0")"
do=${1:-make}
case $do in make | --check | --save) ;; *) sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 2 ;; esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

echo "$crates" | while read -r name version checksum; do
    [ -n "$name" ] || continue
    file=$work/$name.crate
    curl -fsSL -o "$file" "https://static.crates.io/crates/$name/$name-$version.crate"
    if [ "$(sum "$file")" != "$checksum" ]; then
        echo "$name $version isn't what was published before" >&2
        exit 1
    fi
    mkdir "$work/a" "$work/b"
    tar -xzf "$file" -C "$work/a" --strip-components 1
    # What cargo only has for publishing
    rm -f "$work/a/Cargo.lock" "$work/a/Cargo.toml.orig" "$work/a/.cargo_vcs_info.json" "$work/a/.gitignore"
    case $do in
        --save)
            cp -R "$name/." "$work/b"
            (cd "$work" && diff -ruN a b || [ $? = 1 ]) | sed -E 's/^(---|\+\+\+) ([^	]*)	.*/\1 \2/; /^diff /d' >"$name.patch"
            echo "$name.patch is written"
            ;;
        *)
            (cd "$work/a" && patch -s -p1) <"$name.patch"
            find "$work/a" -name '*.orig' -exec rm {} +
            if [ "$do" = make ]; then
                rm -rf "./$name"
                cp -R "$work/a" "$name"
                echo "$name $version is made"
            elif diff -r "$work/a" "$name"; then
                echo "$name is $version with $name.patch"
            else
                echo "$name isn't what its patch makes" >&2
                exit 1
            fi
            ;;
    esac
    rm -rf "$work/a" "$work/b"
done
