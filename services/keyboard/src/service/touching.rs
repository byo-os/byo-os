//! What fingers do on the keys.

use byo_kit::{tr, tr_now};

use super::*;

/// A finger that goes that far over the keys, compared with one of them, draws a word.
const DRAWS: f64 = 1.1;

/// Another finger that comes back within that time, while the first one moves the caret, selects more.
const TAPS: Duration = Duration::from_millis(450);
/// It was only a tap, and didn't hold anything.
const TAP: Duration = Duration::from_millis(260);

/// What a tap with another finger selects, the first time and so on
const SELECTS: [&str; 4] = ["word", "line", "paragraph", "all"];

/// What is above a finger that holds a key
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Choices {
    Signs(Vec<Sign>),
    Languages,
    Spots(Vec<Spot>),
    /// A word that shouldn't be offered again
    Never(String),
    /// What can be done with the text
    Tools,
}

/// Another finger, while the first one moves the caret
#[derive(Debug, Clone, Default)]
pub(super) struct Selecting {
    /// It is on the keys, so what the first one passes is selected.
    is_held: bool,
    pressed_at: Option<Instant>,
    /// It has selected something by moving.
    has_moved: bool,
    taps: usize,
    lifted_at: Option<Instant>,
}

fn is_letter(key: &Key) -> bool {
    matches!(&key.act, Act::Type(sign) if sign.text.chars().all(char::is_alphabetic))
}

impl Service {
    pub(super) fn wants(&self) -> Wants {
        let source = self.choice().source;
        let has_candidates = source.is_some_and(layouts::has_candidates);
        let is_secret = self.field().is_some_and(Field::is_secret);
        let purpose = self.field().map(|f| f.purpose).unwrap_or_default();
        let has_mods = match self.options.modifiers {
            Modifiers::Always => true,
            Modifiers::Never => false,
            Modifiers::Auto => purpose.has_commands(),
        };
        let is_sideways = self.screen.1 < 500.0;
        let above = match () {
            () if has_candidates && !is_secret => Above::Candidates,
            () if self.has_bar() && !self.page.has_grid() => match self.fitting.wide {
                Some(count) => Above::Words(count, true),
                None => Above::Words(self.offered(), false),
            },
            () => Above::Nothing,
        };
        Wants {
            screen: self.screen,
            is_phone: self.is_phone(),
            scale: self.options.scale,
            layout: self.layout(),
            page: self.page,
            purpose,
            level: self.level(),
            has_globe: self.choices.len() > 1,
            above,
            spot: if is_sideways {
                self.options.spot_sideways
            } else {
                self.options.spot
            },
            moved: self.carried.or(self.options.moved),
            has_few: self.has_few(),
            has_digits: self.options.has_digits,
            has_mods,
            // A terminal needs them all the time.
            has_arrows: self.options.has_arrows || has_mods && purpose.has_commands(),
            has_functions: self.options.has_functions,
            extra: self.options.extra,
            has_emoji: !is_secret && !purpose.has_commands() && !purpose.has_pad(),
            can_dictate: self.options.can_dictate && self.can_dictate && purpose.has_words(),
            has_tools: self.options.has_tools && self.has_tools && purpose.has_words(),
            has_track: self.options.has_track,
            has_stickers: self.options.has_stickers && !self.stickers.is_empty(),
            is_mac: self.desk.is_mac,
            is_calculator: self.options.is_calculator,
        }
    }

    fn level(&self) -> full::Level {
        full::Level {
            // At the start of a sentence, only letters change. Nobody has pressed Shift to get other signs.
            shift: self.shift == Shift::Once,
            caps: matches!(self.shift, Shift::Auto | Shift::Locked),
            third: self.mods.has(Mod::Third),
        }
    }

    /// The layout has a few large keys here, as someone wants that.
    pub(super) fn has_few(&self) -> bool {
        let layout = self.layout();
        let is_secret = self.field().is_some_and(Field::is_secret);
        !is_secret && self.options.pads.iter().any(|p| p == layout.id) && pads::has(layout)
    }

    /// A finger can already mean the new keys.
    pub(super) fn update_board(&mut self) {
        if self.screen.0 > 0.0 {
            self.board = Board::new(&self.wants());
        }
    }

    /// Someone wants it to go away.
    pub(super) fn act_hide(&mut self) {
        if self.options.show == Show::Pinned && self.fields.is_empty() {
            self.choose_setting("show", "auto");
            self.options.show = Show::Auto;
        } else {
            self.is_dismissed = true;
        }
    }

    /// Do what a key is for, once it is released.
    pub(super) fn act(&mut self, act: &Act) {
        match act {
            Act::Type(sign) => {
                self.finish_composing();
                self.turning = None;
                self.type_sign(sign);
            }
            Act::Space => {
                self.turning = None;
                self.type_space();
            }
            Act::Return => {
                self.turning = None;
                self.finish_composing();
                self.before_sign("\n");
                self.press_named("Enter");
                self.typed("\n");
                self.page = Page::Letters;
            }
            Act::Page(page) => {
                self.category = usize::from(!page.categories().is_empty());
                self.page = *page;
            }
            Act::Globe => self.choose((self.choice + 1) % self.choices.len().max(1)),
            Act::Hide => self.act_hide(),
            Act::Category(index) => {
                self.category = *index;
                if let (Page::Emoji, Some((name, _))) =
                    (self.page, self.page.categories().get(*index))
                {
                    let to = [val("category", *name)];
                    self.out
                        .batch(|em| em.message("navigate", "characters", &to));
                }
            }
            Act::Caps => {
                self.shift = match self.shift {
                    Shift::Locked => Shift::Off,
                    _ => Shift::Locked,
                }
            }
            Act::Mod(one) => {
                self.mods.turn(*one, &self.out);
                self.update_shift();
            }
            Act::Word(index) => self.pick(*index),
            Act::Move(spot) => self.put(*spot),
            Act::Dictate => self.dictate(),
            // These counted when they were pressed, or need to know where the finger went.
            Act::Tools | Act::Shift | Act::Backspace | Act::Named(_) | Act::Pad(_) => {}
        }
        self.update_board();
        self.update_words();
    }

    /// Have it somewhere else, also the next time.
    pub(super) fn put(&mut self, spot: Spot) {
        let is_sideways = self.screen.1 < 500.0;
        let key = if is_sideways {
            "place-sideways"
        } else {
            "place"
        };
        self.options.set(key, spot.name());
        self.choose_setting(key, spot.name());
        self.drop_fingers();
        self.carried = None;
        self.reveals = true;
    }

    /// What a finger is on counts now, as it is released, or as the next one is already there: whoever types with two
    /// thumbs means the first key first.
    fn finish(&mut self, index: usize) {
        let finger = &mut self.fingers[index];
        let (at, from) = (finger.at, finger.from);
        let back_to = finger.back_to.take();
        let doing = std::mem::replace(&mut finger.doing, Doing::Done);
        let has_typed = match doing {
            Doing::Pressing { key: Some(key), .. } => {
                self.linger(&key, at, from);
                match &key.act {
                    Act::Pad(pad) => {
                        self.act_pad(*pad, pads::direction(at.0 - from.0, at.1 - from.1));
                        self.update_words();
                    }
                    Act::Type(sign) => {
                        // Before it is typed, so that it is a part of the word already.
                        if is_letter(&key) {
                            self.touch_letter(sign, at);
                        }
                        self.act(&key.act);
                    }
                    act => self.act(act),
                }
                matches!(key.act, Act::Type(_))
            }
            Doing::Drawing { path } => {
                if !self.draw_word(&path) {
                    // It was no word, so it is the key where it ends.
                    let key = self.board.at(at.0, at.1).filter(|k| is_letter(k)).cloned();
                    if let Some(key) = key {
                        self.act(&key.act);
                    }
                }
                true
            }
            Doing::Choosing { popup, choices, .. } => {
                // Someone who only taps chooses afterwards.
                if popup.is_list && popup.chosen.is_none() {
                    self.opened = Some((popup, choices));
                    return self.update_board();
                }
                self.chosen(&popup, choices)
            }
            Doing::Repeating { name, .. } => {
                self.release(name);
                false
            }
            Doing::Shifting { is_used } => {
                if is_used && self.shift != Shift::Locked {
                    self.shift = Shift::Off;
                    self.update_shift();
                }
                false
            }
            Doing::Moving { .. } => {
                self.selecting = Selecting::default();
                self.look_later();
                false
            }
            Doing::Selecting => {
                self.lift_selecting();
                false
            }
            Doing::Carrying { .. } => {
                self.drop_carried();
                false
            }
            Doing::Pressing { key: None, .. } | Doing::Paging | Doing::Done => false,
        };
        if let Some(page) = back_to.filter(|_| has_typed) {
            self.page = page;
        }
        self.update_board();
    }

    /// One of what is above a finger was chosen. Returns whether it is text.
    fn chosen(&mut self, popup: &Popup, choices: Choices) -> bool {
        let Some(index) = popup.chosen else {
            return false;
        };
        match choices {
            Choices::Languages => self.choose(index),
            Choices::Spots(spots) => {
                if let Some(spot) = spots.get(index) {
                    self.put(*spot);
                }
            }
            Choices::Never(word) => self.never(&word),
            Choices::Tools => self.change_text(helping::TOOLS[index].0),
            Choices::Signs(signs) => {
                if let Some(sign) = signs.get(index) {
                    self.finish_composing();
                    self.type_sign(sign);
                    self.update_words();
                }
                return true;
            }
        }
        false
    }

    /// One of a list was pressed that has stayed there.
    pub(super) fn choose_opened(&mut self, id: &str) {
        let index = id.strip_prefix("popup-").and_then(|i| i.parse().ok());
        if let Some((mut popup, choices)) = self.opened.take() {
            popup.chosen = index.filter(|i| *i < popup.items.len());
            self.chosen(&popup, choices);
            self.update_board();
        }
    }

    /// None of them mean anything any more.
    pub(super) fn drop_fingers(&mut self) {
        for index in 0..self.fingers.len() {
            let doing = std::mem::replace(&mut self.fingers[index].doing, Doing::Done);
            if let Doing::Repeating { name, .. } = doing {
                self.release(name);
            }
        }
        self.selecting = Selecting::default();
        self.track.stop(&self.out);
    }

    fn linger(&mut self, key: &Key, at: (f64, f64), from: (f64, f64)) {
        if let Some(label) = self.preview_of(key, at, from) {
            self.lingering.retain(|(old, ..)| old.id != key.id);
            self.lingering
                .push((key.clone(), label, self.now + LINGERS));
        }
    }

    /// What is shown above a finger on a key
    pub(super) fn preview_of(&self, key: &Key, at: (f64, f64), from: (f64, f64)) -> Option<String> {
        let is_secret = self.field().is_some_and(Field::is_secret);
        // Where keys are large, one sees them next to the finger.
        let is_small = key.at.w < 50.0;
        match &key.act {
            Act::Pad(Pad::Flick(all)) => {
                let way = pads::direction(at.0 - from.0, at.1 - from.1);
                let text = all[way];
                (!text.is_empty()).then(|| text.to_owned())
            }
            Act::Type(sign) if self.options.has_previews && !is_secret && is_small => {
                Some(sign.label.clone())
            }
            _ => None,
        }
    }

    /// The key below a finger, where letters that are likely next are a bit larger than they look
    fn key_at(&self, at: (f64, f64)) -> Option<Key> {
        let found = match &self.likely {
            Some((_, likely)) => {
                let of = |c: char| {
                    let small = c.to_lowercase().next().unwrap_or(c);
                    likely.get(&small).copied().unwrap_or(0.0)
                };
                self.board.at_likely(at.0, at.1, &of)
            }
            None => self.board.at(at.0, at.1),
        };
        found.cloned()
    }

    /// Know which letters probably come next, before a finger is there.
    pub(super) fn update_likely(&mut self) {
        let can = self.options.corrects && self.can_draw_or_correct();
        let word = self
            .field()
            .filter(|_| can)
            .and_then(|f| Some(byo_words::last_word(f.before.as_deref()?).to_owned()));
        match word {
            None => self.likely = None,
            Some(word) if self.likely.as_ref().is_some_and(|l| l.0 == word) => {}
            Some(word) => {
                let next = self.library.next_letters(&word);
                self.likely = (!next.is_empty()).then_some((word, next));
            }
        }
    }

    fn can_draw_or_correct(&self) -> bool {
        let is_text = self.field().is_some_and(|f| f.purpose.has_words());
        is_text && self.page == Page::Letters && !self.board.is_large && self.has_words()
    }

    pub(super) fn touch(&mut self, id: String, at: (f64, f64), on_screen: (f64, f64)) {
        for index in 0..self.fingers.len() {
            let doing = &self.fingers[index].doing;
            if matches!(
                doing,
                Doing::Pressing { .. } | Doing::Choosing { .. } | Doing::Drawing { .. }
            ) {
                self.finish(index);
            }
        }
        self.fingers.retain(|f| f.id != id);
        self.opened = None;
        let is_moving = |f: &Finger| matches!(f.doing, Doing::Moving { .. });
        let key = self.key_at(at);
        let mut back_to = None;
        let doing = match key.as_ref().map(|k| &k.act) {
            // The first one is on the space bar, so this one is about the selection.
            _ if self.fingers.iter().any(is_moving) => {
                self.selecting.is_held = true;
                self.selecting.has_moved = false;
                self.selecting.pressed_at = Some(self.now);
                Doing::Selecting
            }
            _ if self.board.is_handle(at.1) => Doing::Carrying {
                from: on_screen,
                start: (self.board.x, self.board.y),
            },
            Some(Act::Shift) => {
                self.press_shift();
                Doing::Shifting { is_used: false }
            }
            // Emoji come once it is released, as their view would be below the finger.
            Some(Act::Page(page))
                if !page.has_grid() && !key.as_ref().is_some_and(|k| k.is_quiet) =>
            {
                back_to = Some(std::mem::replace(&mut self.page, *page));
                Doing::Paging
            }
            Some(Act::Backspace) => {
                self.turning = None;
                Doing::Repeating {
                    name: self.backspace(false),
                    next: self.now + REPEATS_AFTER,
                    count: 0,
                }
            }
            Some(Act::Tools) => {
                let names = helping::TOOLS
                    .iter()
                    .map(|t| tr_now!(t.1).to_owned())
                    .collect();
                let key = key.clone().unwrap_or_else(|| self.board.keys[0].clone());
                Doing::Choosing {
                    popup: Popup::new(&key, names, true, &self.board, self.screen),
                    choices: Choices::Tools,
                    key,
                }
            }
            Some(Act::Named(name)) => {
                let name = *name;
                self.press_other(name, false);
                let repeats =
                    name.starts_with("Arrow") || name.starts_with("Page") || name == "Delete";
                match repeats {
                    true => Doing::Repeating {
                        name,
                        next: self.now + REPEATS_AFTER,
                        count: 0,
                    },
                    false => Doing::Done,
                }
            }
            _ => Doing::Pressing {
                key,
                held_at: Some(self.now + HOLD),
            },
        };
        self.feel();
        self.update_board();
        self.fingers.push(Finger {
            id,
            at,
            from: at,
            doing,
            back_to,
        });
    }

    pub(super) fn slide(&mut self, id: &str, at: (f64, f64), on_screen: (f64, f64)) {
        let Some(index) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let place = (at.0 + self.board.x, at.1 + self.board.y);
        let below = self.key_at(at);
        let now = self.now;
        let can_draw = self.can_draw() && self.fingers.len() == 1;
        let size = self.board.key_size();
        let finger = &mut self.fingers[index];
        finger.at = at;
        let gone = (at.0 - finger.from.0).hypot(at.1 - finger.from.1);
        let has_moved = gone > 12.0;
        match &mut finger.doing {
            // Where it goes decides what it is.
            Doing::Pressing {
                key: Some(key),
                held_at,
            } if matches!(key.act, Act::Pad(Pad::Flick(_))) => {
                if has_moved {
                    *held_at = None;
                }
            }
            Doing::Pressing { key, held_at } => {
                let is_other = key.as_ref().map(|k| &k.id) != below.as_ref().map(|k| &k.id);
                if can_draw
                    && gone > DRAWS * size
                    && key.as_ref().is_some_and(is_letter)
                    && below.as_ref().is_none_or(is_letter)
                {
                    finger.doing = Doing::Drawing {
                        path: vec![finger.from, at],
                    };
                } else if is_other && !(can_draw && gone < DRAWS * size) {
                    // Those that count when they are pressed weren't.
                    let counts =
                        |k: &Key| matches!(k.act, Act::Shift | Act::Backspace | Act::Named(_));
                    *key = below.filter(|k| !counts(k));
                    *held_at = Some(now + HOLD);
                }
            }
            Doing::Drawing { path } => {
                let is_new = path
                    .last()
                    .is_none_or(|l| (l.0 - at.0).hypot(l.1 - at.1) > 2.0);
                if is_new && path.len() < 2000 {
                    path.push(at);
                }
            }
            // From Shift or the key for other keys to a letter: it is only for that one.
            Doing::Shifting { is_used: false } | Doing::Paging => {
                let is_sign = |k: &Key| matches!(k.act, Act::Type(_));
                if let Some(key) = below.filter(is_sign).filter(|_| has_moved) {
                    finger.doing = Doing::Pressing {
                        key: Some(key),
                        held_at: Some(now + HOLD),
                    };
                }
            }
            Doing::Moving { last } => {
                let steps = |to: f64, from: f64, step: f64| ((to - from) / step).trunc() as i32;
                let across = steps(at.0, last.0, STEP.0);
                let down = steps(at.1, last.1, STEP.1);
                last.0 += f64::from(across) * STEP.0;
                last.1 += f64::from(down) * STEP.1;
                if (across, down) != (0, 0) {
                    let extends = self.selecting.is_held;
                    self.selecting.has_moved |= extends;
                    self.selecting.taps = 0;
                    self.move_caret(across, down, extends);
                }
            }
            Doing::Carrying { from, start } => {
                let (across, down) = (on_screen.0 - from.0, on_screen.1 - from.1);
                self.carried = Some((start.0 + across, start.1 + down));
                self.update_board();
            }
            Doing::Choosing { popup, .. } => popup.choose(place.0, place.1),
            _ => {}
        }
    }

    /// It stays where someone has put it.
    fn drop_carried(&mut self) {
        if self.carried.take().is_some() {
            let (x, y) = (self.board.x, self.board.y);
            let value = format!("{x:.0} {y:.0}");
            self.options.set("moved", &value);
            self.choose_setting("moved", &value);
        }
    }

    pub(super) fn lift(&mut self, id: &str) {
        if let Some(index) = self.fingers.iter().position(|f| f.id == id) {
            self.finish(index);
            self.fingers.retain(|f| f.id != id);
        }
    }

    /// Something else has taken the finger away.
    pub(super) fn cancel(&mut self, id: &str) {
        let Some(index) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let finger = self.fingers.remove(index);
        match finger.doing {
            Doing::Repeating { name, .. } => self.release(name),
            Doing::Moving { .. } => {
                self.selecting = Selecting::default();
                self.look_later();
            }
            Doing::Selecting => self.selecting.is_held = false,
            Doing::Carrying { .. } => self.drop_carried(),
            _ => {}
        }
        if let Some(page) = finger.back_to {
            self.page = page;
        }
        self.update_board();
    }

    /// A key was held for a while.
    pub(super) fn hold(&mut self, index: usize) {
        let (key, at) = match &self.fingers[index] {
            Finger {
                doing: Doing::Pressing { key: Some(key), .. },
                at,
                ..
            } => (key.clone(), *at),
            _ => return,
        };
        let list = |names: Vec<String>| Popup::new(&key, names, true, &self.board, self.screen);
        let doing = match &key.act {
            Act::Space => {
                self.finish_composing();
                // Without a field that says what is in it, arrows do that.
                Doing::Moving { last: at }
            }
            Act::Globe if self.choices.len() > 1 => {
                let names = self.choices.iter().map(|c| c.layout.name.to_owned());
                Doing::Choosing {
                    popup: list(names.collect()),
                    choices: Choices::Languages,
                    key: key.clone(),
                }
            }
            Act::Hide => {
                let spots = self.spots();
                let names = spots.iter().map(|s| name_of(*s).to_owned()).collect();
                Doing::Choosing {
                    popup: list(names),
                    choices: Choices::Spots(spots),
                    key: key.clone(),
                }
            }
            Act::Word(index) => {
                let Some(offer) = self
                    .shown_offers()
                    .get(*index)
                    .filter(|o| o.kind != writing::Kind::Typed)
                else {
                    return;
                };
                Doing::Choosing {
                    popup: list(vec![tr!("Don’t Suggest Again").to_owned()]),
                    choices: Choices::Never(offer.text.clone()),
                    key: key.clone(),
                }
            }
            Act::Type(_) | Act::Pad(Pad::Several(_)) => {
                let signs = match &key.act {
                    Act::Type(sign) => self.variants(sign),
                    // As on any phone, the digit is the first one.
                    Act::Pad(Pad::Several(all)) => {
                        let digit = typing::digit_of(all).chars();
                        Some(digit.chain(all.chars()).map(Sign::of).collect())
                    }
                    _ => None,
                };
                let Some(mut signs) = signs else {
                    return;
                };
                let labels = signs.iter().map(|s| s.label.clone()).collect();
                let mut popup = Popup::new(&key, labels, false, &self.board, self.screen);
                // The key itself is below the finger, also at the sides of the screen, where the others move on.
                if let Some(index) = popup.chosen {
                    signs[..=index].rotate_left(1);
                    popup.items[..=index].rotate_left(1);
                }
                Doing::Choosing {
                    popup,
                    choices: Choices::Signs(signs),
                    key: key.clone(),
                }
            }
            _ => return,
        };
        self.fingers[index].doing = doing;
        self.feel();
    }

    /// Where it can be on this screen
    fn spots(&self) -> Vec<Spot> {
        let is_wide = self.screen.0 >= 600.0;
        let all = [
            Spot::Full,
            Spot::Left,
            Spot::Right,
            Spot::Split,
            Spot::Floating,
        ];
        let fits = |s: &Spot| match s {
            Spot::Split => is_wide,
            Spot::Floating => is_wide && self.screen.1 >= 500.0,
            _ => true,
        };
        all.into_iter().filter(fits).collect()
    }

    /// A key and what is similar to it, if there is anything
    fn variants(&self, sign: &Sign) -> Option<Vec<Sign>> {
        let layout = self.layout();
        if sign.text == ".com" {
            let own = [layout.domain].into_iter().filter(|d| !d.is_empty());
            let all = [".com"].into_iter().chain(own).chain([".org", ".net"]);
            return Some(all.map(Sign::of_text).collect());
        }
        let mut chars = sign.text.chars();
        let one = chars.next().filter(|_| chars.next().is_none())?;
        // What input methods make of a key has no variants.
        if self.page == Page::Letters && !layout.is_plain() {
            return None;
        }
        let mut others = layout.variants(one);
        if self.options.is_multilingual && self.page == Page::Letters && others.len() > 1 {
            // Those of the other languages that someone writes come right after its own.
            let own = layout.own_variants(one);
            let all = self.choices.iter().map(|c| c.layout);
            let all = all.filter(|l| l.is_plain() && l.has_latin() == layout.has_latin());
            let more: Vec<char> = all.flat_map(|l| l.own_variants(one)).collect();
            let mut sorted: Vec<char> = Vec::new();
            for letter in own.into_iter().chain(more) {
                if others.contains(&letter) && !sorted.contains(&letter) {
                    sorted.push(letter);
                }
            }
            others.retain(|c| !sorted.contains(c));
            sorted.extend(others);
            others = sorted;
        }
        let all = others.into_iter().map(Sign::of);
        let all: Vec<Sign> = [sign.clone()].into_iter().chain(all).collect();
        (all.len() > 1).then_some(all)
    }

    // -- The caret -------------------------------------------------------------------------

    /// Move the caret by so many characters and lines.
    fn move_caret(&mut self, across: i32, down: i32, extends: bool) {
        let Some(field) = self.field() else {
            return;
        };
        let has_verbs = field.has_text && self.choice().is_plain();
        let (target, seat) = (field.target.clone(), field.seat.clone());
        // Without lines, up and down could mean anything.
        let down = if field.has_lines { down } else { 0 };
        // A finger goes where the caret should go, whichever way the text runs.
        let steps = [
            (
                across,
                "character",
                ["left", "right"],
                ["ArrowLeft", "ArrowRight"],
            ),
            (
                down,
                "row",
                ["backward", "forward"],
                ["ArrowUp", "ArrowDown"],
            ),
        ];
        for (count, by, ways, keys) in steps {
            let to = usize::from(count > 0);
            for _ in 0..count.unsigned_abs() {
                match has_verbs {
                    true => {
                        let mut props =
                            vec![val("by", by), val("to", ways[to]), val("seat", &*seat)];
                        flag_if(&mut props, "extend", extends);
                        self.out.batch(|em| em.message("move", &target, &props));
                    }
                    // An input method may have something there that isn't finished.
                    false => self.press_arrow(keys[to], extends),
                }
            }
        }
        self.word.clear();
        self.offers.clear();
        self.fitting.clear();
        if let Some(field) = self.fields.last_mut() {
            field.before = None;
        }
    }

    fn press_arrow(&mut self, key: &str, extends: bool) {
        let before = self.mods.get(Mod::Shift);
        if extends {
            self.mods.hold(Mod::Shift, Held::Locked, &self.out);
        }
        self.press_named(key);
        self.mods.hold(Mod::Shift, before, &self.out);
    }

    /// The other finger was lifted. If it was only a tap, it selects a word, the next time a line, and so on.
    fn lift_selecting(&mut self) {
        let selecting = &mut self.selecting;
        selecting.is_held = false;
        let was_tap = selecting.pressed_at.is_some_and(|at| self.now - at < TAP);
        if !was_tap || selecting.has_moved {
            selecting.taps = 0;
            return;
        }
        let is_next = selecting.lifted_at.is_some_and(|at| self.now - at < TAPS);
        selecting.taps = if is_next { selecting.taps + 1 } else { 1 };
        selecting.lifted_at = Some(self.now);
        let by = SELECTS[(selecting.taps - 1).min(SELECTS.len() - 1)];
        if let Some(field) = self.field().filter(|f| f.has_text) {
            let props = [val("by", by), val("seat", &*field.seat)];
            let target = field.target.clone();
            self.out.batch(|em| em.message("select", &target, &props));
        }
    }
}

fn name_of(spot: Spot) -> &'static str {
    match spot {
        // Translators: The keyboard on the screen is as wide as the screen
        Spot::Full => tr!("Full Width"),
        Spot::Left => tr!("Left-Handed"),
        Spot::Right => tr!("Right-Handed"),
        // Translators: The on-screen keyboard in two halves, one for each hand
        Spot::Split => tr!("Split"),
        // Translators: The on-screen keyboard floats above everything else
        Spot::Floating => tr!("Floating"),
    }
}
