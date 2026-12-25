#!/usr/bin/env python3
"""An input method for accented letters.

- Hold a letter for its variants, and pick one with its number, the arrow keys or
  the mouse, as on a Mac.
- Type an accent and then a letter: ' and e make é. The accent and Space make the
  accent itself.
"""

import unicodedata

from byo import ack, commands, quote, send
from candidates import Candidates

VARIANTS = {
    "a": "àáâäæãåā",
    "c": "çćč",
    "e": "èéêëēėę",
    "i": "ìíîïīį",
    "l": "ł",
    "n": "ñń",
    "o": "òóôöœøõō",
    "s": "ßśš",
    "u": "ùúûüū",
    "y": "ÿý",
    "z": "žźż",
}
# As combining characters
ACCENTS = {"'": "\u0301", "`": "\u0300", "^": "\u0302", "~": "\u0303", '"': "\u0308"}


class Accents:
    def __init__(self):
        self.candidates = Candidates()
        self.accent = None  # typed, and waiting for its letter
        self.letter = None  # held

    def key(self, event):
        """Returns whether the key is taken."""
        key, target, seat = event["key"], event["target"], event["seat"]
        modified = event["mod-ctrl"] or event["mod-alt"] or event["mod-meta"]

        if self.letter:
            return self.pick(key, event, target, seat)

        if self.accent:
            if key in ("Shift", "AltGraph", "CapsLock"):
                return False
            accent, self.accent = self.accent, None
            if key == "Backspace":
                send(f'.compose {target} text="" seat={seat}')
                return True
            both = unicodedata.normalize("NFC", (event["text"] or "") + ACCENTS[accent])
            if len(both) == 1 and event["text"]:
                send(f".text {target} text={both} seat={seat}")
                return True
            send(f".text {target} text={quote(accent)} seat={seat}")
            return key == " "

        if modified:
            return False
        if event["text"] in ACCENTS and not event["repeat"]:
            self.accent = event["text"]
            send(f'.compose {target} text={quote(self.accent)} spans="0-1 dead" seat={seat}')
            return True
        if event["repeat"] and (key or "").lower() in VARIANTS:
            self.letter = key
            self.show(0, target, seat)
            return True
        return False

    def variants(self):
        variants = VARIANTS[self.letter.lower()]
        return [v.upper() if self.letter.isupper() and v != "ß" else v for v in variants]

    def show(self, selected, target, seat):
        self.target, self.seat = target, seat
        self.candidates.show(self.variants(), selected, target, seat)

    def pick(self, key, event, target, seat):
        variants, selected = self.variants(), self.candidates.selected
        if event["repeat"]:
            return True
        if key in ("ArrowLeft", "ArrowRight"):
            step = 1 if key == "ArrowRight" else -1
            self.show((selected + step) % len(variants), target, seat)
            return True
        if key.isdigit() and 0 < int(key) <= len(variants):
            self.insert(int(key) - 1)
            return True
        if key in ("Enter", " "):
            self.insert(selected)
            return True
        self.close()
        return key == "Escape"

    def insert(self, index):
        # The letter is there already.
        text = self.variants()[index]
        send(f".text {self.target} text={text} delete-before=1 seat={self.seat}")
        self.close()

    def close(self):
        self.letter = None
        self.candidates.hide()

    def run(self):
        send("+ime accents")
        for command in commands():
            if command.op == ".":
                self.candidates.respond(command)
                continue
            handled = False
            if command.kind == "keydown":
                handled = self.key(command)
            elif command.kind == "blur":
                self.accent = None
                self.close()
            elif command.kind == "click" and self.letter:
                self.insert(int(command.target[1:]))
                handled = True
            if command.op == "!":
                ack(command, handled)


Accents().run()
