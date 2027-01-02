# Wallpapers and screen savers that are drawn by code

`byo-scenes` draws them in software, for any size, in the colors of light or dark. So they are sharp on every screen, and nothing but code is in
our repository. It knows nothing about the protocol, files, the clock or the network: whoever uses it says what time it is, and gets pixels.

To look at them without a desktop:

```sh
cargo run --release -p byo-scenes --example scenes -- /tmp/out wall 1280x800 dark
cargo run --release -p byo-scenes --example scenes -- /tmp/out saver 1280x800 4,12 pipes winged-breakfast
```

## Wallpapers

A wallpaper is an entry in `walls.rs` or a file below it, with an ID, a label, a group, the themes that it goes with, and a function that draws it.
The setting `wallpaper` of the domain `desktop` can be `drawn:<id>` instead of a path. `byo_kit::wallpaper::of` (with the feature `scenes`) takes both,
which the desktop, the lock screen and Settings use. An ID can’t change any more once people can have chosen it.

| Group | |
|---|---|
| `Logo` | our letters, in many ways |
| `Abstract` | shapes and light, in the manner of the big systems of the last years |
| `Scene` | landscapes, skies and cities |
| `Fun` | what makes one smile |
| `Pattern` | small tiles that repeat, as on old systems. They keep their pixels, and aren’t scaled with the screen |

`themes` has the names of files in `assets/themes`. Settings shows those of the current theme first.

## Screen savers

A `Saver` gets a sheet and how much time has gone by, and draws the next picture. It can leave on the sheet what was there before. `About` says what it is
called, and how many lines it is drawn with at most (`lines`): `byo-screensaver` makes that less on slow computers. What looks the same at 30 and at 120
pictures per second is right. `solid.rs` draws things in space, with a depth, without a GPU, and only asks for the color of what one sees.

### What people can change

`settings` of `About` says what there is to change about a saver, such as its speed: a number (`much`, `count`), one of a few (`choice`) or on and off. Settings makes a
sheet from that, so a saver only reads the value with `ask.number("rain")`, `choice` or `is`. What is kept is a line for each that differs from the usual, such as
`pipes.speed=1.5` (`savers::with`, `without` and `of_saver`). IDs and values can’t change any more, like those of savers. The speed is only the time that goes by, which
`savers.rs` takes care of.

### Cards and emoji

Savers can ask for pictures that this crate doesn’t have, with `ask.piece("card:hearts-10", height)` or `"emoji:🥐"`. The kit gives them (`byo_kit::scenes::furnish()`), from the
same place as Solitaire and everybody else. They aren’t always there, so each saver also has something that it draws by itself. `pictures.rs` turns, bends and colors them. To
see a saver with them, and with other settings:

```sh
cargo run --release -p byo-kit --features scenes --example savers -- /tmp/out 1280x800 4,12 rainy-window style=lights rain=2
```

### Text

Whatever people read in a saver is marked with `tr_later!` or `trn!`, and said with `ask.speech()`: `say` gives lines in the language of the person, `count` has the right form for a
number. Our own fonts only have Latin letters and few others. For all others, the kit gives a `Writer`, which lays out text with the fonts of the system, also from right to left
and with letters that are joined (`libs/kit/src/writer.rs`). If there is no font for a translation, the text is in English. Look at savers with text in other languages:

```sh
LANGUAGE=ar cargo run --release -p byo-kit --features scenes --example savers -- /tmp/out 1280x800 5,10,15 crash-screens seconds=5
```

Some stays as it is: what programmers read, such as the messages of a kernel, has always been in English, and the verbs of Build Your Own all begin with the B of our name.

### Where shapes are from

Foil Balloons reads its balloons from `savers/balloons.glb`, a glTF file, which `assets/wallpapers/blender/export.py` makes. Build Your Own has the outlines of a few
letters of Urbanist in `savers/verbs.txt`, which `verbs.py` makes. Its verbs are those of our website.

Many of them are after famous ones, but none has pictures, sounds, names or code of those.

## Rules for new ones

- No pictures or fonts in files, and shapes only if code can't make them in a moment. Text is drawn with `text.rs`.
- No logos, names or characters of others. “In the manner of” is fine, a copy isn’t.
- Chance comes from the seed, so that the small picture in Settings shows what one gets.
- The tests draw all of them, also very small and very wide, and check that no ID is there twice, and that each setting changes something.
