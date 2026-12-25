#!/usr/bin/env python3
"""A keyboard on the screen, with an emoji picker.

Its keys work like those of any other keyboard: they go through input methods, and to
whatever has the focus. Pressing them doesn't change that.

The emoji picker has a search field. While it is open, keys go there, but the text field
of the app keeps the focus below it, and gets the emoji.
"""

from byo import ack, commands, quote, send

ROWS = ["1234567890-", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.?"]
EMOJI = {
    "😀": "grin smile happy", "😂": "laugh tears joy", "😍": "love eyes heart",
    "😎": "cool sunglasses", "😢": "cry sad", "😡": "angry", "🤔": "think",
    "👍": "thumbs up yes good", "👎": "thumbs down no bad", "👋": "wave hello bye",
    "🙏": "please thanks", "💪": "strong muscle", "❤": "heart love red",
    "🔥": "fire hot", "✨": "sparkles", "🎉": "party", "🚀": "rocket launch",
    "🐈": "cat", "🐕": "dog", "🐟": "fish", "🌍": "earth world", "🌈": "rainbow",
    "☀": "sun", "☕": "coffee tea", "🍕": "pizza", "🍎": "apple", "🎵": "music note",
}  # fmt: skip

KEY = "flex items-center justify-center h-10 rounded-md bg-zinc-700"
LABEL = "text-base text-white"


def code(character):
    names = {"-": "Minus", "'": "Quote", ",": "Comma", ".": "Period", "?": "Slash"}
    kind = "Key" if character.isalpha() else "Digit"
    return names.get(character) or kind + character.upper()


def key(id, label, width="w-12"):
    return f"""+view {id} events=click class="{KEY} {width}" {{
        +text {id}-label content={quote(label)} class="{LABEL}" }}"""


class Keyboard:
    def __init__(self):
        self.shift = False
        self.seat = None
        # What has the focus, below our own search field
        self.targets = []
        self.searching = False

    def label(self, character):
        return character.upper() if self.shift else character

    def draw(self):
        rows = ""
        for i, row in enumerate(ROWS):
            keys = [key(f"k{i}-{j}", self.label(c)) for j, c in enumerate(row)]
            if i == 0:
                keys.append(key("k-backspace", "Delete", "w-20"))
            if i == 2:
                keys.append(key("k-enter", "Enter", "w-20"))
            if i == 3:
                keys.insert(0, key("k-shift", "Shift", "w-20"))
            rows += f'+view row{i} class="flex gap-1 justify-center" {{ {" ".join(keys)} }}'
        bottom = [key("k-emoji", "Emoji", "w-20"), key("k-space", "", "w-96")]
        bottom += [key("k-tab", "Tab", "w-20")]
        send(
            f"""+view keyboard order=950000
                class="absolute bottom-0 left-0 w-full flex flex-col gap-1 p-2 bg-zinc-800"
            {{
                +view picker-place class="flex justify-center"
                {rows}
                +view row4 class="flex gap-1 justify-center" {{ {" ".join(bottom)} }}
            }}"""
        )

    def press(self, key, code, text=None):
        # It belongs to whoever is using it.
        send(f"@keyboard screen seat={self.seat}")
        text = f"text={quote(text)}" if text else ""
        shift = "mod-shift" if self.shift else ""
        send(f".keydown screen key={quote(key)} code={code} {text} {shift}")
        send(f".keyup screen key={quote(key)} code={code} {shift}")

    def click(self, id):
        if id.startswith("emoji-"):
            emoji = list(EMOJI)[int(id[6:])]
            if self.targets:
                send(f".text {self.targets[-1]} text={emoji} seat={self.seat}")
        elif id == "k-emoji":
            self.close_picker() if self.searching else self.open_picker()
        elif id == "k-shift":
            self.shift = not self.shift
            self.draw_labels()
        elif id == "k-space":
            self.press(" ", "Space", " ")
        elif id == "k-backspace":
            self.press("Backspace", "Backspace")
        elif id in ("k-enter", "k-tab"):
            self.press(id[2:].title(), id[2:].title())
        else:
            row, column = id[1:].split("-")
            character = ROWS[int(row)][int(column)]
            self.press(self.label(character), code(character), self.label(character))
            if self.shift:
                self.shift = False
                self.draw_labels()

    def draw_labels(self):
        labels = [
            f"@text k{i}-{j}-label content={quote(self.label(c))}"
            for i, row in enumerate(ROWS)
            for j, c in enumerate(row)
        ]
        color = "bg-blue-600" if self.shift else "bg-zinc-700"
        send(*labels, f'@view k-shift class="{KEY} {color} w-20"')

    def open_picker(self):
        self.searching = True
        send(
            """@view picker-place {
                +view picker focus-over class="flex flex-col gap-2 p-2 w-[640px]" {
                    +text-field search placeholder="Search emoji"
                    +view results class="flex flex-wrap gap-1"
                }
            }"""
        )
        self.search("")
        send(f".focus search seat={self.seat}")

    def close_picker(self):
        # The app's field has never lost the focus, and gets the keys again.
        self.searching = False
        send("-view picker")

    def search(self, words):
        found = [
            f"""+view emoji-{i} events=click class="{KEY} w-12" {{
                +text emoji-{i}-text content={emoji} class="text-xl text-white" }}"""
            for i, (emoji, names) in enumerate(EMOJI.items())
            if all(word in names for word in words.lower().split())
        ]
        send(
            f"""-view results @view picker {{
                +view results class="flex flex-wrap gap-1" {{ {" ".join(found)} }} }}"""
        )

    def run(self):
        # As an input method, it learns what has the focus. It doesn't take any keys.
        send("+keyboard screen name=Screen", "+ime screen-keyboard")
        self.draw()
        for command in commands():
            if command.op != "!" or command.kind == "ack":
                continue
            if command.target == "screen-keyboard":
                target = command["target"]
                is_own = "picker" in target or "search" in target
                if command.kind == "focus" and not is_own:
                    self.targets.append(target)
                elif command.kind == "blur" and target in self.targets:
                    self.targets.remove(target)
                elif command.kind == "blur" and self.searching:
                    self.close_picker()
            elif command.kind == "click":
                self.seat = command["seat"]
                self.click(command.target)
            elif command.kind == "input":
                self.search(command["value"])
            ack(command, command.kind in ("click", "input", "change"))


Keyboard().run()
