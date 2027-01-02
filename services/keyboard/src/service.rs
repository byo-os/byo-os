//! What fingers do on the keys, and when the keyboard is there.
//!
//! Its keys work like those of any other: they go through the input methods, to whatever has the focus. Pressing them
//! doesn't change that.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo::screens::{Place, Screen, Screens};
use byo_kit::device;
use byo_kit::keys::KeyStyle;
use byo_kit::motion::Point;
use byo_kit::objects;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page as Out, Part, Parts, flag_if};
use byo_kit::props::{get, has, number};

use crate::board::{Above, Act, Board, CANDIDATES, Key, Page, Purpose, Sign, Spot, Wants};
use crate::desk::{self, Around, Desk};
use crate::draw::{self, Look, Popup, ShiftLook};
use crate::field::{Capitals, Field};
use crate::full;
use crate::layouts::{self, Layout};
use crate::mods::{Held, Mod, Mods};
use crate::pads::{self, Pad};
use crate::settings::{self, Modifiers, Options, SETTINGS, Show};
use crate::stickers;
use crate::track::Track;
use crate::words::{self, Library};

mod fitting;
mod helping;
mod steering;
mod touching;
mod typing;
mod writing;

use fitting::Fitting;
use helping::Change;
use steering::Steer;
use touching::{Choices, Selecting};
use writing::{Nine, Offer, Word};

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
/// How often to ask again if the text seems to be from before the last keys
const BEHIND: u32 = 5;

/// How long the same key goes on to its next letter
const TURNS: Duration = Duration::from_millis(900);

/// How long a window takes to get to another screen
const HANDED_OVER: Duration = Duration::from_millis(600);

/// How far a finger moves for the caret to get to the next character or line
const STEP: (f64, f64) = (9.0, 22.0);

/// The keyboard as others see it, the input method that learns what has the focus, and the space that all takes
pub const KEYS: &str = "screen-keys";
const IME: &str = "screen-ime";
const SPACE: &str = "space";
/// What it takes of the screen if it is always there
const INSET: &str = "inset";
const TRAY: &str = "tray";
const STICKER: &str = "sticker";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shift {
    Off,
    /// For the start of a sentence, which nobody has pressed
    Auto,
    Once,
    Locked,
}

#[derive(Debug, Clone, PartialEq)]
enum Doing {
    /// It is on a key, which counts once it is released. If it is held until then, that means something else.
    Pressing {
        key: Option<Key>,
        held_at: Option<Instant>,
    },
    /// A key that counts at once, and again while it is held
    Repeating {
        name: &'static str,
        next: Instant,
        count: u32,
    },
    /// It draws a word.
    Drawing { path: Vec<(f64, f64)> },
    /// Shift is held. Whether something was typed since
    Shifting { is_used: bool },
    /// It has pressed the key for other keys, and can go on to one of them. Those before it are back then.
    Paging,
    /// The caret follows it.
    Moving { last: (f64, f64) },
    /// It selects, while another one moves the caret.
    Selecting,
    /// All of it follows it.
    Carrying {
        /// On the screen
        from: (f64, f64),
        start: (f64, f64),
    },
    /// It chooses one of what is above it.
    Choosing {
        popup: Popup,
        choices: Choices,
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

/// A key that goes through its letters
#[derive(Debug, Clone)]
struct Turn {
    all: String,
    index: usize,
    is_large: bool,
    until: Instant,
}

/// What an app offers for one of its fields, and what the text there is an answer to
#[derive(Debug, Clone, Default)]
struct Hints {
    words: Vec<String>,
    phrases: Vec<String>,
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
    options: Options,
    layouts: Option<Vec<&'static Layout>>,
    /// Words that someone doesn't want to see again, one per line
    never: String,
    /// How far someone has pulled it down
    pull: Option<f64>,
    /// Who makes a sound or has the phone vibrate
    feedback: Option<String>,
    // What someone does
    /// What has the focus, the last one on top
    fields: Vec<Field>,
    /// The last field was touched, not clicked.
    was_touched: bool,
    /// Someone has a real keyboard, and uses that.
    has_keys: bool,
    /// Someone goes through the keys with a controller.
    steer: Option<Steer>,
    /// Others know that.
    is_known_steered: bool,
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
    /// Ctrl and so on
    mods: Mods,
    /// One that waits for its letter
    accent: Option<char>,
    selecting: Selecting,
    /// Where someone is moving it to
    carried: Option<(f64, f64)>,
    track: Track,
    // Words
    library: Library,
    word: Word,
    nine: Nine,
    offers: Vec<Offer>,
    fitting: Fitting,
    /// The letters that can come after the word before them
    likely: Option<(String, HashMap<char, f64>)>,
    /// By the field that they are for, and which object it was
    hints: HashMap<String, Hints>,
    hints_of: HashMap<String, String>,
    emoji: String,
    turning: Option<Turn>,
    /// The last one that was typed with a few keys
    kana: Option<char>,
    /// Others can write what someone says, or change the text.
    can_dictate: bool,
    is_dictating: bool,
    has_tools: bool,
    /// A text that someone has chosen to have changed
    change: Option<Change>,
    /// Paths of images, and the one that was used last
    stickers: Vec<String>,
    stuck: Option<String>,
    /// A list that stays until something in it is chosen
    opened: Option<(Popup, Choices)>,
    /// The last key was a space, at that time.
    spaced_at: Option<Instant>,
    /// Letters above keys that aren't pressed any more
    lingering: Vec<(Key, String, Instant)>,
    asks_at: Option<Instant>,
    /// The last question about the text, and whether something was typed since
    asked: Option<u64>,
    /// How often the text was behind what was typed, one answer after the other
    behind: u32,
    /// The caret should be in sight once we know where it is.
    reveals: bool,
    seq: u64,
    now: Instant,
    // What others know
    has_frame: bool,
    has_board: bool,
    seat: String,
    /// It has come to another screen since it was last seen.
    has_jumped: bool,
    /// The screen that it is on, unless that is the main one
    placed_on: Option<String>,
    placed: Vec<Prop>,
    panes: Parts,
    reserved: Option<Vec<Prop>>,
    inset: Option<Vec<Prop>>,
    /// For each of the parts that it can have
    keys: [Parts; 2],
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
    pub fn new(out: SharedOut, xkb: String, language: String, library: Library) -> Self {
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
            options: Options::default(),
            layouts: None,
            never: String::new(),
            pull: None,
            feedback: None,
            fields: Vec::new(),
            was_touched: false,
            has_keys: false,
            steer: None,
            is_known_steered: false,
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
            mods: Mods::default(),
            accent: None,
            selecting: Selecting::default(),
            carried: None,
            track: Track::default(),
            library,
            word: Word::default(),
            nine: Nine::default(),
            offers: Vec::new(),
            fitting: Fitting::default(),
            likely: None,
            hints: HashMap::new(),
            hints_of: HashMap::new(),
            emoji: String::new(),
            turning: None,
            kana: None,
            can_dictate: false,
            is_dictating: false,
            has_tools: false,
            change: None,
            stickers: Vec::new(),
            stuck: None,
            opened: None,
            spaced_at: None,
            lingering: Vec::new(),
            asks_at: None,
            asked: None,
            behind: 0,
            reveals: false,
            seq: 0,
            now: Instant::now(),
            has_frame: false,
            has_board: false,
            seat: String::new(),
            placed_on: None,
            has_jumped: false,
            placed: Vec::new(),
            panes: Parts::default(),
            reserved: None,
            inset: None,
            keys: Default::default(),
            grid: Parts::default(),
            above: Parts::default(),
            desk: Desk::default(),
            tray: None,
        }
    }

    /// Dictionaries or lists of words have come or gone.
    pub fn reload(&mut self) {
        self.library.reload();
    }

    pub fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&[
                "appearance",
                "input-methods",
                "input-source",
                "system-language",
                "screen",
                "window-info",
                "key-bindings",
                "typing-hints",
                "key-feedback",
                "dictation",
                "writing-tools",
                "language-model",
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
        let is_wanted = self.options.show != Show::Never || self.desk.is_open;
        if is_wanted == self.has_frame {
            return;
        }
        self.has_frame = is_wanted;
        if is_wanted {
            let mut page = Out::new(());
            page.put(
                "keyboard",
                KEYS,
                &[val("name", byo_kit::tr!("On-Screen Keyboard"))],
            );
            page.put("ime", IME, &[flag("on-screen")]);
            draw::frame(&mut page);
            page.send(&self.out);
            return;
        }
        self.desk.close(&self.out);
        (self.steer, self.is_known_steered) = (None, false);
        self.fields.clear();
        self.fingers.clear();
        self.track.show(None, None, &self.out);
        self.is_shown = false;
        self.has_board = false;
        self.keys.iter_mut().for_each(Parts::clear);
        self.panes.clear();
        self.grid.clear();
        self.above.clear();
        self.placed = Vec::new();
        self.seat.clear();
        self.placed_on = None;
        self.out.batch(|em| {
            if self.reserved.take().is_some() {
                em.destroy("reserve", SPACE)?;
            }
            if self.inset.take().is_some() {
                em.destroy("screen-inset", INSET)?;
            }
            em.destroy("view", "all")?;
            em.destroy("view", "screen")?;
            em.destroy("ime", IME)?;
            em.destroy("keyboard", KEYS)
        });
    }

    fn set(&mut self, key: &str, value: &str) {
        if self.options.set(key, value) {
            match key {
                "show" => {
                    // Who changes that wants to see it.
                    self.is_dismissed = false;
                    self.update_frame();
                }
                "capitals" => self.update_shift(),
                "function-keys" => self.desk.has_functions = value == "true",
                _ => {}
            }
            self.update_words();
        }
        match key {
            "layouts" => {
                self.layouts = layouts::parse(value);
                self.update_choices();
            }
            "never" => {
                self.never = value.to_owned();
                self.library.learned.set_never(value);
            }
            "panel" => {
                self.desk.is_open = value == "true";
                if !self.desk.is_open {
                    self.desk.close(&self.out);
                }
                self.update_frame();
            }
            "panel-width" => self.desk.width = value.parse().ok().filter(|w: &f64| w.is_finite()),
            "panel-place" => self.desk.spot = desk::Spot::parse(value),
            "panel-trackpad" => self.desk.has_track = value == "true",
            "panel-keys" => self.desk.extra = settings::extra(value),
            _ => {}
        }
        self.update_languages();
    }

    /// Something was chosen here, not in the settings.
    fn choose_setting(&self, key: &str, value: &str) {
        let props = [val("value", value)];
        let id = format!("set-{key}");
        self.out.batch(|em| em.message("set", &id, &props));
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
        all.find(|l| l.has_latin())
            .unwrap_or(&layouts::languages()[0])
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
            let whole = screen.whole();
            self.screen = (whole.width, whole.height);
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
        // It is there for its trackpad and its shortcuts, too.
        if self.options.show == Show::Pinned && self.screen.0 > 0.0 {
            return !self.is_dismissed;
        }
        let may = match self.options.show {
            Show::Never | Show::Pinned => false,
            Show::Always => true,
            Show::Auto => {
                self.steer.is_some() || self.was_touched || (self.is_phone() && !self.has_keys)
            }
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
                _ if !self.fields.is_empty() || self.inset.is_some() => self.hide(),
                None => self.hides_at = Some(self.now + HIDES_AFTER),
                Some(at) if at <= self.now => self.hide(),
                Some(_) => {}
            }
        }
    }

    /// A finger that scrolls what is above takes the keyboard along. If it goes on downwards, that closes it.
    fn pull(&mut self, props: &[Prop]) {
        /// As fast as this, in pixels per second, it doesn't matter how far it was pulled.
        const FAST: f64 = 300.0;
        let y = number(props, "client-y").unwrap_or(0.0) - self.board.y;
        let is_floating = self.board.y + self.board.height < self.screen.1 - 1.0;
        // One that is always there stays, as the screen ends above it.
        if !self.is_shown || is_floating || self.options.show == Show::Pinned {
            self.pull = None;
            return;
        }
        if get(props, "type") != Some("end") {
            self.pull = Some(y.clamp(0.0, self.board.height));
            return;
        }
        let speed = number(props, "speed").unwrap_or(0.0);
        let is_far = y > self.board.height / 2.0;
        if self.pull.take().is_some() && (speed > FAST || is_far && speed > -FAST) {
            self.act_hide();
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
        self.mods.release_all(&self.out);
        self.accent = None;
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
        self.hear_entered(props);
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
            self.steer = None;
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
        self.update_languages();
        self.mods.release_all(&self.out);
        // The compositor has made text of what wasn't finished.
        (self.nine, self.turning, self.accent) = (Nine::default(), None, None);
        self.word.clear();
        self.offers.clear();
        self.fitting.clear();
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
        // A busy computer needs a while for keys, and what was typed would be corrected as if they weren't there. If it stays like
        // that, someone else has deleted something.
        let text = get(props, "before").filter(|_| !self.reveals);
        let is_behind = text.is_some_and(|text| self.field().is_some_and(|f| f.is_behind(text)));
        if is_behind && self.behind < BEHIND {
            self.behind += 1;
            return self.look_later();
        }
        self.behind = 0;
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
        field.made_as = get(props, "for").map(str::to_owned);
        field.has_lines = has(props, "multiline");
        field.enter = get(props, "enter").and_then(crate::board::Enter::parse);
        field.capitals = Capitals::parse(get(props, "capitals").unwrap_or_default());
        field.spells = get(props, "spelling") != Some("off");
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
        self.update_words();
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
            screen: main.map_or(place, |s| s.whole()),
            screen_id: main.filter(|s| !s.is_main).map(|s| s.id.clone()),
            is_one_of_many: has_others,
        }
    }

    /// Someone wants the panel, or not any more. It is a setting, so that it is there again the next time.
    fn show_desk(&mut self, is_open: bool) {
        let value = is_open.to_string();
        self.set("panel", &value);
        self.choose_setting("panel", &value);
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
            self.choose_setting("panel-width", &width.to_string());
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
        let on_screen = || {
            let side = |name| number(props, name).unwrap_or(0.0);
            (side("client-x"), side("client-y"))
        };
        // Each part has the keys that are in it.
        if let Some(index) = (0..2).find(|i| draw::pane_id(*i) == id) {
            let pane = self
                .board
                .panes
                .get(index)
                .map_or((0.0, 0.0), |p| (p.at.x, p.at.y));
            let (x, y) = place();
            let at = (x + pane.0, y + pane.1);
            match kind {
                "pointerdown" => {
                    if get(props, "button").is_none_or(|b| b == "0") {
                        self.touch(finger(), at, on_screen());
                    }
                }
                "pointermove" => self.slide(&finger(), at, on_screen()),
                "pointerup" => {
                    // It can have gone on since the last movement.
                    self.slide(&finger(), at, on_screen());
                    self.lift(&finger());
                }
                "pointercancel" | "lostpointercapture" => self.cancel(&finger()),
                _ => {}
            }
            return true;
        }
        match (id, kind) {
            (IME, "focus") => self.focus(props),
            (IME, "blur") => self.blur(props),
            (IME, "keydown" | "keyup") if has(props, "directional") => {
                return self.steer(kind == "keydown", props);
            }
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
            (IME, "pull") => self.pull(props),
            (IME, _) => {}
            ("screen", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
                self.drop_fingers();
            }
            ("track", _) => {
                self.track.event(kind, props, &self.out, self.now);
            }
            (_, "click" | "pointerdown") if id.starts_with("sticker-") => {
                if kind == "click" {
                    self.stick(id);
                }
            }
            // Someone has scrolled to other emoji.
            ("characters", "navigate") if self.page == Page::Emoji => {
                let now = get(props, "category").unwrap_or_default();
                let all = self.page.categories();
                if let Some(index) = all.iter().position(|(name, _)| *name == now) {
                    self.category = index;
                }
            }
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
            (_, "click") if id.starts_with("popup-") => self.choose_opened(id),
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
            "key-feedback" => self.feedback = Some(id.to_owned()),
            "typing-hints" => {
                let of =
                    |name| get(props, name).map(|all| all.lines().map(str::to_owned).collect());
                if let Some(target) = get(props, "for") {
                    // Only for one's own fields
                    let client = objects::owner(id);
                    let target = format!("{client}:{}", objects::local(target));
                    self.hints_of.insert(id.to_owned(), target);
                }
                let Some(target) = self.hints_of.get(id).cloned() else {
                    return;
                };
                let hints = self.hints.entry(target).or_default();
                if is_new {
                    *hints = Hints::default();
                }
                hints.words = of("words").unwrap_or(std::mem::take(&mut hints.words));
                hints.phrases = of("phrases").unwrap_or(std::mem::take(&mut hints.phrases));
                self.update_words();
            }
            "dictation" => {
                self.can_dictate = true;
                let old = self.is_dictating.then(String::new);
                self.is_dictating = has(props, "listening") || !is_new && old.is_some();
            }
            "writing-tools" => {
                let old = self.has_tools.then(String::new);
                self.has_tools = has(props, "available") || !is_new && old.is_some();
            }
            "language-model" if is_new => self.hear_model(id, Some(props)),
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
                            kind == "pointerdown" && matches!(&*id, "pad" | "pad-2" | "track"),
                        ),
                    };
                    let mut answer = vec![val("handled", is_handled.to_string())];
                    // It goes on being about these keys, wherever the finger slides.
                    flag_if(&mut answer, "capture", captures);
                    self.out.batch(|em| em.ack(kind, seq, &answer));
                }
                Command::Response {
                    kind, seq, props, ..
                } if self.hear_change(kind.as_str(), seq, &props) => {}
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "text-context" => self.answer(seq, &props),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "predict" => self.hear_fitting(seq, &props),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "measure" => self.hear_place(seq, &props),
                Command::Request { kind, seq, .. } if kind.as_str() == "paste" => {
                    let answer = match &self.stuck {
                        Some(path) => {
                            vec![val("type", stickers::type_of(path)), val("path", &**path)]
                        }
                        None => vec![val("error", "gone")],
                    };
                    self.out.batch(|em| em.response("paste", seq, &answer));
                }
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                // Of our `keyboard`: the settings have it forget what it has learned.
                Command::Message { kind, .. } if kind.as_str() == "forget" => {
                    self.library.forget_all();
                    self.update_words();
                }
                Command::Upsert { kind, id, props } => self.object(&kind, &id, &props, true),
                Command::Patch { kind, id, props } => self.object(&kind, &id, &props, false),
                Command::Destroy { kind, id } => match &*kind {
                    "input-methods" if id.starts_with("input:") => {
                        self.sources.clear();
                        self.update_choices();
                    }
                    "appearance" => self.is_main_phone = false,
                    "typing-hints" => {
                        if let Some(target) = self.hints_of.remove(&*id) {
                            self.hints.remove(&target);
                            self.update_words();
                        }
                    }
                    "key-feedback" => self.feedback = None,
                    "dictation" => self.can_dictate = false,
                    "writing-tools" => self.has_tools = false,
                    "language-model" => self.hear_model(&id, None),
                    _ => {}
                },
                _ => {}
            }
            self.update_board();
        }
        self.update_likely();
        self.update_shown();
    }

    /// The words of a language were read.
    pub fn loaded(&mut self, language: &str, words: Option<byo_words::Words>) {
        self.library.loaded(language, words);
        self.update_words();
        self.update_likely();
        self.update_board();
    }

    pub fn set_emoji(&mut self, emoji: String) {
        self.emoji = emoji;
    }

    pub fn set_stickers(&mut self, stickers: Vec<String>) {
        self.stickers = stickers;
    }

    /// What should be kept, before it ends
    pub fn end(&mut self) {
        self.library.save();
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
            self.track.next(),
            self.library.next(),
            self.fitting.held_until(),
        ]
        .into_iter()
        .flatten();
        let lingering = self.lingering.iter().map(|(.., until)| *until);
        fingers.chain(others).chain(lingering).min()
    }

    pub fn wait(&mut self, now: Instant) {
        self.now = now;
        self.desk.wait(&self.out, now);
        self.track.wait(&self.out, now);
        if self.library.next().is_some_and(|at| at <= now) {
            self.library.save();
        }
        self.fitting.wait(now);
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
                Doing::Repeating { name, next, count } if next <= now => {
                    let name = match name {
                        "Backspace" => self.backspace(true),
                        "Delete" if !self.board.is_large => self.backspace(true),
                        name => {
                            self.press_other(name, true);
                            name
                        }
                    };
                    let (slow, fast) = REPEATS;
                    let wait = slow.saturating_sub(u64::from(count) * 6).max(fast);
                    self.fingers[index].doing = Doing::Repeating {
                        name,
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

    fn look<'a>(&'a self, words: &'a [(String, bool)]) -> Look<'a> {
        let field = self.field();
        let is_secret = field.is_some_and(Field::is_secret);
        let pressed = self.fingers.iter().filter_map(|f| match &f.doing {
            Doing::Pressing { key: Some(key), .. } => {
                // Others could read from the keys what it is.
                let is_known = !(is_secret && matches!(key.act, Act::Type(_)));
                is_known.then_some(key.id.as_str())
            }
            Doing::Choosing { key, .. } => Some(key.id.as_str()),
            Doing::Repeating { name, .. } => {
                let is_it = |k: &&Key| match k.act {
                    Act::Named(other) => other == *name,
                    Act::Backspace => matches!(*name, "Backspace" | "Delete"),
                    _ => false,
                };
                self.board.keys.iter().find(is_it).map(|k| k.id.as_str())
            }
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
            page: self.page,
            category: self.category,
            mods: self.mods,
            is_mac: self.desk.is_mac,
            is_forward: self.is_forward(),
            words,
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
                && let Some(label) = self.preview_of(key, finger.at, finger.from)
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
        parts.extend(self.steered_ring());
        if let Some((popup, _)) = &self.opened {
            parts.push(popup.part("popup", true));
        }
        for finger in &self.fingers {
            match &finger.doing {
                Doing::Choosing { popup, .. } => parts.push(popup.part("popup", false)),
                Doing::Drawing { path } => parts.push(draw::trail(path, &self.board)),
                _ => {}
            }
        }
        parts
    }

    /// If it is always there, the screen ends above it for all others, such as the home screen, panels and the dock.
    fn take_inset(&mut self) {
        let is_pinned = self.is_shown && self.options.show == Show::Pinned;
        let bottom = self.board.takes.bottom;
        let new = (is_pinned && bottom > 0.0).then(|| {
            let mut props = vec![val("bottom", format!("{bottom:.0}"))];
            props.extend(self.on.as_deref().map(|id| val("screen", id)));
            props
        });
        if new == self.inset {
            return;
        }
        self.out.batch(|em| match &new {
            Some(props) => em.upsert("screen-inset", INSET, props),
            None => em.destroy("screen-inset", INSET),
        });
        self.inset = new;
    }

    /// How much the screen that it is on is lower than it could be
    fn inset_now(&self) -> f64 {
        let screen = match &self.on {
            Some(id) => self.screens.get(id),
            None => self.screens.main(),
        };
        screen.map_or(0.0, |s| s.inset)
    }

    fn reserve(&mut self) {
        self.take_inset();
        let new = self.is_shown.then(|| {
            // Windows keep their size, and have that much less of it that isn't covered.
            let mut takes = self.board.takes;
            if self.options.show == Show::Pinned {
                // Then all that there is ends above it.
                takes.bottom = 0.0;
            } else {
                // If it was there always until now, the screen is only whole again in a moment.
                takes.bottom = (takes.bottom - self.inset_now()).max(0.0);
            }
            // What is above it goes down with it.
            let pulled = self.pull.unwrap_or(0.0);
            let mut props = vec![
                val("bottom", format!("{:.0}", (takes.bottom - pulled).max(0.0))),
                flag("keyboard"),
            ];
            flag_if(&mut props, "pulled", self.pull.is_some());
            for (name, size) in [("left", takes.left), ("right", takes.right)] {
                if size > 0.0 {
                    props.push(val(name, format!("{size:.0}")));
                }
            }
            // Windows on a phone have that much space at their sides, as next to a camera.
            flag_if(&mut props, "safe", takes.left + takes.right > 0.0);
            if self.board.has_candidates {
                props.push(val("candidates", format!("{CANDIDATES:.0}")));
                // It isn't always as wide as the screen.
                let width = self
                    .board
                    .panes
                    .first()
                    .map_or(self.board.width, |p| p.at.w);
                let (x, y) = (self.board.x, self.board.y + pulled);
                let at = format!("{x:.0} {y:.0} {width:.0}");
                props.push(val("candidates-at", at));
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
        let offers = self.shown_offers();
        let is_wide = offers.last().is_some_and(|o| o.kind == writing::Kind::Next);
        let wide = is_wide.then_some(offers.len());
        if self.fitting.wide != wide {
            self.fitting.wide = wide;
            self.update_board();
        }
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
        let is_steered = self.is_shown && self.is_steered();
        if is_steered != self.is_known_steered {
            self.is_known_steered = is_steered;
            let steered = match is_steered {
                true => flag("steered"),
                false => Prop::remove("steered"),
            };
            self.out.batch(|em| em.patch("keyboard", KEYS, &[steered]));
        }
        self.reserve();
        // One sees at once where it is: in the middle of what isn't covered.
        let is_track = self.is_shown && self.page == Page::Track;
        let middle = is_track.then_some(Point {
            x: self.screen.0 / 2.0,
            y: self.board.y / 2.0,
        });
        self.track.show(middle, self.on.as_deref(), &self.out);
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
        if !self.has_board {
            self.has_board = true;
            // Below the screen, so it can come from there. It has no keys before someone needs them.
            let start = draw::place(&self.board, self.screen.1, None, false);
            page.patch_with("view", "all", |page| {
                page.put("view", "board", &start);
                let class = "absolute inset-0 pointer-events-none";
                page.view("above", class, |_| ());
            });
            page.send(&self.out);
            page = Out::new(());
            self.placed = start;
        }
        // One that isn't needed on another screen doesn't leave there either, it never was there.
        self.has_jumped &= !self.is_shown;
        let shown = self.is_shown.then(|| self.pull.unwrap_or(0.0));
        let place = draw::place(
            &self.board,
            self.screen.1,
            shown,
            !self.has_jumped && self.pull.is_none(),
        );
        if place != self.placed {
            page.patch("view", "board", &place);
            self.placed = place;
        }
        // While it leaves, it looks as before.
        if self.is_shown {
            let words = self.shown_offers().iter();
            let words = words.map(|o| (o.text.clone(), o.kind == writing::Kind::Correction));
            let words: Vec<(String, bool)> = words.collect();
            let look = self.look(&words);
            let keys = [0, 1].map(|i| draw::keys(&self.board, i, &look));
            let count = self.board.panes.len();
            self.panes
                .update("board", draw::panes(&self.board), &mut page);
            for (i, keys) in keys.into_iter().enumerate() {
                match i < count {
                    true => self.keys[i].update(&draw::pane_id(i), keys, &mut page),
                    false => self.keys[i].clear(),
                }
            }
            let grid = draw::grid(&self.board, self.page, self.category, &self.stickers);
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
    pub fn offered_texts(&self) -> Vec<String> {
        self.shown_offers().iter().map(|o| o.text.clone()).collect()
    }

    fn key_with(&self, name: &str) -> Option<&Key> {
        let mut keys = self.board.keys.iter();
        keys.find(|k| match &k.act {
            Act::Type(sign) => sign.label == name,
            Act::Category(i) => self.page.categories()[*i].1 == name,
            Act::Pad(pad) => pad.label(false) == name || k.id == name,
            _ => k.id == name,
        })
    }

    #[cfg(test)]
    pub fn board_top(&self) -> f64 {
        self.board.y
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
