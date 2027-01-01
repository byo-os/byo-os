# The website of BYO/OS

Built with [Astro](https://astro.build) into plain files. Pages have no scripts except for what moves, searches or runs apps, and load nothing from others.

```sh
npm install
npm run dev        # while writing. Without search and other languages
npm run build      # everything, into dist/
npm run preview    # what was built
npm run check      # whether all links go somewhere
```

`SITE_URL` is the address it will have (`https://byo-os.org` unless it is set), and `SITE_BASE` the folder below it, such as `/byo-os`.

## Where things are

| | |
|---|---|
| `src/pages` | the pages with a layout of their own |
| `src/content/docs`, `src/content/developers` | pages of both manuals that only the website has |
| `src/lib/library.mjs` | the order of the manuals. Most of their pages are files of this repository, such as `apps/*/HELP.md` and `GRAMMAR.md` |
| `src/content/releases` | a page for each version |
| `src/assets/shots`, `shots` | pictures of the desktop, and the scripts that take them |
| `balloons` | the model of the balloons, for Blender |
| `locale` | translations |
| `public/live` | apps that run on “Try It”. They aren’t in the repository |

A new app needs an entry in `library.mjs`. The name of its icon and its description come from its `app.toml`, and its picture is `src/assets/shots/apps/<folder>.webp`.

## A new version

Copy `src/content/releases/0.1.mdx`, and change it. What is at its top says the number, the name, the date and the files to download: once there are some, the page for downloads has them by itself. `Wide`, `Side` and `Changes` are the kinds of sections.

## Other languages

Pages are only written in English. `scripts/translate.mjs` makes the others when the site is built, out of `locale/<language>.po`.

- **After changing a page:** `npm run build && npm run strings`. New texts are then in all `.po` files, without a translation.
- **A new language:** make an empty `locale/<language>.po`, run the same, and translate it. Use the words of `assets/locale/glossary`, so that the website and the interface agree.

What is in `<1>…</1>` is a link or so, and `<1/>` a picture or a line break. All of them have to be in the translation, in any order. Something with `translate="no"` stays as it is. A page is only there once 90% of it is translated. The manual for developers is always in English.

Arabic, Hebrew and Persian are turned around by themselves, so use `margin-inline-start` instead of `margin-left`, and so on.

## Pictures of the desktop

They are taken by a script, in a session of their own, with made-up people, notes and dates. Build the desktop first (`./build.sh --release` in the folder above), and get the photos once:

```sh
cd shots
python3 photos.py ~/demo-photos
PHOTOS=~/demo-photos python3 take.py                                    # all
PHOTOS=~/demo-photos python3 take.py modes apps:notes,files             # only these
PHOTOS=~/demo-photos python3 take.py --language pt-BR desktop phone     # in another language
```

Those of other languages go to `src/assets/shots/<language>`, and take the place of the English ones on its pages. What is in the notes, calendars and so on is in `shots/words/<language>.json`.

The display modes must have the same windows at the same places, and no pixel may be scaled. So they are taken in one session, and saved as PNG.

Photos in there have no children, no faces with masks, and nobody whom it could embarrass. All are CC0, except for `Serra.jpg`, which is by the author of BYO/OS.

## Balloons

`balloons/render.sh` fills letters made of cloth with air, lets them wrinkle, and renders each from 25 sides with Cycles. The page chooses the view that fits how a balloon swings. That takes about half an hour with four cores.

`public/card.jpg` is what others show with a link to the site: `node scripts/card.mjs <address of a preview>` takes it again.

## For programs that read

Each page of the manuals is also Markdown, at the same address with `.md` instead of the last slash (`src/pages/[...page].md.ts`). `/llms.txt` lists them, and `/docs/llms-full.txt` and `/developers/llms-full.txt` have a manual in one file. All of it comes from `src/lib/library.mjs`, so a new page is there by itself. `npm run check` looks at the links in them, too. These are only in English.

## Try It

```sh
cargo run -p byo-native -- build web playground calculator notes solitaire minefield gallery --release
node scripts/live.mjs ../target/native/web   # all apps there, in one folder, without what a page doesn't need
npm run build && node scripts/test-live.mjs
```

CI does that, too (`.github/workflows/website.yml`). Without these files, the page says so.

Programs there need threads, which browsers only allow with two headers. `public/_headers` has them for hosts that read such a file, such as Netlify and Cloudflare Pages. Elsewhere, a service worker (`public/isolate.js`) adds them, and the page loads once more.

## What others made

Urbanist, Inter and JetBrains Mono are under the SIL Open Font License. Light on the balloons and some landscapes are from [Poly Haven](https://polyhaven.com) (CC0), other photos from StockSnap and PxHere (CC0). `shots/photos.py` lists each.
