#!/usr/bin/env python3
"""A simple input method for Japanese.

Type romaji, and it turns into kana. Space goes through the candidates of a very
small dictionary, one word at a time, and the arrow keys go to other words. Enter takes
what is there, and Escape goes back or throws it away.
F8 turns the input method off and on.
"""

from byo import ack, commands, quote, send
from candidates import Candidates

VOWELS = "aiueo"
ROWS = {
    "": "あいうえお", "k": "かきくけこ", "s": "さしすせそ", "t": "たちつてと",
    "n": "なにぬねの", "h": "はひふへほ", "m": "まみむめも", "r": "らりるれろ",
    "g": "がぎぐげご", "z": "ざじずぜぞ", "d": "だぢづでど", "b": "ばびぶべぼ",
    "p": "ぱぴぷぺぽ",
}  # fmt: skip
KANA = {c + v: k for c, row in ROWS.items() for v, k in zip(VOWELS, row)}
KANA |= {"ya": "や", "yu": "ゆ", "yo": "よ", "wa": "わ", "wo": "を", "nn": "ん"}
KANA |= {"shi": "し", "chi": "ち", "tsu": "つ", "fu": "ふ", "ji": "じ"}
KANA |= {"-": "ー", ",": "、", ".": "。"}
SMALL = {"a": "ゃ", "u": "ゅ", "o": "ょ"}
for consonant in "kstnhmrgzbp":
    for vowel, small in SMALL.items():
        KANA[f"{consonant}y{vowel}"] = KANA[f"{consonant}i"] + small
for spelling, kana in {"sh": "し", "ch": "ち", "j": "じ"}.items():
    KANA |= {spelling + vowel: kana + small for vowel, small in SMALL.items()}

DICTIONARY = {
    "にほん": ["日本", "二本"],
    "にほんご": ["日本語"],
    "かんじ": ["漢字", "感じ", "幹事"],
    "かな": ["仮名"],
    "わたし": ["私"],
    "せかい": ["世界"],
    "こんにちは": ["今日は"],
    "とうきょう": ["東京"],
    "ねこ": ["猫"],
    "いぬ": ["犬"],
    "き": ["木", "気"],
    "ひと": ["人"],
    "は": ["は"],
    "が": ["が"],
    "の": ["の"],
    "すし": ["寿司"],
}


def to_kana(romaji):
    """Kana for the start of `romaji`, and the rest that isn't a syllable yet."""
    kana = ""
    while romaji:
        length = next((n for n in (3, 2, 1) if romaji[:n] in KANA), 0)
        if length:
            kana += KANA[romaji[:length]]
            romaji = romaji[length:]
        elif len(romaji) > 1 and romaji[0] == romaji[1]:
            kana, romaji = kana + "っ", romaji[1:]
        elif len(romaji) > 1 and romaji[0] == "n" and romaji[1] not in "y":
            kana, romaji = kana + "ん", romaji[1:]
        elif len(romaji) > 2 or (len(romaji) == 2 and romaji[1] not in "yhs"):
            kana, romaji = kana + romaji[0], romaji[1:]
        else:
            break
    return kana, romaji


def to_words(kana):
    """Split at the longest words in the dictionary. Each comes with its candidates."""
    words = []
    while kana:
        lengths = range(len(kana), 0, -1)
        length = next((n for n in lengths if kana[:n] in DICTIONARY), 0)
        if length:
            word = kana[:length]
            words.append(DICTIONARY[word] + [word])
        elif words and len(words[-1]) == 1:
            words[-1][0] += kana[0]
        else:
            words.append([kana[0]])
        kana = kana[length or 1 :]
    return words


class Kana:
    def __init__(self):
        self.candidates = Candidates()
        self.enabled = True
        self.clear()

    def clear(self):
        self.kana, self.romaji = "", ""
        self.stop_converting()

    def stop_converting(self):
        # Candidates of each word, which of them is chosen, and the word that Space
        # is about
        self.words, self.choices, self.active = [], [], 0
        self.candidates.hide()

    def chosen(self):
        return [word[choice] for word, choice in zip(self.words, self.choices)]

    def text(self):
        return "".join(self.chosen()) or self.kana + self.romaji

    def compose(self, target, seat):
        spans, end = [], 0
        for i, word in enumerate(self.chosen()):
            start, end = end, end + len(word)
            spans.append(f"{start}-{end} {'active' if i == self.active else 'converted'}")
        spans = quote(", ".join(spans))
        send(f".compose {target} text={quote(self.text())} spans={spans} seat={seat}")

    def convert(self, target, seat):
        self.compose(target, seat)
        self.candidates.hide()
        choice = self.choices[self.active]
        self.candidates.show(self.words[self.active], choice, target, seat)

    def commit(self, target, seat):
        send(f".text {target} text={quote(self.text())} seat={seat}")
        self.clear()

    def key(self, event):
        """Returns whether the key is taken."""
        key, target, seat = event["key"], event["target"], event["seat"]
        self.target, self.seat = target, seat
        if key == "F8":
            if self.text():
                self.commit(target, seat)
            self.enabled = not self.enabled
            return True
        if event["mod-ctrl"] or event["mod-alt"] or event["mod-meta"]:
            return False
        text = (event["text"] or "").lower()

        if text.isascii() and (text.isalpha() or (self.text() and text in "-,.")) and text:
            if not self.enabled:
                return False
            if self.words:
                self.commit(target, seat)
            kana, self.romaji = to_kana(self.romaji + text)
            self.kana += kana
            self.compose(target, seat)
            return True
        if not self.text():
            return False

        # From here on, everything is about what is being composed.
        if key == " ":
            if not self.words:
                self.kana += "ん" if self.romaji == "n" else self.romaji
                self.romaji = ""
                self.words = to_words(self.kana)
                self.choices = [0] * len(self.words)
            else:
                choice = self.choices[self.active] + 1
                self.choices[self.active] = choice % len(self.words[self.active])
            self.convert(target, seat)
        elif key in ("ArrowLeft", "ArrowRight") and self.words:
            step = 1 if key == "ArrowRight" else -1
            self.active = (self.active + step) % len(self.words)
            self.convert(target, seat)
        elif key == "Enter":
            if self.romaji == "n":
                self.kana, self.romaji = self.kana + "ん", ""
            self.commit(target, seat)
        elif key == "Escape" and self.words:
            self.stop_converting()
            self.compose(target, seat)
        elif key == "Escape":
            self.clear()
            self.compose(target, seat)
        elif key == "Backspace":
            if self.words:
                self.stop_converting()
            elif self.romaji:
                self.romaji = self.romaji[:-1]
            else:
                self.kana = self.kana[:-1]
            self.compose(target, seat)
        elif event["text"]:
            self.commit(target, seat)
            return False
        return True

    def run(self):
        send("+ime kana")
        for command in commands():
            if command.op == ".":
                self.candidates.respond(command)
                continue
            handled = False
            if command.kind == "keydown":
                handled = self.key(command)
            elif command.kind == "blur":
                # The compositor has inserted what was there.
                self.clear()
            elif command.kind == "click" and self.words:
                self.choices[self.active] = int(command.target[1:])
                self.convert(self.target, self.seat)
                handled = True
            if command.op == "!":
                ack(command, handled)


Kana().run()
