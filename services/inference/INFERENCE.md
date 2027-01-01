# Small language models

`byo-inference` runs language models on this computer, for what needs them many times a second. So far, there is one, for typing: the
[keyboard on the screen](../keyboard/KEYBOARD.md#what-fits-the-sentence) asks it which words fit a sentence. Everything else that has to do with
language models, such as [writing tools](../assistant/ASSISTANT.md) and agents, uses the provider that someone has chosen.

It opens no connections and no files but the model, and remembers nothing that it was asked about for longer than until the next text, or five minutes.

## Asking

While there is a model, there is an object for it:

```
+language-model typing name="Granite 4.0 350M" languages="en de es fr ja pt ar cs it ko nl zh"
```

```
?predict 7 inference:typing before="I am looking " typed=fo words="for\nforward\nfound" next=5 phrase
.predict 7 words="for\nforward\nfound" scores="-0.27 -2.65 -9.80" next="for\nforward\nfo" next-scores="-0.27 -2.65 -7.29" phrase="forward to seeing"
```

| Prop | |
|---|---|
| `before` | The text before the word, with the space. At most the last 1000 characters are read |
| `typed` | What there is of the word. Capital letters and accents don't matter |
| `words` | Words that it could be, one per line, at most 32. The answer has them again, with a logarithm of how likely each is as a whole |
| `next` | How many others to find. They begin with `typed`, and don't have to be words |
| `phrase` | Go on after the likeliest word, as long as all of it is likely |

Only the last question counts, as whoever asks has typed on: `error=stopped` is the answer to those before it. `error=failed` means that the model can't be used.

Only the keyboard may ask, and nobody else can make such an object, as it would get to know what someone types (see
[`FIREWALL.md`](../../system/orchestrator/FIREWALL.md)).

## The model

It is [Granite 4.0 350M](https://huggingface.co/ibm-granite/granite-4.0-350m-base-GGUF) by IBM, the base model, as it was before it learned to chat. Its license is Apache 2.0. It
is compressed to about 5 bits per number (Q4_K_M, 237 MB), which is as good here as 8 bits. Settings offers it as the component `language-model`, and it is then in
`~/.local/share/byo/language-models/typing`. It is loaded when it is needed for the first time, in 0.3 seconds, and its memory is free again after five minutes without questions.

Two things are special about it. Text has to begin with a line break, as with its own sign for the start, it predicts nonsense. And words belong to the space
before them, so a space at the end of `before` is moved to the word.

`model.rs` can read other models of the families `granite` and `llama` in GGUF files, too.

## How it is computed

With [candle](https://github.com/huggingface/candle), which is Rust only, so nobody needs a compiler for C++, or a program that runs next to it. llama.cpp is
as fast for this model: on four cores of a Xeon, a token takes 14 ms with candle and 12 ms with llama.cpp, and 31 tokens at once 52 to 58 ms and 64 ms. Both find the same words.

What makes it fast enough for each letter:

- What is the same as in the last question isn't computed again. While someone types a word, nothing of the text has changed.
- The first token of each word is free, as the text already says how likely all tokens are. Only words with several tokens need more, and
  all of those are computed at once. Each of them sees the text and itself, but not the others.
- At most 96 tokens of the text count. If it is longer, its start moves in large steps.

Compressed numbers are rounded, and not in the same way for one token as for several. So the same question can get answers that differ by a few tenths.

## How good it is

With 300 sentences from [Tatoeba](https://tatoeba.org) for English, 190 for the others, and a random word in each. The keyboard adds what the model says to how common a word
is, and `Use::weight` in its `fitting.rs` says how much that counts.

| English | Without it | With it |
|---|---|---|
| The right word comes first after one letter | 20 % | 58 % |
| It is among the first three after one letter | 39 % | 74 % |
| after two letters | 54 % | 85 % |
| It is among the first three before anything is typed | 25 % | 43 % |
| Mistakes are corrected to the right word, off by 0.45 keys | 84 % | 91 % |
| Words that are drawn, off by 0.4 keys | 80 % | 93 % |

| Among the first three after one letter | Without it | With it |
|---|---|---|
| Portuguese | 32 % | 44 % |
| German | 25 % | 37 % |

Drawn words get from 79 to 84 % in Portuguese, and from 75 to 78 % in German. Without its language, it would only make things worse, so it isn't asked then.

Phrases are only offered if the model thinks that all of it is right in at least one of four cases. Of those with two words, about half were exactly what the
sentence had, and of those with three, one of eight. Others may still be what someone wants to say, but this can't measure it.

An answer takes 19 ms in half of the cases, and less than 43 ms in 95 of 100, with four cores of a Xeon. With one core, that is 49 and 100 ms. While something else keeps all
cores busy, it is 60 ms and more, and the keyboard shows its own order until then. Nobody has measured it on a phone or a Mac.

At most four cores are used. candle can also compute on a GPU, with Metal or CUDA, but not with Vulkan. That isn't used: it isn't worth it for one token at a time, and
the compositor needs the GPU. For larger models, it would be.

To measure again, with lists of words from the component `words` and a file with a sentence per line:

```sh
cargo run -p byo-inference --example predictions -- model.gguf small_en.msgpack.gz sentences.txt 300
BYO_TEST_MODEL=model.gguf cargo test -p byo-inference
```
