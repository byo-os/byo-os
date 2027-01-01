---
title: In Any Language
description: What a program has to do, whatever it is written in.
---
If a language can write bytes to stdout and read them from stdin, it can have windows. This page is the whole list of what a program has to get right.

## Writing

1. Put commands between `ESC _ B` and `ESC \`. In bytes, that is `1B 5F 42` and `1B 5C`.
2. Flush stdout afterwards. Many languages keep output back when it doesn’t go to a terminal.
3. Put text from people or files in quotes, and escape `"`, `\` and control characters. See [strings](/developers/reference/grammar/#escape-sequences).

The third one matters. Somebody’s file name can have a quote in it, and without escaping, what follows would be commands.

```python
def quote(text):
    for char, code in (("\\", "\\\\"), ('"', '\\"'), ("\n", "\\n"), ("\x1b", "\\e")):
        text = text.replace(char, code)
    return f'"{text}"'
```

## Reading

1. Read whatever is there, and keep it until a message is complete. Messages can arrive in pieces, or several at once.
2. Answer each event with `!ack`.
3. Answer `!ping` in the same way. It comes from the orchestrator if the program hasn’t said anything for a while, and should be answered from the main loop.
4. Ignore what you don’t know. There will be more of it in later versions.

## Logs

Write them to stderr. Everyone can see them with Show Console in the menu of the app.

What is on stdout outside of an escape sequence isn’t an error, but text for a terminal. That is why `print` still works, and why it may not be what you want.

## The smallest versions

```sh
printf '\e_B +text hi content="Hello" \e\\'
```

```c
printf("\x1b_B +text hi content=\"Hello\" \x1b\\");
fflush(stdout);
```

```js
process.stdout.write('\x1b_B +text hi content="Hello" \x1b\\');
```

```go
fmt.Print("\x1b_B +text hi content=\"Hello\" \x1b\\")
```

```rust
use byo::byo;

fn main() {
    byo! { +text hi content="Hello" }
}
```

Only [Rust](/developers/rust/) has a library of ours so far. The repository has a [small module](https://github.com/byo-os/byo-os/blob/main/examples/ime/byo.py) for Python that you can copy. If you write one for another language, we’d like to link to it.
