//! What fingers do on the keys, and when the keyboard is there.
//!
//! Its keys work like those of any other: they go through the input methods, to whatever has the focus. Pressing them
//! doesn't change that.

use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo::screens::{Place, Screen, Screens};
use byo_kit::device;
use byo_kit::keys::KeyStyle;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page as Out, Part, Parts, flag_if};
use byo_kit::props::{get, has, number};

use crate::board::{Act, Board, CANDIDATES, Key, Page, Purpose, Sign, Wants};
use crate::desk::{self, Around, Desk};
use crate::draw::{self, Look, Popup, ShiftLook};
use crate::field::{Capitals, Field};
use crate::layouts::{self, Layout};

/// The settings, in the domain `keyboard`, and what they are by default
pub const SETTINGS: [(&str, &str); 9] = [
    ("show", "auto"),
    ("layouts", "auto"),
    ("size", "normal"),
    ("capitals", "true"),
    ("full-stops", "true"),
    ("previews", "true"),
    // The panel on a desktop: whether it is there, how wide it is, and whether it has F1 and so on
    ("panel", "false"),
    ("panel-width", ""),
    ("function-keys", "false"),
];

/// How long a key is held until it does something else
const HOLD: Duration = Duration::from_millis(380);
/// Backspace goes on after that,
const REPEATS_AFTER: Duration = Duration::from_millis(420);
/// slowly at first, and up to that fast.
const REPEATS: (u64, u64) = (110, 28);

/// Pressed twice within that, Shift stays, and two spaces are a full stop.
const TWICE: Duration = Duration::from_millis(400);

/// The letter can still be seen for a moment, however fast someone types.
const LINGERS: Duration = Duration::from_millis(70);

/// The next field often gets the focus right after the last one has lost it.
const HIDES_AFTER: Duration = Duration::from_millis(90);

/// How long a field gets for what was typed, before anyone asks what is in it
const SETTLED: Duration = Duration::from_millis(90);
/// How often someone looks whether the caret is elsewhere, as nobody says so
const LOOKS_AGAIN: Duration = Duration::from_millis(1000);

/// How long a window takes to get to another screen
const HANDED_OVER: Duration = Duration::from_millis(600);

/// How far a finger moves for the caret to get to the next character or line
const STEP: (f64, f64) = (9.0, 22.0);

/// The keyboard as others see it, the input method that learns what has the focus, and the space that all takes
pub const KEYS: &str = "screen-keys";
const IME: &str = "screen-ime";
const SPACE: &str = "space";
const TRAY: &str = "tray";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shift {
    Off,
    /// For the start of a sentence, which nobody has pressed
    Auto,
    Once,
    Locked,
}

/// When it is there
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    /// On a phone, and if someone has touched the field
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq)]
enum Doing {
    /// It is on a key, which counts once it is released. If it is held until then, that means something else.
    Pressing {
        key: Option<Key>,
        held_at: Option<Instant>,
    },
    /// Backspace, which counts at once
    Repeating { next: Instant, count: u32 },
    /// Shift is held. Whether something was typed since
    Shifting { is_used: bool },
    /// It has pressed the key for other keys, and can go on to one of them. Those before it are back then.
    Paging,
    /// The caret follows it.
    Moving { last: (f64, f64) },
    /// It chooses one of what is above it.
    Choosing {
        popup: Popup,
        signs: Vec<Sign>,
        key: Key,
    },
    /// Whatever it does means nothing any more.
    Done,
}

#[derive(Debug, Clone)]
struct Finger {
    id: String,
    /// In the view with the keys
    at: (f64, f64),
    from: (f64, f64),
    doing: Doing,
    /// The keys that come back once it has typed something
    back_to: Option<Page>,
}

/// The source of `byo-input` with accents for real keyboards. Here, letters are held for those.
const INTERNATIONAL: &str = "us-international";

/// One of the languages that the globe goes through
#[derive(Clone, Copy)]
struct Choice {
    /// Of `byo-input`, unless it needs none
    source: Option<&'static str>,
    layout: &'static Layout,
}

impl Choice {
    /// Its keys type what is on them, without anything in between.
    fn is_plain(&self) -> bool {
        self.source.is_none_or(|s| s == INTERNATIONAL)
    }

    fn is(&self, other: &Self) -> bool {
        self.source == other.source && self.layout.id == other.layout.id
    }
}

pub struct Service {
    out: SharedOut,
    board: Board,
    // What there is
    screen: (f64, f64),
    /// The main screen is that of a phone.
    is_main_phone: bool,
    screens: Screens,
    /// The screen with what has the focus, if there is a phone next to others
    on: Option<String>,
    /// The last question about where that is, and when to ask again, as a window can go to another screen
    measured: Option<u64>,
    measures_at: Option<Instant>,
    /// Of the keyboards of the computer, and its language
    xkb: String,
    language: String,
    /// What `byo-input` has: the sources that people have chosen
    sources: Vec<String>,
    /// The one that is used now, which can be known before the others
    source: Option<String>,
    // The settings
    show: Show,
    layouts: Option<Vec<&'static Layout>>,
    scale: f64,
    has_capitals: bool,
    has_full_stops: bool,
    has_previews: bool,
    // What someone does
    /// What has the focus, the last one on top
    fields: Vec<Field>,
    /// The last field was touched, not clicked.
    was_touched: bool,
    /// Someone has a real keyboard, and uses that.
    has_keys: bool,
    /// Someone doesn't want it for this field.
    is_dismissed: bool,
    is_shown: bool,
    hides_at: Option<Instant>,
    page: Page,
    category: usize,
    shift: Shift,
    shifted_at: Option<Instant>,
    /// Someone has turned off the capital letter that comes by itself, until they type something.
    has_declined: bool,
    choices: Vec<Choice>,
    choice: usize,
    /// The one that was used before a field that wants Latin letters
    left: Option<usize>,
    fingers: Vec<Finger>,
    /// The last key was a space, at that time.
    spaced_at: Option<Instant>,
    /// Letters above keys that aren't pressed any more
    lingering: Vec<(Key, String, Instant)>,
    asks_at: Option<Instant>,
    /// The last question about the text, and whether something was typed since
    asked: Option<u64>,
    /// The caret should be in sight once we know where it is.
    reveals: bool,
    seq: u64,
    now: Instant,
    // What others know
    has_frame: bool,
    has_pad: bool,
    seat: String,
    /// It has come to another screen since it was last seen.
    has_jumped: bool,
    /// The screen that it is on, unless that is the main one
    placed_on: Option<String>,
    placed: Vec<Prop>,
    padded: Vec<Prop>,
    reserved: Option<Vec<Prop>>,
    keys: Parts,
    grid: Parts,
    above: Parts,
    pub desk: Desk,
    /// What the menu bar has, and its icon
    tray: Option<Vec<Prop>>,
}

/// What the property of a flag or value of an object is now, after `+` or `@`
fn merge(old: Option<String>, props: &[Prop], name: &str, is_new: bool) -> Option<String> {
    match get(props, name) {
        Some(value) => Some(value.to_owned()),
        None if is_new || has(props, name) => None,
        None => old,
    }
}

/// Our own objects, which can have our name in front of them
fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn choices(sources: &[String], layouts: &[&'static Layout]) -> Vec<Choice> {
    let plain = |source| {
        let all = layouts.iter();
        all.map(move |layout| Choice { source, layout })
    };
    let has_plain = sources.iter().any(|s| s == "abc");
    let mut all: Vec<Choice> = Vec::new();
    for source in sources {
        match layouts::of_source(source) {
            Some(layout) => all.push(Choice {
                source: Some(layout.id),
                layout,
            }),
            None if source == "abc" => all.extend(plain(None)),
            None if source == INTERNATIONAL && !has_plain => {
                all.extend(plain(Some(INTERNATIONAL)));
            }
            None => {}
        }
    }
    if all.is_empty() {
        all.extend(plain(None));
    }
    all
}

impl Service {
    /// `xkb` is what the keyboards of the computer have, and `language` its own one, until someone says more.
    pub fn new(out: SharedOut, xkb: String, language: String) -> Self {
        let layouts = layouts::with_latin(layouts::guess(&xkb, &language));
        let choices = choices(&[], &layouts);
        Self {
            out,
            board: Board::default(),
            screen: (0.0, 0.0),
            is_main_phone: false,
            screens: Screens::default(),
            on: None,
            measured: None,
            measures_at: None,
            xkb,
            language,
            sources: Vec::new(),
            source: None,
            show: Show::Auto,
            layouts: None,
            scale: 1.0,
            has_capitals: true,
            has_full_stops: true,
            has_previews: true,
            fields: Vec::new(),
            was_touched: false,
            has_keys: false,
            is_dismissed: false,
            is_shown: false,
            hides_at: None,
            page: Page::Letters,
            category: 1,
            shift: Shift::Off,
            shifted_at: None,
            has_declined: false,
            choices,
            choice: 0,
            left: None,
            fingers: Vec::new(),
            spaced_at: None,
            lingering: Vec::new(),
            asks_at: None,
            asked: None,
            reveals: false,
            seq: 0,
            now: Instant::now(),
            has_frame: false,
            has_pad: false,
            seat: String::new(),
            placed_on: None,
            has_jumped: false,
            placed: Vec::new(),
            padded: Vec::new(),
            reserved: None,
            keys: Parts::default(),
            grid: Parts::default(),
            above: Parts::default(),
            desk: Desk::default(),
            tray: None,
        }
    }

    pub fn start(&mut self) {
        self.out.batch(|em| {
            em.observe_many(&[
                "appearance",
                "input-methods",
                "input-source",
                "system-language",
                "screen",
                "window-info",
                "key-bindings",
            ])?;
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "keyboard"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        self.update_frame();
    }

    /// Learn what has the focus, and have keys, but only if it can ever be there.
    fn update_frame(&mut self) {
        let is_wanted = self.show != Show::Never || self.desk.is_open;
        if is_wanted == self.has_frame {
            return;
        }
        self.has_frame = is_wanted;
        if is_wanted {
            let mut page = Out::new(());
            page.put("keyboard", KEYS, &[val("name", "On-Screen Keyboard")]);
            page.put("ime", IME, &[flag("on-screen")]);
            draw::frame(&mut page);
            page.send(&self.out);
            return;
        }
        self.desk.close(&self.out);
        self.fields.clear();
        self.fingers.clear();
        self.is_shown = false;
        self.has_pad = false;
        self.keys.clear();
        self.grid.clear();
        self.above.clear();
        (self.placed, self.padded) = (Vec::new(), Vec::new());
        self.seat.clear();
        self.placed_on = None;
        self.out.batch(|em| {
            if self.reserved.take().is_some() {
                em.destroy("reserve", SPACE)?;
            }
            em.destroy("view", "all")?;
            em.destroy("view", "screen")?;
            em.destroy("ime", IME)?;
            em.destroy("keyboard", KEYS)
        });
    }

    fn set(&mut self, key: &str, value: &str) {
        let is_on = value != "false";
        match key {
            "show" => {
                self.show = match value {
                    "always" => Show::Always,
                    "never" => Show::Never,
                    _ => Show::Auto,
                };
                self.update_frame();
            }
            "layouts" => {
                self.layouts = layouts::parse(value);
                self.update_choices();
            }
            "size" => {
                self.scale = match value {
                    "small" => 0.88,
                    "large" => 1.14,
                    _ => 1.0,
                }
            }
            "capitals" => {
                self.has_capitals = is_on;
                self.update_shift();
            }
            "full-stops" => self.has_full_stops = is_on,
            "previews" => self.has_previews = is_on,
            "panel" => {
                self.desk.is_open = value == "true";
                if !self.desk.is_open {
                    self.desk.close(&self.out);
                }
                self.update_frame();
            }
            "panel-width" => self.desk.width = value.parse().ok().filter(|w: &f64| w.is_finite()),
            "function-keys" => self.desk.has_functions = value == "true",
            _ => {}
        }
    }

    // -- Languages ---------------------------------------------------------------

    fn update_choices(&mut self) {
        let layouts = self.layouts.clone();
        let layouts = layouts.unwrap_or_else(|| layouts::guess(&self.xkb, &self.language));
        self.left = None;
        // English that is only there for addresses isn't what someone has chosen.
        let chosen = choices(&self.sources, &layouts);
        let now = self.choice();
        self.choice = chosen.iter().position(|c| c.is(&now)).unwrap_or(0);
        let new = choices(&self.sources, &layouts::with_latin(layouts));
        self.choices = new;
        if let Some(source) = self.source.clone() {
            self.hear_source(&source);
        }
    }

    fn choice(&self) -> Choice {
        let first = Choice {
            source: None,
            layout: &layouts::languages()[0],
        };
        self.choices.get(self.choice).copied().unwrap_or(first)
    }

    /// What is on the keys. Passwords don't go through input methods, so they need letters that are what they say.
    fn layout(&self) -> &'static Layout {
        let layout = self.choice().layout;
        let is_secret = self.field().is_some_and(Field::is_secret);
        if layout.has_latin() || !is_secret {
            return layout;
        }
        let mut all = self.choices.iter().map(|c| c.layout);
        all.find(|l| l.has_latin()).unwrap_or(&layouts::languages()[0])
    }

    /// Have Latin letters for an address or password, and what there was before for anything else.
    fn find_letters(&mut self) {
        let wants_latin = self.field().is_some_and(|f| f.purpose.wants_latin());
        let layout = self.choice().layout;
        if !wants_latin {
            self.choice = self.left.take().unwrap_or(self.choice);
        } else if layout.is_plain() && !layout.has_latin() {
            let mut all = self.choices.iter();
            if let Some(index) = all.position(|c| c.layout.has_latin() && c.is_plain()) {
                self.left = Some(std::mem::replace(&mut self.choice, index));
            }
        }
    }

    fn choose(&mut self, index: usize) {
        self.left = None;
        let Some(new) = self.choices.get(index).copied() else {
            return;
        };
        let old = std::mem::replace(&mut self.choice, index);
        let old = self.choices.get(old).and_then(|c| c.source);
        self.page = Page::Letters;
        self.shift = Shift::Off;
        if old != new.source {
            let source = new.source.unwrap_or("abc");
            self.source = Some(source.to_owned());
            // Whoever has pressed a key here may not be in a field.
            let seats = [self.field_seat(), self.seat.clone()];
            let seat = seats.into_iter().find(|s| !s.is_empty());
            let mut props = vec![val("source", source)];
            props.extend(seat.map(|seat| val("seat", seat)));
            let methods = "input:methods";
            self.out.batch(|em| em.message("use", methods, &props));
        }
        self.update_shift();
    }

    /// Someone types with another input method now, wherever they have chosen that.
    fn hear_source(&mut self, source: &str) {
        self.source = Some(source.to_owned());
        // With both, there is only one of them here.
        let has_own = self.choices.iter().any(|c| c.source == Some(INTERNATIONAL));
        let source = match source {
            INTERNATIONAL if !has_own => "abc",
            source => source,
        };
        if self.choice().source.unwrap_or("abc") == source {
            return;
        }
        let is_it = |c: &Choice| c.source.unwrap_or("abc") == source;
        if let Some(index) = self.choices.iter().position(is_it) {
            self.choice = index;
            self.update_shift();
        }
    }

    // -- When it is there ----------------------------------------------------------

    fn field(&self) -> Option<&Field> {
        self.fields.last()
    }

    fn field_seat(&self) -> String {
        self.field().map(|f| f.seat.clone()).unwrap_or_default()
    }

    fn is_phone(&self) -> bool {
        match &self.on {
            Some(id) => self.screens.is_phone(Some(id)),
            None => self.is_main_phone,
        }
    }

    /// Only a phone next to other screens makes a difference: it has the keyboard for what is on it, and the others don't
    /// need one.
    fn has_others(&self) -> bool {
        self.screens.len() > 1 && self.screens.iter().any(Screen::is_phone)
    }

    /// Ask where what has the focus is, as that says on which screen the keyboard has to be.
    fn measure(&mut self) {
        (self.measured, self.measures_at) = (None, None);
        let Some(target) = self.field().map(|f| f.target.clone()) else {
            return;
        };
        if !self.has_others() {
            return self.go_to(None);
        }
        self.seq += 1;
        self.measured = Some(self.seq);
        let seq = self.seq;
        self.out
            .batch(|em| em.request("measure", seq, &target, &[] as &[Prop]));
    }

    fn hear_place(&mut self, seq: u64, props: &[Prop]) {
        if self.measured != Some(seq) {
            return;
        }
        self.measured = None;
        // It is on a page that isn't shown, as after a window came from a monitor. Nobody can type there.
        if has(props, "hidden") {
            self.is_dismissed = true;
            return;
        }
        let of = |name| number(props, name);
        let half = |name| of(name).unwrap_or(0.0) / 2.0;
        let middle = of("x").zip(of("y"));
        let middle = middle.map(|(x, y)| (x + half("width"), y + half("height")));
        let screen = match middle {
            Some((x, y)) => self.screens.at(x, y),
            None => self.screens.main(),
        };
        self.go_to(screen.map(|s| s.id.clone()));
    }

    fn go_to(&mut self, on: Option<String>) {
        if self.on == on {
            return;
        }
        self.drop_fingers();
        // It hears of the size of another one a bit later.
        let screen = match &on {
            Some(id) => self.screens.get(id),
            None => self.screens.main(),
        };
        if let Some(screen) = screen {
            self.screen = (screen.place.width, screen.place.height);
        }
        self.on = on;
        self.reveals = true;
    }

    /// Screens are there, gone, or of another kind.
    fn changed_screens(&mut self) {
        let is_gone = |id: &String| self.screens.get(id).is_none();
        if !self.has_others() || self.on.as_ref().is_some_and(is_gone) {
            self.go_to(None);
        }
        self.measure();
    }

    /// The panel is only for desktops, also for those next to a phone.
    fn has_desk(&self) -> bool {
        !self.is_main_phone || self.screens.iter().any(|s| !s.is_phone())
    }

    fn is_wanted(&self) -> bool {
        // One of them is enough.
        if self.desk.is_open && !self.is_phone() {
            return false;
        }
        // Until we know on which screen it has to be, it stays as it is.
        if self.measured.is_some() && !self.is_shown {
            return false;
        }
        let may = match self.show {
            Show::Never => false,
            Show::Always => true,
            Show::Auto => self.was_touched || (self.is_phone() && !self.has_keys),
        };
        may && !self.is_dismissed && !self.fields.is_empty() && self.screen.0 > 0.0
    }

    fn update_shown(&mut self) {
        if self.is_wanted() {
            self.hides_at = None;
            if !self.is_shown {
                self.is_shown = true;
                self.reveals = true;
                self.asks_at = Some(self.now);
            }
        } else if self.is_shown {
            match self.hides_at {
                // Someone wants that, so it is no short moment between two fields.
                _ if !self.fields.is_empty() => self.hide(),
                None => self.hides_at = Some(self.now + HIDES_AFTER),
                Some(at) if at <= self.now => self.hide(),
                Some(_) => {}
            }
        }
    }

    fn hide(&mut self) {
        self.drop_fingers();
        self.is_shown = false;
        self.hides_at = None;
        self.asks_at = None;
        self.lingering.clear();
        self.page = Page::Letters;
        self.shift = Shift::Off;
    }

    fn focus(&mut self, props: &[Prop]) {
        let (Some(target), Some(seat)) = (get(props, "target"), get(props, "seat")) else {
            return;
        };
        self.desk.forget_real();
        let is_same = self.field().is_some_and(|f| f.target == target);
        let is_touched = has(props, "touch");
        self.was_touched = is_touched;
        self.has_keys &= !is_touched;
        self.is_dismissed = false;
        if is_same {
            // Someone has touched it once more, as they want the keyboard back.
            return self.measure();
        }
        let purpose = Purpose::parse(get(props, "purpose").unwrap_or_default());
        self.fields.retain(|f| f.target != target);
        self.fields.push(Field::new(target, seat, purpose));
        self.changed_field();
        self.measure();
    }

    fn blur(&mut self, props: &[Prop]) {
        self.desk.forget_real();
        let target = get(props, "target").unwrap_or_default();
        let was_last = self.field().is_some_and(|f| f.target == target);
        self.fields.retain(|f| f.target != target);
        if was_last {
            (self.measured, self.measures_at) = (None, None);
        }
        if was_last && !self.fields.is_empty() {
            self.changed_field();
            self.measure();
        }
    }

    fn changed_field(&mut self) {
        self.drop_fingers();
        self.find_letters();
        self.page = Page::Letters;
        self.shift = Shift::Off;
        self.has_declined = false;
        self.spaced_at = None;
        self.reveals = true;
        self.asks_at = Some(self.now);
        self.asked = None;
        let seat = self.field_seat();
        if self.seat != seat {
            self.out
                .batch(|em| em.patch("keyboard", KEYS, &[val("seat", &*seat)]));
            self.seat = seat;
        }
    }

    /// A key of any keyboard, before it gets to what has the focus
    fn key(&mut self, props: &[Prop]) {
        let is_ours = get(props, "keyboard").is_some_and(|k| local(k) == KEYS);
        // Those at the side of a phone are for the volume and so on.
        let is_typing = has(props, "text")
            || matches!(
                get(props, "key"),
                Some("Backspace" | "Delete" | "Enter" | "Tab" | "Escape")
            )
            || get(props, "key").is_some_and(|k| k.starts_with("Arrow"));
        if is_ours || !is_typing {
            return;
        }
        self.has_keys = true;
        self.was_touched = false;
        self.is_dismissed = true;
    }

    // -- Text ----------------------------------------------------------------------

    /// The field hears of this before anything that is typed next.
    fn return_focus(&self) {
        // Someone who scrolls through the emoji has given them the keys.
        if self.page == Page::Emoji
            && let Some(field) = self.field()
        {
            let seat = [val("seat", &*field.seat)];
            self.out
                .batch(|em| em.message("focus", &field.target, &seat));
        }
    }

    fn press(&self, key: &str, sign: &Sign, repeats: bool, releases: bool) {
        self.return_focus();
        let mut props = vec![val("key", key)];
        if !sign.code.is_empty() {
            props.push(val("code", &*sign.code));
        }
        flag_if(&mut props, "mod-shift", sign.has_shift);
        let mut down = props.clone();
        if !sign.text.is_empty() {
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
    }

    /// A key that types nothing itself
    fn press_named(&self, key: &str) {
        let sign = Sign {
            code: key.to_owned(),
            ..Sign::default()
        };
        self.press(key, &sign, false, true);
    }

    fn type_sign(&mut self, sign: &Sign) {
        let mut chars = sign.text.chars();
        // What isn't a single character has no name as a key.
        let key = match (chars.next(), chars.next()) {
            (Some(_), None) => sign.text.as_str(),
            _ => "Unidentified",
        };
        self.press(key, sign, false, true);
        self.typed(&sign.text);
        if self.page == Page::Numbers && sign.text == "'" && self.layout().is_plain() {
            // It is in the middle of a word.
            self.page = Page::Letters;
        }
    }

    fn typed(&mut self, text: &str) {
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

    fn type_space(&mut self) {
        let is_plain = self.choice().is_plain();
        let is_second = self.spaced_at.is_some_and(|at| self.now - at < TWICE);
        let can_end = self.field().is_some_and(Field::can_end);
        let has_stop = self.has_full_stops && !self.layout().stop.is_empty();
        if is_second && can_end && is_plain && has_stop {
            // As keys, so that it can't overtake the first space.
            self.press_named("Backspace");
            if let Some(field) = self.fields.last_mut() {
                field.deleted();
            }
            let stop = self.layout().stop;
            self.type_sign(&Sign::of_text(stop));
        }
        let space = Sign {
            text: " ".to_owned(),
            code: "Space".to_owned(),
            ..Sign::default()
        };
        self.press(" ", &space, false, true);
        self.typed(" ");
        self.spaced_at = Some(self.now);
        if matches!(self.page, Page::Numbers | Page::Symbols) {
            self.page = Page::Letters;
        }
    }

    /// Begin a sentence with a capital letter, unless someone wants something else.
    fn update_shift(&mut self) {
        if matches!(self.shift, Shift::Once | Shift::Locked) {
            return;
        }
        let is_start = self.field().is_some_and(Field::is_at_start);
        let is_wanted =
            self.has_capitals && is_start && !self.has_declined && self.layout().has_capitals();
        self.shift = if is_wanted { Shift::Auto } else { Shift::Off };
    }

    fn look_later(&mut self) {
        // What someone says until then is about the text before that.
        self.asked = None;
        self.asks_at = Some(self.now + SETTLED);
    }

    fn ask(&mut self) {
        self.asks_at = None;
        let Some(field) = self.field().filter(|_| self.is_shown) else {
            return;
        };
        if field.is_secret() {
            // Where the caret is comes with the text, so this is about all of the field.
            if self.reveals {
                let target = &field.target;
                self.out
                    .batch(|em| em.message("reveal", target, &[] as &[Prop]));
            }
            self.reveals = false;
            return;
        }
        // The text around the caret can be long, and only a bit of it matters.
        let props = [val("seat", &*field.seat), val("around", "200")];
        let target = field.target.clone();
        self.seq += 1;
        self.asked = Some(self.seq);
        let seq = self.seq;
        self.out
            .batch(|em| em.request("text-context", seq, &target, &props));
    }

    fn answer(&mut self, seq: u64, props: &[Prop]) {
        if self.asked != Some(seq) {
            return;
        }
        self.asked = None;
        let is_plain = self.choice().is_plain();
        let reveals = std::mem::take(&mut self.reveals);
        let now = self.now;
        let Some(field) = self.fields.last_mut() else {
            return;
        };
        let target = field.target.clone();
        if has(props, "error") {
            if reveals {
                self.out
                    .batch(|em| em.message("reveal", &target, &[] as &[Prop]));
            }
            return;
        }
        field.has_text = true;
        field.has_lines = has(props, "multiline");
        field.enter = get(props, "enter").and_then(crate::board::Enter::parse);
        field.capitals = Capitals::parse(get(props, "capitals").unwrap_or_default());
        field.hear(get(props, "before").unwrap_or_default());
        if !is_plain {
            field.before = None;
        }
        if field.has_sentences() && is_plain {
            self.asks_at = Some(now + LOOKS_AGAIN);
        }
        if reveals {
            // One line should be there with its edges, but a long text only has to be where one writes.
            let caret = get(props, "caret").filter(|_| field.has_lines);
            let index = caret.and(get(props, "caret-index"));
            let caret = caret.unwrap_or(&target);
            let index = index.map(|i| val("index", i));
            self.out
                .batch(|em| em.message("reveal", caret, index.as_slice()));
        }
        self.update_shift();
    }

    /// Move the caret by so many characters and lines.
    fn move_caret(&mut self, across: i32, down: i32) {
        let Some(field) = self.field() else {
            return;
        };
        let has_verbs = field.has_text && self.choice().is_plain();
        let (target, seat) = (field.target.clone(), field.seat.clone());
        // Without lines, up and down could mean anything.
        let down = if field.has_lines { down } else { 0 };
        let steps = [
            (across, "character", ["ArrowLeft", "ArrowRight"]),
            (down, "row", ["ArrowUp", "ArrowDown"]),
        ];
        for (count, by, keys) in steps {
            let to = usize::from(count > 0);
            for _ in 0..count.unsigned_abs() {
                match has_verbs {
                    true => {
                        let props = [
                            val("by", by),
                            val("to", ["backward", "forward"][to]),
                            val("seat", &*seat),
                        ];
                        self.out.batch(|em| em.message("move", &target, &props));
                    }
                    // An input method may have something there that isn't finished.
                    false => self.press_named(keys[to]),
                }
            }
        }
        if let Some(field) = self.fields.last_mut() {
            field.before = None;
        }
    }

    // -- Fingers -------------------------------------------------------------------

    fn wants(&self) -> Wants {
        let source = self.choice().source;
        let has_candidates = source.is_some_and(layouts::has_candidates);
        let is_secret = self.field().is_some_and(Field::is_secret);
        Wants {
            screen: self.screen,
            is_phone: self.is_phone(),
            scale: self.scale,
            layout: self.layout(),
            page: self.page,
            purpose: self.field().map(|f| f.purpose).unwrap_or_default(),
            is_shifted: self.shift != Shift::Off,
            has_globe: self.choices.len() > 1,
            has_candidates: has_candidates && !is_secret,
        }
    }

    /// A finger can already mean the new keys.
    fn update_board(&mut self) {
        if self.screen.0 > 0.0 {
            self.board = Board::new(&self.wants());
        }
    }

    /// Do what a key is for, once it is released.
    fn act(&mut self, act: &Act) {
        match act {
            Act::Type(sign) => self.type_sign(sign),
            Act::Space => self.type_space(),
            Act::Return => {
                self.press_named("Enter");
                self.typed("\n");
                self.page = Page::Letters;
            }
            Act::Page(page) => self.page = *page,
            Act::Globe => self.choose((self.choice + 1) % self.choices.len().max(1)),
            Act::Hide => self.is_dismissed = true,
            Act::Category(index) => self.category = *index,
            // These counted when they were pressed.
            Act::Shift | Act::Backspace => {}
        }
        self.update_board();
    }

    /// What a finger is on counts now, as it is released, or as the next one is already there: whoever types with two
    /// thumbs means the first key first.
    fn finish(&mut self, index: usize) {
        let finger = &mut self.fingers[index];
        let back_to = finger.back_to.take();
        let doing = std::mem::replace(&mut finger.doing, Doing::Done);
        let has_typed = match doing {
            Doing::Pressing { key: Some(key), .. } => {
                self.linger(&key);
                self.act(&key.act);
                matches!(key.act, Act::Type(_))
            }
            Doing::Choosing { popup, signs, .. } => {
                match popup.chosen {
                    Some(index) if popup.is_list => self.choose(index),
                    Some(index) => {
                        if let Some(sign) = signs.get(index) {
                            self.type_sign(sign);
                        }
                    }
                    None => {}
                }
                !popup.is_list
            }
            Doing::Repeating { .. } => {
                self.release_backspace();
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
                self.look_later();
                false
            }
            Doing::Pressing { key: None, .. } | Doing::Paging | Doing::Done => false,
        };
        if let Some(page) = back_to.filter(|_| has_typed) {
            self.page = page;
        }
        self.update_board();
    }

    fn release_backspace(&self) {
        let props = [val("key", "Backspace"), val("code", "Backspace")];
        self.out.batch(|em| em.message("keyup", KEYS, &props));
    }

    /// None of them mean anything any more.
    fn drop_fingers(&mut self) {
        let is_held = |f: &Finger| matches!(f.doing, Doing::Repeating { .. });
        if self.fingers.iter().any(is_held) {
            self.release_backspace();
        }
        for finger in &mut self.fingers {
            finger.doing = Doing::Done;
        }
    }

    fn linger(&mut self, key: &Key) {
        if let Some(label) = self.preview_of(key) {
            self.lingering.retain(|(old, ..)| old.id != key.id);
            self.lingering
                .push((key.clone(), label, self.now + LINGERS));
        }
    }

    /// What is shown above a finger on a key
    fn preview_of(&self, key: &Key) -> Option<String> {
        let is_secret = self.field().is_some_and(Field::is_secret);
        // Where keys are large, one sees them next to the finger.
        let is_small = self.screen.0 < 600.0;
        match &key.act {
            Act::Type(sign) if self.has_previews && !is_secret && is_small => {
                Some(sign.label.clone())
            }
            _ => None,
        }
    }

    fn press_shift(&mut self) {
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

    fn backspace(&mut self, repeats: bool) {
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
        self.look_later();
        self.update_shift();
    }

    fn touch(&mut self, id: String, at: (f64, f64)) {
        for index in 0..self.fingers.len() {
            let doing = &self.fingers[index].doing;
            if matches!(doing, Doing::Pressing { .. } | Doing::Choosing { .. }) {
                self.finish(index);
            }
        }
        self.fingers.retain(|f| f.id != id);
        let key = self.board.at(at.0, at.1).cloned();
        let mut back_to = None;
        let doing = match key.as_ref().map(|k| &k.act) {
            Some(Act::Shift) => {
                self.press_shift();
                Doing::Shifting { is_used: false }
            }
            // Emoji come once it is released, as their view would be below the finger.
            Some(Act::Page(page)) if !key.as_ref().is_some_and(|k| k.is_quiet) => {
                back_to = Some(std::mem::replace(&mut self.page, *page));
                Doing::Paging
            }
            Some(Act::Backspace) => {
                self.backspace(false);
                Doing::Repeating {
                    next: self.now + REPEATS_AFTER,
                    count: 0,
                }
            }
            _ => Doing::Pressing {
                key,
                held_at: Some(self.now + HOLD),
            },
        };
        self.update_board();
        self.fingers.push(Finger {
            id,
            at,
            from: at,
            doing,
            back_to,
        });
    }

    fn slide(&mut self, id: &str, at: (f64, f64)) {
        let Some(index) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let place = (
            at.0 + self.board.x,
            at.1 + self.screen.1 - self.board.height,
        );
        let below = self.board.at(at.0, at.1).cloned();
        let now = self.now;
        let finger = &mut self.fingers[index];
        finger.at = at;
        let has_moved = (at.0 - finger.from.0).hypot(at.1 - finger.from.1) > 12.0;
        match &mut finger.doing {
            Doing::Pressing { key, held_at } => {
                if key.as_ref().map(|k| &k.id) != below.as_ref().map(|k| &k.id) {
                    // Those that count when they are pressed weren't.
                    *key = below.filter(|k| !matches!(k.act, Act::Shift | Act::Backspace));
                    *held_at = Some(now + HOLD);
                }
            }
            // From Shift or the key for other keys to a letter: it is only for that one.
            Doing::Shifting { is_used: false } | Doing::Paging => {
                let is_letter = |k: &Key| matches!(k.act, Act::Type(_));
                if let Some(key) = below.filter(is_letter).filter(|_| has_moved) {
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
                self.move_caret(across, down);
            }
            Doing::Choosing { popup, .. } => popup.choose(place.0, place.1),
            _ => {}
        }
    }

    fn lift(&mut self, id: &str) {
        if let Some(index) = self.fingers.iter().position(|f| f.id == id) {
            self.finish(index);
            self.fingers.retain(|f| f.id != id);
        }
    }

    /// Something else has taken the finger away.
    fn cancel(&mut self, id: &str) {
        let Some(index) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let finger = self.fingers.remove(index);
        match finger.doing {
            Doing::Repeating { .. } => self.release_backspace(),
            Doing::Moving { .. } => self.look_later(),
            _ => {}
        }
        if let Some(page) = finger.back_to {
            self.page = page;
        }
        self.update_board();
    }

    /// A key was held for a while.
    fn hold(&mut self, index: usize) {
        let (key, at) = match &self.fingers[index] {
            Finger {
                doing: Doing::Pressing { key: Some(key), .. },
                at,
                ..
            } => (key.clone(), *at),
            _ => return,
        };
        let doing = match &key.act {
            Act::Space => {
                // Without a field that says what is in it, arrows do that.
                Doing::Moving { last: at }
            }
            Act::Globe if self.choices.len() > 1 => {
                let names = self.choices.iter().map(|c| c.layout.name.to_owned());
                let popup = Popup::new(&key, names.collect(), true, &self.board, self.screen);
                Doing::Choosing {
                    popup,
                    signs: Vec::new(),
                    key,
                }
            }
            Act::Type(sign) => {
                let Some(mut signs) = self.variants(sign) else {
                    return;
                };
                let labels = signs.iter().map(|s| s.label.clone()).collect();
                let mut popup = Popup::new(&key, labels, false, &self.board, self.screen);
                // The key itself is below the finger, also at the sides of the screen, where the others move on.
                if let Some(index) = popup.chosen {
                    signs[..=index].rotate_left(1);
                    popup.items[..=index].rotate_left(1);
                }
                Doing::Choosing { popup, signs, key }
            }
            _ => return,
        };
        self.fingers[index].doing = doing;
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
        let others = layout.variants(one);
        let all = others.into_iter().map(Sign::of);
        let all: Vec<Sign> = [sign.clone()].into_iter().chain(all).collect();
        (all.len() > 1).then_some(all)
    }

    // -- What others say ---------------------------------------------------------------

    pub fn around(&self) -> Around {
        let has_others = self.has_others();
        let desktops = || self.screens.iter().filter(|s| !s.is_phone());
        let main = desktops().find(|s| s.is_main).or(desktops().next());
        let (width, height) = self.screen;
        let place = Place::new(0.0, 0.0, width, height);
        Around {
            layout: self.layout(),
            has_globe: self.choices.len() > 1,
            is_secret: self.field().is_some_and(Field::is_secret),
            screen: main.map_or(place, |s| s.place),
            is_one_of_many: has_others,
        }
    }

    /// Someone wants the panel, or not any more. It is a setting, so that it is there again the next time.
    fn show_desk(&mut self, is_open: bool) {
        let value = is_open.to_string();
        self.set("panel", &value);
        let props = [val("value", value)];
        self.out.batch(|em| em.message("set", "set-panel", &props));
    }

    /// What happens to the panel. Returns whether it was handled, and whether it goes on with that pointer. `None` if it is
    /// about something else.
    fn desk_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<(bool, bool)> {
        let around = self.around();
        // Its keys are for whoever presses them, also if nothing takes text.
        let seat = get(props, "seat").filter(|_| kind == "pointerdown" && id.starts_with("desk-"));
        if let Some(seat) = seat.filter(|s| *s != self.seat) {
            self.seat = seat.to_owned();
            let props = [val("seat", seat)];
            self.out.batch(|em| em.patch("keyboard", KEYS, &props));
        }
        let done = self
            .desk
            .event(kind, id, props, &around, &self.out, self.now)?;
        if done.goes_on {
            self.choose((self.choice + 1) % self.choices.len().max(1));
        }
        if let Some(width) = done.width {
            let props = [val("value", width.to_string())];
            self.out
                .batch(|em| em.message("set", "set-panel-width", &props));
        }
        if done.is_closed {
            self.show_desk(false);
        }
        Some((done.handled, done.captures))
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let finger = || get(props, "pointer-id").unwrap_or("1").to_owned();
        let place = || {
            let side = |name| number(props, name).unwrap_or(0.0);
            (side("x"), side("y"))
        };
        match (id, kind) {
            (IME, "focus") => self.focus(props),
            (IME, "blur") => self.blur(props),
            (IME, "keydown" | "keyup") => {
                // Only for as long as it takes to show it
                let is_down = kind == "keydown";
                let is_secret = self.field().is_some_and(Field::is_secret);
                if let Some(code) = desk::real_key(props, KEYS).filter(|_| !is_secret) {
                    self.desk.hear(&code, is_down);
                }
                if is_down {
                    self.key(props);
                }
            }
            (TRAY, "activate") => self.show_desk(!self.desk.is_open),
            (IME, _) => {}
            ("screen", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
                self.drop_fingers();
            }
            ("pad", "pointerdown") => {
                if get(props, "button").is_none_or(|b| b == "0") {
                    self.touch(finger(), place());
                }
                return true;
            }
            ("pad", "pointermove") => self.slide(&finger(), place()),
            ("pad", "pointerup") => {
                // It can have gone on since the last movement.
                self.slide(&finger(), place());
                self.lift(&finger());
            }
            ("pad", "pointercancel" | "lostpointercapture") => self.cancel(&finger()),
            ("board", _) => {}
            ("characters", "open") => {
                let text = get(props, "text").filter(|t| !t.is_empty());
                if let (Some(text), Some(field)) = (text, self.field()) {
                    let with = [val("text", text), val("seat", &*field.seat)];
                    self.out
                        .batch(|em| em.message("text", &field.target, &with));
                    self.return_focus();
                    self.typed(text);
                }
            }
            (_, "change") => {
                if let Some(key) = id.strip_prefix("set-") {
                    self.set(key, get(props, "value").unwrap_or_default());
                }
            }
            _ => return false,
        }
        id != IME
    }

    fn object(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        match kind {
            "appearance" => {
                let old = self.is_main_phone.then(|| "phone".to_owned());
                let new = merge(old, props, "device", is_new);
                self.is_main_phone = new.as_deref().is_some_and(device::is_small);
            }
            "key-bindings" if is_new || get(props, "style").is_some() => {
                self.desk.is_mac = KeyStyle::from_props(props) == KeyStyle::Mac;
            }
            // A window with the focus can have been handed over, and is there after a moment.
            "window-info" if has(props, "screen") && self.has_others() => {
                let has_field = !self.fields.is_empty();
                self.measures_at = has_field.then(|| self.now + HANDED_OVER);
            }
            "system-language" => {
                let old = Some(std::mem::take(&mut self.language));
                self.language = merge(old, props, "language", is_new).unwrap_or_default();
                self.update_choices();
            }
            // Others could make these as well.
            "input-methods" if id.starts_with("input:") => {
                let old = Some(self.sources.join("\n"));
                let chosen = merge(old, props, "chosen", is_new).unwrap_or_default();
                self.sources = chosen.lines().map(str::to_owned).collect();
                self.update_choices();
            }
            "input-source" if id.starts_with("input:") => {
                let is_theirs = get(props, "seat").is_none_or(|s| {
                    let seat = self.field_seat();
                    seat.is_empty() || seat == s
                });
                if let Some(source) = get(props, "source").filter(|_| is_theirs) {
                    self.hear_source(source);
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, commands: Vec<Command>, now: Instant) {
        self.now = now;
        for command in commands {
            if self.screens.apply(&command) {
                self.changed_screens();
                self.update_board();
                continue;
            }
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    let id = local(&id).to_owned();
                    let (is_handled, captures) = match self.desk_event(kind, &id, &props) {
                        Some(done) => done,
                        None => (
                            self.event(kind, &id, &props),
                            (&*id, kind) == ("pad", "pointerdown"),
                        ),
                    };
                    let mut answer = vec![val("handled", is_handled.to_string())];
                    // It goes on being about these keys, wherever the finger slides.
                    flag_if(&mut answer, "capture", captures);
                    self.out.batch(|em| em.ack(kind, seq, &answer));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "text-context" => self.answer(seq, &props),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "measure" => self.hear_place(seq, &props),
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                Command::Upsert { kind, id, props } => self.object(&kind, &id, &props, true),
                Command::Patch { kind, id, props } => self.object(&kind, &id, &props, false),
                Command::Destroy { kind, id } => match &*kind {
                    "input-methods" if id.starts_with("input:") => {
                        self.sources.clear();
                        self.update_choices();
                    }
                    "appearance" => self.is_main_phone = false,
                    _ => {}
                },
                _ => {}
            }
            self.update_board();
        }
        self.update_shown();
    }

    // -- Time --------------------------------------------------------------------------

    /// When there is something to do again
    pub fn next(&self) -> Option<Instant> {
        let of_finger = |f: &Finger| match &f.doing {
            Doing::Pressing {
                key: Some(_),
                held_at,
            } => *held_at,
            Doing::Repeating { next, .. } => Some(*next),
            _ => None,
        };
        let fingers = self.fingers.iter().filter_map(of_finger);
        let others = [
            self.hides_at,
            self.asks_at,
            self.measures_at,
            self.desk.next(),
        ]
        .into_iter()
        .flatten();
        let lingering = self.lingering.iter().map(|(.., until)| *until);
        fingers.chain(others).chain(lingering).min()
    }

    pub fn wait(&mut self, now: Instant) {
        self.now = now;
        self.desk.wait(&self.out, now);
        self.lingering.retain(|(.., until)| *until > now);
        for index in 0..self.fingers.len() {
            match self.fingers[index].doing.clone() {
                Doing::Pressing {
                    key,
                    held_at: Some(at),
                } if at <= now => {
                    // That is only once, if it means nothing for this key.
                    self.fingers[index].doing = Doing::Pressing { key, held_at: None };
                    self.hold(index);
                }
                Doing::Repeating { next, count } if next <= now => {
                    self.backspace(true);
                    let (slow, fast) = REPEATS;
                    let wait = slow.saturating_sub(u64::from(count) * 6).max(fast);
                    self.fingers[index].doing = Doing::Repeating {
                        next: now + Duration::from_millis(wait),
                        count: count + 1,
                    };
                }
                _ => {}
            }
        }
        if self.measures_at.is_some_and(|at| at <= now) {
            self.measure();
        }
        if self.asks_at.is_some_and(|at| at <= now) {
            self.ask();
        }
        self.update_board();
        self.update_shown();
    }

    // -- Showing it --------------------------------------------------------------------

    fn look(&self) -> Look<'_> {
        let field = self.field();
        let is_secret = field.is_some_and(Field::is_secret);
        let pressed = self.fingers.iter().filter_map(|f| match &f.doing {
            Doing::Pressing { key: Some(key), .. } => {
                // Others could read from the keys what it is.
                let is_known = !(is_secret && matches!(key.act, Act::Type(_)));
                is_known.then_some(key.id.as_str())
            }
            Doing::Choosing { key, .. } => Some(key.id.as_str()),
            Doing::Repeating { .. } => Some("backspace"),
            _ => None,
        });
        let layout = self.layout();
        Look {
            pressed: pressed.collect(),
            shift: match self.shift {
                Shift::Off => ShiftLook::Off,
                Shift::Auto | Shift::Once => ShiftLook::On,
                Shift::Locked => ShiftLook::Locked,
            },
            enter: field.map(Field::enter).unwrap_or_default(),
            language: if self.choices.len() > 1 {
                layout.name
            } else {
                ""
            },
            category: self.category,
            is_moving: self
                .fingers
                .iter()
                .any(|f| matches!(f.doing, Doing::Moving { .. })),
        }
    }

    /// What is above fingers
    fn above(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        let mut add = |key: &Key, label: &str| {
            let id = format!("over-{}", key.id);
            parts.push(draw::preview(&id, key, label, &self.board, self.screen));
        };
        let mut shown: Vec<&str> = Vec::new();
        for finger in &self.fingers {
            if let Doing::Pressing { key: Some(key), .. } = &finger.doing
                && let Some(label) = self.preview_of(key)
                && !shown.contains(&key.id.as_str())
            {
                shown.push(&key.id);
                add(key, &label);
            }
        }
        for (key, label, _) in &self.lingering {
            if !shown.contains(&key.id.as_str()) {
                shown.push(&key.id);
                add(key, label);
            }
        }
        for finger in &self.fingers {
            if let Doing::Choosing { popup, .. } = &finger.doing {
                parts.push(popup.part("popup"));
            }
        }
        parts
    }

    fn reserve(&mut self) {
        let new = self.is_shown.then(|| {
            // Windows keep their size, and have that much less of it that isn't covered.
            let mut props = vec![
                val("bottom", format!("{:.0}", self.board.height)),
                flag("keyboard"),
            ];
            if self.board.has_candidates {
                props.push(val("candidates", format!("{CANDIDATES:.0}")));
            }
            props.extend(self.on.as_deref().map(|id| val("screen", id)));
            props
        });
        if new == self.reserved {
            return;
        }
        self.out.batch(|em| match &new {
            Some(props) => em.upsert("reserve", SPACE, props),
            None => em.destroy("reserve", SPACE),
        });
        self.reserved = new;
    }

    /// The item in the menu bar, which people can have there in the settings of that
    fn draw_tray(&mut self) {
        let new = self.has_desk().then(|| desk::tray(self.desk.is_open));
        if new == self.tray {
            return;
        }
        let icon = val("icon", "sf:keyboard fd:input-keyboard");
        self.out.batch(|em| match &new {
            Some(props) => {
                let props: Vec<Prop> = props.iter().cloned().chain([icon]).collect();
                em.upsert("tray-item", TRAY, &props)
            }
            None => em.destroy("tray-item", TRAY),
        });
        self.tray = new;
    }

    pub fn draw(&mut self) {
        // Nobody knows before that what it is on.
        if self.has_frame && self.screen.0 <= 0.0 {
            return;
        }
        self.draw_tray();
        if !self.has_frame {
            return;
        }
        if self.desk.is_open && self.has_desk() {
            let around = self.around();
            self.desk.draw(&around, &self.out);
        } else {
            self.desk.close(&self.out);
        }
        self.reserve();
        let mut page = Out::new(());
        if self.on != self.placed_on {
            let screen = match &self.on {
                Some(id) => val("screen", &**id),
                None => Prop::remove("screen"),
            };
            for id in ["screen", "all"] {
                page.patch("view", id, std::slice::from_ref(&screen));
            }
            self.placed_on = self.on.clone();
            self.has_jumped = true;
        }
        if !self.has_pad {
            self.has_pad = true;
            // Below the screen, so it can come from there. It has no keys before someone needs them.
            let start = draw::place(&self.board, false, false);
            let padded = draw::pad(&self.board);
            page.patch_with("view", "all", |page| {
                page.put_with("view", "board", &start, |page| {
                    page.put("view", "pad", &padded);
                });
                let class = "absolute inset-0 pointer-events-none";
                page.view("above", class, |_| ());
            });
            page.send(&self.out);
            page = Out::new(());
            (self.placed, self.padded) = (start, padded.into());
        }
        // One that isn't needed on another screen doesn't leave there either, it never was there.
        self.has_jumped &= !self.is_shown;
        let place = draw::place(&self.board, self.is_shown, !self.has_jumped);
        if place != self.placed {
            page.patch("view", "board", &place);
            self.placed = place;
        }
        // While it leaves, it looks as before.
        if self.is_shown {
            let padded = draw::pad(&self.board);
            if self.padded != padded {
                page.patch("view", "pad", &padded);
                self.padded = padded.into();
            }
            let keys = draw::keys(&self.board, &self.look());
            self.keys.update("pad", keys, &mut page);
            let grid = draw::emoji(&self.board, self.category);
            self.grid
                .update("board", grid.into_iter().collect(), &mut page);
        }
        let above = match self.is_shown {
            true => self.above(),
            false => Vec::new(),
        };
        self.above.update("above", above, &mut page);
        page.send(&self.out);
    }
}

#[cfg(test)]
impl Service {
    fn key_with(&self, name: &str) -> Option<&Key> {
        let mut keys = self.board.keys.iter();
        keys.find(|k| match &k.act {
            Act::Type(sign) => sign.label == name,
            Act::Category(i) => crate::board::CATEGORIES[*i].1 == name,
            _ => k.id == name,
        })
    }

    pub fn has_key(&self, name: &str) -> bool {
        self.key_with(name).is_some()
    }

    /// The middle of a key, by its label or name
    pub fn place_of(&self, name: &str) -> (f64, f64) {
        let key = self.key_with(name);
        let key = key.unwrap_or_else(|| panic!("there is no {name}"));
        (key.at.x + key.at.w / 2.0, key.at.y + key.at.h / 2.0)
    }
}
