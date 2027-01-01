# Letters drawn by hand

Screens with few colors, such as e-ink in black and white, have letters of whole pixels (see
[`SOFTWARE.md`](../../../system/compositor/SOFTWARE.md#e-ink)). They are made from any font at any size, and most are good. What isn't can be
changed here, without touching the font: single letters, how wide strokes are, accents, and the space between letters. All else, such as the rest
of Unicode, stays as it is.

What people have in `~/.local/share/byo/tuned` counts more than what is here. Files are read when the compositor starts to use a font.

| File | What is in it |
|---|---|
| `strokes.txt`, `Inter.strokes` | How many pixels strokes have, for all fonts, or for one |
| `marks-1.yaff`, `marks-2.yaff` | Accents for all fonts with strokes of one or two pixels, up to a size of 17 |
| `Inter-400-13.yaff` | Letters of a font with one weight and size in pixels |
| `Inter-400-italic-13.yaff` | The same for the italic ones |
| `stand-ins.txt` | Fonts that are made of pixels, for Chinese, Japanese and Korean |

Names begin with the family without spaces, such as `SourceSerif4`, and narrow or wide ones have `Condensed` or `Expanded`
behind that. Letters that are copied from a font and changed have the license of that font.

## Strokes

```
# family  weights  sizes  strokes
Inter     500      14-16  =1
Inter     600-900  9-12   =2/1
*         400      18     +0.3
```

`=1` is a number of pixels, and `=2/1` is one for upright strokes and one for flat ones, as small bold letters had on old systems. `+0.3` and
`-0.3` are for a bit more or less than in the font, before it is rounded. The last line that fits counts. This changes all letters at once, so try
it before drawing any.

## Letters

```
# N
u+004e:
    @.....@
    @@....@
    @.@...@
    @..@..@
    @...@.@
    @....@@
    @.....@

    left-bearing: 1
    right-bearing: 1
    shift-up: 0
    right-kerning:
        'T' -1
        u+0056 -1
```

This is the [yaff](https://github.com/robhagemans/monobit/blob/master/YAFF.md) format, which `monobit` converts from and to BDF and others. We only
read a part of it:

- `u+004e:` or `'N':` says which character it is. There can be several of these lines above one drawing.
- `@` is a pixel, and `.` is none. All rows have the same length.
- `left-bearing` is how many pixels are free before it, and `shift-up` how far its lowest row is above the baseline. Both are 0 without that.
- `right-bearing` is how many are free behind it. Together, this is how wide the letter is. Without it, it is as wide as in the font.
- `right-kerning` has letters that come closer behind it, or are farther away, in pixels, instead of what the font says about these two. A letter
  can also have only this, without a drawing.

**Space between letters** is never less than a pixel, also at corners: letters that would touch the next one are moved apart by
themselves, except in fonts where all are equally wide. Words have at least three pixels between them, and more in larger sizes. Only what `right-kerning` says about two of them counts more than that.

**Accents** are drawn once, as `u+0301:` and so on, for all letters that have them, with `shift-up` for the free rows between both. They are in
`marks-1.yaff` and `marks-2.yaff`, and a file for a font can have others. If a letter is changed, those with accents follow by themselves, also how wide
they are and what comes closer to them. So only draw `é` if it isn't good after `e` is. What is below letters, as in ç, always comes from the font.

Ligatures and small capitals can't be changed, as they aren't characters.

## Chinese, Japanese and Korean

Many of these characters have more strokes than there are pixels at small sizes, so nothing readable can be made from outlines. People have drawn all of
them long ago, for the systems of that time, and `stand-ins.txt` says for which sizes each of these fonts stands in for whatever font a text has:

```
# language  sizes  the one it is drawn at  font
ja          11-13  12  pixels/ByoPixelJP-12.otf
```

The language is that of the font, from its name, such as Noto Sans CJK **JP**, or from what it says about itself, as many ideographs look different in each. Characters that this
one doesn't have come from the others. Each is in the middle of the room that it has in the font, which only gets wider if it doesn't fit. Bold letters are a pixel
wider, except where that would close the last one between two strokes. Above 18 pixels, letters are made from outlines as usual.

For Simplified and Traditional Chinese at 13 to 15 pixels, [WenQuanYi Bitmap Song](http://wenq.org) is better, as it is drawn at each of these sizes. Its license
is the GPL, so it isn't a part of BYO/OS, but a [component](../../../services/COMPONENTS.md): people can install it in Settings > Components, and a distribution can have its
files in `/usr/share/byo/fonts/wenquanyi`. Lines with `installed:` name such fonts, and only count if the file is there. What is installed is used at once. These are
fonts of X11 (`.pcf`), which the compositor reads as they are. Signs such as ， and ？ still come from ours, which has them where each language wants them. `without:真`
at the end of a line has characters that are wrong in a font, which then come from the next one.

`pixels/make.py` makes these fonts from Fusion Pixel, Galmuri, Shinonome and GNU Unifont, and says where to get those.

Everything else, such as Cyrillic, Greek, Hebrew, Arabic, Thai and Devanagari, is made from outlines like Latin letters. That is as good as the fonts
of pixels that there are for these, and keeps the way in which the letters of a font are joined.

## How to do that for a font

```
cargo build -p byo-compositor --example letters
letters=target/debug/examples/letters
$letters check Inter.ttf 400                       # which letters may be wrong, for 11, 12, 13, 14 and 16 pixels
$letters show  Inter.ttf 400 out.png 12,13         # a picture with words and all letters, 4 times as large
$letters plain Inter.ttf 400 out.png 12,13         # the same without what is in this folder
$letters draw  Inter.ttf 400 13 'W%@'              # letters as they are now, to copy into a file and change
$letters lint                                      # what is wrong with files here
```

1. Look at `show` for the sizes, for each weight and style. Are strokes as wide as they should be, and is bold different from regular? If not, write a
   `.strokes` file, and look again.
2. Look at what `check` says. It knows if a letter has come apart or together, has other holes than the real one, has lost a stroke, or has different
   halves. Not all of that is bad: at 11 pixels, the lines of © have to touch. It doesn't see what is only ugly, so look at the picture, too.
3. Draw those that are wrong, and only those. Keep the height of the others, one pixel for thin strokes, and the same for both halves. No stroke
   may have a hole, or a lump of four pixels where two meet. Change how wide it is only if it is too close to others, and never in a font where all
   letters are equally wide.
4. Look at words again. Add `right-kerning` where two letters are too close, or too far from each other, such as `To` and `AV`.
5. `lint`, and `cargo test -p byo-compositor --lib letters`.
