//! What keys do: they type, delete, move the caret, or are held for others.

use super::*;

impl Service {
    // -- Keys ----------------------------------------------------------------------

    /// The field hears of this before anything that is typed next.
    pub(super) fn return_focus(&self) {
        // Someone who scrolls through the emoji has given them the keys.
        if !self.page.categories().is_empty()
            && let Some(field) = self.field()
        {
            let seat = [val("seat", &*field.seat)];
            self.out
                .batch(|em| em.message("focus", &field.target, &seat));
        }
    }

    /// Shift is held, not only on for the start of a sentence.
    fn holds_shift(&self) -> bool {
        matches!(self.shift, Shift::Once)
            || self
                .fingers
                .iter()
                .any(|f| matches!(f.doing, Doing::Shifting { .. }))
    }

    fn press(&mut self, key: &str, sign: &Sign, repeats: bool, releases: bool) {
        self.return_focus();
        // As on a real keyboard, Ctrl and a letter is a shortcut, and no text.
        let is_command = self.mods.is_command();
        let mut props = vec![val("key", key)];
        if !sign.code.is_empty() {
            props.push(val("code", &*sign.code));
        }
        let is_named = sign.text.is_empty() && !matches!(key, "Backspace" | "Delete");
        let moves = ["Arrow", "Page", "Home", "End"]
            .iter()
            .any(|k| key.starts_with(k));
        // Small keyboards have no Caps Lock: pressed twice, Shift stays, and selects with arrows, too.
        let stays = self.shift == Shift::Locked && !self.board.is_large;
        let has_shift =
            sign.has_shift || (is_named || is_command) && self.holds_shift() || moves && stays;
        flag_if(&mut props, "mod-shift", has_shift);
        self.mods.flags(&mut props);
        let mut down = props.clone();
        if !sign.text.is_empty() && !is_command {
            down.push(val("text", &*sign.text));
        }
        flag_if(&mut down, "repeat", repeats);
        self.out.batch(|em| {
            em.message("keydown", KEYS, &down)?;
            match releases {
                true => em.message("keyup", KEYS, &props),
                false => Ok(()),
            }
        });
        if releases {
            self.mods.release_once(&self.out);
        }
    }

    /// A key that types nothing itself
    pub(super) fn press_named(&mut self, key: &str) {
        let sign = Sign {
            code: key.to_owned(),
            ..Sign::default()
        };
        self.press(key, &sign, false, true);
    }

    /// One of a computer keyboard, which can change where the caret is
    pub(super) fn press_other(&mut self, key: &str, repeats: bool) {
        let sign = Sign {
            code: key.to_owned(),
            ..Sign::default()
        };
        self.finish_composing();
        self.press(key, &sign, repeats, false);
        self.release(key);
        self.forget_text();
        if self.shift == Shift::Once {
            self.shift = Shift::Off;
        }
    }

    pub(super) fn release(&mut self, key: &str) {
        let mut props = vec![val("key", key), val("code", key)];
        self.mods.flags(&mut props);
        self.out.batch(|em| em.message("keyup", KEYS, &props));
        self.mods.release_once(&self.out);
    }

    /// Nobody knows what is before the caret until the field says so.
    fn forget_text(&mut self) {
        if let Some(field) = self.fields.last_mut() {
            field.before = None;
        }
        self.word.clear();
        self.spaced_at = None;
        self.turning = None;
        self.look_later();
    }

    /// Text as keys, so that nothing can overtake anything else
    pub(super) fn type_raw(&mut self, sign: &Sign) {
        let mut chars = sign.text.chars();
        // What isn't a single character has no name as a key.
        let key = match (chars.next(), chars.next()) {
            (Some(_), None) => sign.text.as_str(),
            _ => "Unidentified",
        };
        self.press(key, sign, false, true);
        self.typed(&sign.text);
    }

    pub(super) fn type_sign(&mut self, sign: &Sign) {
        if self.mods.is_command() {
            let key = sign.text.to_lowercase();
            self.finish_composing();
            self.press(&key, sign, false, true);
            self.forget_text();
            if self.shift == Shift::Once {
                self.shift = Shift::Off;
            }
            return;
        }
        let mut sign = sign.clone();
        let mut chars = sign.text.chars();
        let one = chars.next().filter(|_| chars.next().is_none());
        // Accents wait for the letter after them.
        if let Some(accent) = self.accent.take() {
            let typed = one.and_then(|one| full::compose(accent, one));
            match (typed, one) {
                (Some(letter), _) => sign = Sign::of(letter),
                (None, Some(' ')) => sign = Sign::of(full::alone(accent)),
                _ => self.type_raw(&Sign::of(full::alone(accent))),
            }
        } else if let Some(accent) = one.filter(|c| full::is_accent(*c) && self.board.is_large) {
            self.accent = Some(accent);
            self.mods.release_once(&self.out);
            self.shift_was_used();
            return;
        }
        self.before_sign(&sign.text);
        if let Some(smart) = self.smart(&sign.text) {
            sign = Sign::of_text(smart);
        }
        self.type_raw(&sign);
        if self.page == Page::Numbers && sign.text == "'" && self.layout().is_plain() {
            // It is in the middle of a word.
            self.page = Page::Letters;
        }
    }

    /// Quotes that look like those in books, and a dash for two of them
    fn smart(&mut self, text: &str) -> Option<&'static str> {
        let has_words = self.field().is_some_and(Field::has_sentences);
        if !self.options.has_smart_punctuation || !has_words || !self.choice().is_plain() {
            return None;
        }
        let before = self.field()?.before.clone()?;
        let last = before.chars().next_back();
        let opens = last.is_none_or(|c| c.is_whitespace() || "([{“‘„«–—".contains(c));
        let language = self
            .layout()
            .id
            .split(['-', '+'])
            .next()
            .unwrap_or_default();
        let [open, close] = match language {
            "de" | "cs" | "sk" | "sl" | "bg" | "is" | "et" | "lt" | "ka" => ["„", "“"],
            "pl" | "ro" | "hu" | "hr" | "sr" | "mk" | "nl" => ["„", "”"],
            "fr" | "ru" | "uk" | "be" | "no" | "el" | "es" | "it" | "pt" | "hy" | "kk" => {
                ["«", "»"]
            }
            "sv" | "fi" => ["”", "”"],
            "en" | "tr" | "da" | "ca" | "id" | "lv" | "sq" | "hi" | "th" => ["“", "”"],
            _ => return None,
        };
        match text {
            "\"" => Some(if opens { open } else { close }),
            "'" if !opens => Some("’"),
            "-" if last == Some('-') => {
                self.delete_back(1);
                Some("—")
            }
            _ => None,
        }
    }

    /// Delete what is before the caret, as keys.
    pub(super) fn delete_back(&mut self, count: usize) {
        for _ in 0..count {
            self.press_named("Backspace");
            if let Some(field) = self.fields.last_mut() {
                field.deleted();
            }
        }
    }

    pub(super) fn typed(&mut self, text: &str) {
        self.has_declined = false;
        self.spaced_at = None;
        let is_plain = self.choice().is_plain();
        if let Some(field) = self.fields.last_mut() {
            match is_plain {
                true => field.typed(text),
                // An input method makes something else of it.
                false => field.before = None,
            }
        }
        self.look_later();
        self.shift_was_used();
    }

    fn shift_was_used(&mut self) {
        // Whoever holds Shift gets more capital letters.
        let mut is_held = false;
        for finger in &mut self.fingers {
            if let Doing::Shifting { is_used } = &mut finger.doing {
                (*is_used, is_held) = (true, true);
            }
        }
        if !is_held && self.shift == Shift::Once {
            self.shift = Shift::Off;
        }
        self.update_shift();
    }

    pub(super) fn type_space(&mut self) {
        if self.mods.is_command() {
            self.type_sign(&Sign::of(' '));
            return;
        }
        if self.accent.is_some() {
            self.type_sign(&Sign {
                code: "Space".to_owned(),
                ..Sign::of(' ')
            });
            return;
        }
        // With a few keys, it is also what chooses the word.
        if self.commit_nine(" ") {
            self.spaced_at = Some(self.now);
            return;
        }
        let is_plain = self.choice().is_plain();
        let is_second = self.spaced_at.is_some_and(|at| self.now - at < TWICE);
        let can_end = self.field().is_some_and(Field::can_end);
        let has_stop = self.options.has_full_stops && !self.layout().stop.is_empty();
        if is_second && can_end && is_plain && has_stop {
            // As keys, so that it can't overtake the first space.
            self.delete_back(1);
            let stop = self.layout().stop;
            self.type_raw(&Sign::of_text(stop));
        }
        self.before_sign(" ");
        let space = Sign {
            code: "Space".to_owned(),
            ..Sign::of(' ')
        };
        self.type_raw(&space);
        self.spaced_at = Some(self.now);
        if matches!(self.page, Page::Numbers | Page::Symbols) {
            self.page = Page::Letters;
        }
    }

    /// Begin a sentence with a capital letter, unless someone wants something else.
    pub(super) fn update_shift(&mut self) {
        if matches!(self.shift, Shift::Once | Shift::Locked) {
            return;
        }
        let is_start = self.field().is_some_and(Field::is_at_start);
        let is_wanted = self.options.has_capitals
            && is_start
            && !self.has_declined
            && !self.mods.is_command()
            && self.nine.is_empty()
            && self.layout().has_capitals();
        self.shift = if is_wanted { Shift::Auto } else { Shift::Off };
    }

    pub(super) fn press_shift(&mut self) {
        let is_second = self.shifted_at.is_some_and(|at| self.now - at < TWICE);
        self.shifted_at = (!is_second).then_some(self.now);
        self.shift = match self.shift {
            Shift::Locked => Shift::Off,
            _ if is_second => Shift::Locked,
            Shift::Off => Shift::Once,
            Shift::Auto | Shift::Once => {
                self.has_declined = true;
                Shift::Off
            }
        };
    }

    /// Backspace deletes what is after the caret while Shift or Alt is held, as small keyboards have no other key for that.
    /// Terminals have their own ideas about these.
    pub(super) fn is_forward(&self) -> bool {
        let is_terminal = self.field().is_some_and(|f| f.purpose == Purpose::Terminal);
        let has_alt =
            self.mods.has(Mod::Alt) && !self.mods.has(Mod::Ctrl) && !self.mods.has(Mod::Meta);
        !self.board.is_large && !is_terminal && (self.holds_shift() || has_alt)
    }

    /// Returns the name of the key that it was.
    pub(super) fn backspace(&mut self, repeats: bool) -> &'static str {
        if !self.nine.is_empty() {
            self.pop_nine();
            return "Backspace";
        }
        if self.is_forward() {
            // It is about this key, not about Shift or Alt and Delete.
            let had_alt = self.mods.get(Mod::Alt);
            self.mods.hold(Mod::Alt, Held::Off, &self.out);
            let sign = Sign {
                code: "Delete".to_owned(),
                ..Sign::default()
            };
            self.press("Delete", &sign, repeats, false);
            self.look_later();
            // Someone who goes on holding it goes on deleting.
            self.mods.hold(Mod::Alt, had_alt, &self.out);
            for finger in &mut self.fingers {
                if let Doing::Shifting { is_used } = &mut finger.doing {
                    *is_used = true;
                }
            }
            return "Delete";
        }
        if self.accent.take().is_some() || !repeats && self.take_back() {
            return "Backspace";
        }
        let sign = Sign {
            code: "Backspace".to_owned(),
            ..Sign::default()
        };
        self.press("Backspace", &sign, repeats, false);
        self.has_declined = false;
        self.spaced_at = None;
        if let Some(field) = self.fields.last_mut() {
            field.deleted();
        }
        self.word.deleted();
        self.look_later();
        self.update_shift();
        self.update_words();
        "Backspace"
    }

    // -- A few large keys -------------------------------------------------------------

    /// A key with several letters was released, `way` from where it was pressed.
    pub(super) fn act_pad(&mut self, pad: Pad, way: usize) {
        match pad {
            Pad::Flick(all) => {
                let text = Some(all[way]).filter(|t| !t.is_empty()).unwrap_or(all[0]);
                if self.options.is_multitap && way == 0 && all[0] != "、" {
                    return self.turn_key(&all.concat());
                }
                self.type_raw(&Sign::of_text(text));
                self.kana = text.chars().next();
            }
            Pad::Change => {
                if let Some(new) = self.kana.and_then(pads::changed) {
                    self.delete_back(1);
                    self.type_raw(&Sign::of(new));
                    self.kana = Some(new);
                }
            }
            Pad::Next if !self.nine.is_empty() => {
                self.nine.chosen += 1;
                self.show_nine();
            }
            // Japanese has candidates, which this goes through.
            Pad::Next if self.turning.take().is_none() && !self.choice().is_plain() => {
                self.press_named("ArrowRight");
            }
            Pad::Next => {}
            Pad::Turns(all) => {
                self.commit_nine("");
                self.turn_key(all);
            }
            Pad::Several(all) => {
                let is_text = self.field().is_some_and(|f| f.purpose.has_words());
                let can_guess = !self.options.is_multitap && is_text;
                if can_guess && self.has_words() {
                    self.push_nine(all);
                } else {
                    let own = self.layout().own.iter();
                    let own = own.filter(|(c, _)| all.contains(*c));
                    let own: String = own.map(|(_, more)| *more).collect();
                    let digit = digit_of(all);
                    self.turn_key(&format!("{all}{own}{digit}"));
                }
            }
        }
    }

    /// The first letter of a key, or the next one if it is pressed again soon
    fn turn_key(&mut self, all: &str) {
        let letters: Vec<char> = all.chars().filter(|c| *c != ' ').collect();
        let again = self
            .turning
            .take()
            .filter(|t| t.all == all && t.until > self.now);
        let (index, is_large) = match &again {
            Some(turn) => ((turn.index + 1) % letters.len().max(1), turn.is_large),
            None => (0, self.shift != Shift::Off),
        };
        let Some(letter) = letters.get(index).copied() else {
            return;
        };
        if again.is_some() {
            self.delete_back(1);
        } else if !letter.is_alphabetic() {
            self.before_sign(&letter.to_string());
        }
        let large = self.layout().large(letter).filter(|_| is_large);
        self.type_raw(&Sign::of(large.unwrap_or(letter)));
        self.kana = Some(letter);
        self.turning = Some(Turn {
            all: all.to_owned(),
            index,
            is_large,
            until: self.now + TURNS,
        });
    }
}

/// The digit that is on a key with letters, as on any phone
pub(super) fn digit_of(letters: &str) -> &'static str {
    match letters {
        "abc" | "абвг" | "абвгґ" | "αβγ" | "דהו" => "2",
        "def" | "дежз" | "дежзє" | "δεζ" | "אבג" => "3",
        "ghi" | "ийкл" | "ийклії" | "ηθι" | "מםנן" => "4",
        "jkl" | "мноп" | "κλμ" | "יכךל" => "5",
        "mno" | "рсту" | "νξο" | "זחט" => "6",
        "pqrs" | "фхцч" | "πρσς" | "רשת" => "7",
        "tuv" | "шщъы" | "шщ" | "шщъ" | "τυφ" | "צץק" => "8",
        _ => "9",
    }
}
