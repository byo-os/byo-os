# Japanese and Chinese input

`byo-conversion` turns kana into kanji, and pinyin and zhuyin into hanzi. It is a library that knows nothing of the
protocol. [`services/input`](../../services/input/INPUT_METHODS.md) uses it for its input methods. The dictionaries aren't
in the repository: `fetch.sh` downloads what they are made of (80 MB), makes them with `byo-conversion-build`, and puts them
into `~/.local/share/byo/input`, or a folder that is given, with the licences.

```
cargo build -p byo-conversion && libs/conversion/fetch.sh
printf 'きょうはいいてんきですね\n' | cargo run -p byo-conversion --example convert -- ~/.local/share/byo/input japanese
printf 'jintiantianqihenhao\n' | cargo run -p byo-conversion --example convert -- ~/.local/share/byo/input simplified
```

## Data

| File | Size | Made from | Licence |
|---|---|---|---|
| `japanese.dict` | 48 MB | `dictionary_oss`, rules, kanji and signs of [Mozc](https://github.com/google/mozc), with 1.2 million words | BSD, with the notices of IPAdic and ICOT |
| `chinese-simplified.dict`, `chinese-traditional.dict` | 6 MB each | 65 000 words of Android's pinyin input method, as in [libgooglepinyin](https://code.google.com/archive/p/libgooglepinyin/) | Apache 2.0 |
| | | more words from [jieba](https://github.com/fxsjy/jieba) | MIT |
| | | readings with tones from [pypinyin](https://github.com/mozillazg/python-pinyin) | MIT |
| | | traditional characters from [OpenCC](https://github.com/BYVoid/OpenCC), as in [opencc-python](https://pypi.org/project/opencc-python-reimplemented/) | Apache 2.0 |
| `chinese-pairs.dict` | 7 MB | how words follow each other, from [open-gram](https://sourceforge.net/projects/open-gram/) | CC BY-SA 3.0 |

All may be passed on. Only `chinese-pairs.dict` has to stay under its licence if someone changes it. It is a file of its own
for that reason, and can be left out. Sentences are worse without it: of 3000 simplified ones from
[Tatoeba](https://tatoeba.org), 60 % come out exactly as they were written, and 51 % without it. Of 3000 traditional ones, it
is 55 % and 45 %.

The words that we have added are in `src/build/words.txt`, and readings that are different in Taiwan in
`src/build/taiwan.txt`.

If the files have to be made again, because the builder or the data has changed, increase `version` in `fetch.sh`. If old
files can't be read any more, increase `VERSION` in `src/table.rs`, too.

## Files

A dictionary has sections of numbers and texts, and is mapped into memory, so it opens at once and only what is used is
loaded. Readings are sorted (`src/keys.rs`). To find all words that begin somewhere, the range of readings that fit gets
narrower with each symbol. Nothing in a file is trusted: a damaged one may give wrong words, but doesn't end the program.

What someone has chosen is in a text file for each language, in the folder that is given to `with_history`. A thread writes
it, and only the user can read it. At most 10 000 entries are kept.

## Japanese

This works like Mozc, from its data. All words that a reading can consist of make a lattice. Each has a cost and two kinds (of
2672): what it is like for the word before it, and for the one after it. There is a cost for each pair of kinds. The cheapest
way through the lattice is the sentence. Then `segmenter.def` says between which kinds a segment ends.

Other candidates for a segment are the next best ways through a lattice of only that segment, between what is next to it.
After these come its kana, words that don't fit there, single kanji and signs.

What was learned is another word in the lattice, slightly cheaper than the best other one with the same reading. The word
without its particles is learned as well.

Of the 436 sentences in Mozc's `evaluation.tsv` that Mozc itself has right, 403 come out the same. Most of the others
depend on what Mozc does after the conversion, such as numbers and words that go together (`風邪を引く`).

## Chinese

What was typed is divided into syllables in all ways that make sense: whole ones, single initials if nothing whole can begin
there (`nh`, `zgrm`), and the beginning of one at the end. Tones can be typed as digits, but don't have to be. A wrong one only
makes a word less likely, as tones aren't the same everywhere. Zhuyin works in the same way. Similar sounds (`z` and `zh`, `n`
and `ng`) are the same for those who want that, see `Fuzzy`.

Each of the keys with several letters that phones have is a letter from `②` (a, b, c) to `⑨`: `⑥④④②⑥` is `nihao`, and everything else that these keys
can be. All of the syllables are looked at, and the words decide.

The cost of a word is how rare it is, or how rarely it follows the one before it, if that is known.

## What it can't do

- 他, 她 and 它 sound the same, as do 的, 得 and 地. Often only the meaning of the sentence tells which one is right. The same is
  true for 哪里 and 那里 without tones.
- It doesn't know what was written before what is being typed.
- There is no Cantonese, and traditional characters are only those of Taiwan.
- Japanese dates, postal codes and emoji by their names aren't offered.
