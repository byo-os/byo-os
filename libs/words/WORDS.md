# Words that someone probably wants to type

`byo-words` finishes and corrects words, finds those that a finger draws over the keys, and those of keys with several letters. It only gets what it
needs, and reads no files. The [keyboard on the screen](../../services/keyboard/KEYBOARD.md) uses it.

```rust
let words = Words::new("the 23135851162\nhello 1203000\n", &dictionary);
words.guess(&touches, "helo", 2, 3);
```

## The words

`Words` is a sorted list with how common each of them is. Letters are compared without their accents and without capital letters (`fold`), so `uber`
finds `über`. What is between two places in the list begins with the same letters, which makes it a tree without having to store one. Another small
tree finds the most common ones in a part of the list.

It is made from two things, and each can be missing: how often words are written, one per line, and a dictionary with all that are right. `affixes` makes the
second one from those of Hunspell, which only have stems and rules. `packed` reads the lists of `wordfreq` (MessagePack in gzip).

## Mistakes

Each press is a `Touch`: the letters that it could have been, and how unlikely each is, which depends on how far its key was from the finger. The
search goes through the list letter by letter with the 260 best ways to read the keys so far, and a way can also leave a letter out, have one too many, or swap two of
them. Each of these costs something. In the end, what it costs and how common the word is are added, as logarithms.

Measured with simulated fingers on English words, where the distance from the middle of a key is spread normally:

| Off by, in sizes of a key | Right as typed | Right when corrected | Among the first three |
|---|---|---|---|
| 0.25 | 79 % | 94.5 % | 99.5 % |
| 0.35 | 38 % | 92 % | 98 % |
| 0.45 | 17 % | 86 % | 96 % |

Real fingers aren't that regular, so this only says whether a change makes it better.

## Words that are drawn

`swipe` compares what was drawn with the path of each word, which is straight lines from key to key. This is how SHARK² works (Kristensson and Zhai,
2004):

1. Only words that begin and end near where the finger did, and whose path is about as long, are looked at.
2. 40 points at the same distances from each other are taken from both paths.
3. They are compared where they are, and again as shapes that are moved to the same middle and made equally large.
4. Between similar ones, the more common one wins.

With simulated paths that are off by 0, 0.2 and 0.35 keys, the right word is the first one in 94, 91 and 80 of 100, and among the first three in 94 to 99.7.
Keyboards of phones use neural networks for this by now, which also know how people really move. That would be a better decoder with the same
interface.

A language model that knows the sentence makes that 93 instead of 80 of 100 in English, see [`INFERENCE.md`](../../services/inference/INFERENCE.md).

## What was learned

`Learned` has the words that someone has typed and which one came after which, without any text. They get a bonus, and are offered even if no
dictionary has them, once they were typed a few times. Words that should never be offered are in there as well.

To measure again, see `examples`.
