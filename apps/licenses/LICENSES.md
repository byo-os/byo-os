# Licenses

`byo-licenses` shows what BYO/OS is made of and what is installed on the computer, who made it, and under which
licenses. It also has the small windows about our apps.

```
?launch 0 apps:byo-licenses                             all licenses
?launch 1 apps:byo-licenses url=about:org.byo.Viewer    the window about an app
```

`byo-menus` puts "About …" into the menu of each app that is made for BYO/OS. An app that has an action `about` itself
keeps its own.

## Where it is from

| What | From |
|---|---|
| Code in our programs | `cargo metadata`, and the files in each package |
| Fonts, pictures and data | [`also.toml`](also.toml), written by hand |
| Debian packages | `/var/lib/dpkg/status` and `/usr/share/doc/*/copyright` |
| Homebrew | the formula and `sbom.spdx.json` in each folder of the `Cellar` |
| Pacman | `/var/lib/pacman/local/*/desc` and `/usr/share/licenses` |
| Alpine packages | `/lib/apk/db/installed` and `/usr/share/licenses` |

What is installed is read each time, without running anything. What doesn't exist on a computer isn't shown. Packages of
RPM aren't there, as one can only read them with its own programs.

A license is never made up. If a package doesn't name one, but the text looks like a known one, it says "Probably". If
not, it says "License unknown".

## The list of what we ship

`byo-licenses-collect` writes it. `install.sh` runs it. By hand, in the folder with our code:

```
cargo run -p byo-licenses --bin byo-licenses-collect
```

This writes `target/share/byo-os/licenses.json`, where the app finds it if it runs from there. An installed one is in
`/usr/share/byo-os`, or that folder in another one of `XDG_DATA_DIRS`. Without the file, the app has a button that makes
it, if it runs from the folder with our code.

It needs `cargo` and the packages that were downloaded to build our programs, but no network. It writes what it doesn't
know to stderr: packages without a license, and entries that were left out because a file isn't there.

- `--root` is the folder with our code, if it is another one.
- `--target` is for programs that were built for another kind of computer.
- Tests, macros and what is only needed to build something aren't in our programs, so they aren't in the list.
- cargo says what is needed for all of our programs together. So the list of one can have a few packages too many.
- Many packages have the same text. It is in the file once, even if its line breaks differ.
- A package without a file gets the usual text of its license, which says that it is that.
- The Rust standard library has parts by others, with a list of 1.5 MB. Only its own licenses are included.

The file is JSON. `version` is 1, `texts` has all texts, `items` what has a license, with places in `texts`, and `programs`
what we ship, with places in `items`. [`src/data.rs`](src/data.rs) has all fields.

## Adding something

What cargo doesn't know belongs into `also.toml`:

```toml
[[entry]]
name = "Inter"
group = "art"
license = "OFL-1.1"
in = ["byo-compositor"]
texts = ["assets/fonts/LICENSE-Inter.txt"]
```

| Field | Meaning |
|---|---|
| `name`, `version`, `summary`, `homepage` | what is shown |
| `group` | `code`, `art` (fonts and pictures), `data`, or `extra`, which works with BYO/OS but isn't in it |
| `license` | an [SPDX expression](https://spdx.org/licenses/). Leave it out if nobody has written it down, and say so in `note` |
| `in` | the packages of our programs that have it, or `["*"]` for all |
| `authors` | who made it, if the texts don't say |
| `note` | what else one should know, such as that it was changed |
| `texts` | files with licenses, from the folder with our code. `$RUST/` is the documentation that comes with the compiler. If a file is missing, the entry is left out |
| `needs` | another file that has to be there, if something is a download |
| `downloads` | files below `~/.local/share` that the user may have downloaded. It is only shown if the first one is there |

What can be installed for our apps, such as ffmpeg or a dictionary, isn't in this file but in the
[list of components](../../services/COMPONENTS.md#describing-one). `byo-licenses` adds those that are there when it starts.

A `[[crate]]` changes what cargo says about a package: `license`, `note`, and `skip` for folders in it that we don't use.

`[project]` is about BYO/OS itself, with `license` and `copyright`. The windows about our apps show the latter.

## Usual texts

[`texts/`](texts) has the usual text of common licenses, without the line that says whose copyright it is. They are
copies from files that others ship, never typed: from packages of cargo, from `/usr/share/common-licenses` of Debian,
and from our fonts. Take new ones from such a place, too, and add them to the list in
[`src/texts.rs`](src/texts.rs).

## Filters

The place, the license, the copyright holder and the text in the search field all count together. The number next to each
is how many there would be with it instead of the one of its kind that is chosen.

Kinds of licenses are in [`src/spdx.rs`](src/spdx.rs). With "or", the license that wants the least counts, and with "and"
the one that wants the most. These kinds are there to find things, and are no legal advice.

Names of holders come from lines with "Copyright" in the texts, from the fields of Debian, and from the authors that cargo
knows if there is nothing else. Names that only differ in case, dots, commas and spaces are one.
