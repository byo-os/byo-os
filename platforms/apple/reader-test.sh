#!/bin/sh
# Import, read and reopen a book in three fresh processes with one isolated profile.
set -eu
if [ "$#" = 0 ]; then
    dir=$(mktemp -d)
    printf 'Orchard' >"$dir/start.txt"
else
    sim=${SIMCTL:-$(xcrun -f simctl)}
    device=$1
    "$sim" install "$device" target/apple/iphonesimulator/BYO.app
    root=$("$sim" get_app_container "$device" org.byo.Native data)
    dir=$(mktemp -d "$root/tmp/byo-reader.XXXXXX")
    file=$root/tmp/byo-smoke.txt
fi
export BYO_TEST_HOME="$dir"
trap 'python3 -c "import os, shutil; shutil.rmtree(os.environ[\"BYO_TEST_HOME\"])"' EXIT
book="$dir/Orchard.epub"
python3 - "$book" <<'PY'
from sys import argv
from zipfile import ZipFile

with ZipFile(argv[1], "w") as book:
    book.writestr("mimetype", "application/epub+zip")
    book.writestr("META-INF/container.xml", """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
    <rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""")
    book.writestr("book.opf", """<package version="3.0" unique-identifier="id" xmlns="http://www.idpf.org/2007/opf">
    <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:uuid:597b0df0-d9c3-4f66-82ee-d7902a89de57</dc:identifier>
    <dc:title>The Orchard</dc:title><dc:creator>June Walker</dc:creator><dc:language>en</dc:language>
    <meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata>
    <manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="one" href="one.xhtml" media-type="application/xhtml+xml"/>
    <item id="two" href="two.xhtml" media-type="application/xhtml+xml"/></manifest>
    <spine><itemref idref="one"/><itemref idref="two"/></spine></package>""")
    for key, title, body in [
        ("nav","Contents",'<nav xmlns:epub="http://www.idpf.org/2007/ops" epub:type="toc"><ol><li><a href="one.xhtml">Spring</a></li><li><a href="two.xhtml">Harvest</a></li></ol></nav>'),
        ("one","Spring","<h1>Spring</h1><p>We planted three trees by the old stone wall.</p>"),
        ("two","Harvest","<h1>Harvest</h1><p>One bright morning we found the first <em>golden pear</em> among the leaves.</p><p>When I reached for it, a sleepy little bee crawled out from underneath the stem.</p><p>We left that pear for the bee and filled our baskets from the other side of the tree.</p>")
    ]:
        book.writestr(key+".xhtml",f'<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{title}</title></head><body>{body}</body></html>')
PY
mkdir -p "$dir/config/byo-os/settings" "$dir/library/Books"
printf 'XDG_DOCUMENTS_DIR="%s/library"\n' "$dir" >"$dir/config/user-dirs.dirs"
printf 'folder = "%s/library/Books"\n' "$dir" >"$dir/config/byo-os/settings/org.byo.Reader.toml"
for phase in import write read; do
    if [ "$phase" != import ]; then book="$dir/library/Books/Orchard.epub"; fi
    if [ "$#" = 0 ]; then
        open -n -W -a "$PWD/target/apple/macosx/BYO.app" --env BYO_DOCUMENT_TEST=1 \
          --env "BYO_READER_PHASE=$phase" --env "BYO_TEST_BOOK=$book" --env "XDG_DATA_HOME=$dir/data" \
          --env "XDG_CONFIG_HOME=$dir/config" --env "XDG_STATE_HOME=$dir/state" \
          --env "XDG_CACHE_HOME=$dir/cache" --stdout "$dir/output-$phase" \
          --stderr "$dir/errors-$phase" "$dir/start.txt" --args -ApplePersistenceIgnoreState YES
        cat "$dir/output-$phase"
        grep -q "Passed Reader $phase" "$dir/output-$phase" || { tail "$dir/errors-$phase"; exit 1; }
    else
        printf starting > "$file"
        SIMCTL_CHILD_BYO_SIMULATOR_TEST=1 SIMCTL_CHILD_BYO_READER_PHASE=$phase \
          SIMCTL_CHILD_BYO_TEST_BOOK="$book" SIMCTL_CHILD_XDG_DATA_HOME="$dir/data" \
          SIMCTL_CHILD_XDG_STATE_HOME="$dir/state" SIMCTL_CHILD_XDG_CONFIG_HOME="$dir/config" \
          SIMCTL_CHILD_XDG_CACHE_HOME="$dir/cache" \
          "$sim" launch --terminate-running-process "$device" org.byo.Native
        for step in $(seq 1 90); do
            result=$(cat "$file" 2>/dev/null || true)
            case "$result" in
                starting|running|"") sleep 1 ;;
                *) break ;;
            esac
        done
        echo "$result"
        [ "$result" = "reader-$phase" ] || exit 1
        if [ "$phase" = read ] && [ -n "${BYO_READER_CAPTURE:-}" ]; then
            "$sim" io "$device" screenshot "$BYO_READER_CAPTURE"
        fi
    fi
    if [ "$phase" = import ]; then cmp "$book" "$dir/library/Books/Orchard.epub"; fi
done
