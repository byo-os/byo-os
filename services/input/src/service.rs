//! Who types with what: an `ime` for each seat that needs one, the window at the caret, and the menu of the panel.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo::screens::{Place, Screen, Screens};
use byo_kit::component::SERVICE;
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::task::Task;
use byo_kit::{tr, tr_now};

use crate::draw::{self, Content, Shown, Strip};
use crate::engine::{Composition, Engine, Key, Options};
use crate::place::{Rect, at_caret};
use crate::sources::{self, Needs, PLAIN, SOURCES, Source};
use crate::words::Words;

/// How long the text gets to change after a key, before anyone asks where something in it is
const SETTLED: Duration = Duration::from_millis(30);

/// How long it says what is typed with
const BRIEF: Duration = Duration::from_millis(1200);

/// All screens together, if a phone is among them. What is on the main screen can't be seen on that otherwise.
fn around_all(screens: &Screens) -> Option<Place> {
    let is_apart = screens.len() > 1 && screens.iter().any(Screen::is_phone);
    let mut all = screens.iter().filter(|_| is_apart).map(|s| s.place);
    let first = all.next()?;
    Some(all.fold(first, |a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        let right = (a.x + a.width).max(b.x + b.width);
        let bottom = (a.y + a.height).max(b.y + b.height);
        Place::new(x, y, right - x, bottom - y)
    }))
}

/// The screen that the keyboard is on, or the main one
fn screen_of<'a>(screens: &'a Screens, keyboard: Option<&Keyboard>) -> Option<&'a Screen> {
    let its = keyboard.and_then(|k| screens.get(&k.screen));
    its.or_else(|| screens.main())
}

/// Where a screen is. If there is only one, its size is `main`.
fn area_of(screens: &Screens, screen: Option<&Screen>, main: (f64, f64)) -> Place {
    match screen.filter(|_| screens.len() > 1) {
        Some(screen) => screen.place,
        None => Place::new(0.0, 0.0, main.0, main.1),
    }
}

/// What a screen is, if that is something else than the main one, which decides about what doesn't say anything
fn device_of(screens: &Screens, screen: Option<&Screen>) -> Option<&'static str> {
    let main = screens.main()?;
    let screen = screen.filter(|s| s.is_phone() != main.is_phone())?;
    let device = screen.device.as_deref().and_then(byo::screens::device);
    Some(device.unwrap_or("desktop"))
}

/// One step of a wheel
const STEP: f64 = 20.0;

/// Option is how to type many characters on a Mac. Elsewhere, only the right Alt key is.
const HAS_OPTION: bool = cfg!(target_os = "macos");

/// The setting for whether the keyboard on a desktop is shown
const SCREEN_KEYS: &str = "screen-keys";

/// The settings, in the domain `input`, and what they are by default
const SETTINGS: [(&str, &str); 7] = [
    ("sources", PLAIN),
    ("predictions", "true"),
    ("wide-space", "true"),
    ("shift-switches", "true"),
    ("wide-punctuation", "true"),
    ("similar-sounds", "false"),
    ("learn", "true"),
];

/// What takes long, and happens elsewhere. The answers come as [`Input`](crate::Input).
pub trait Work {
    /// Open the dictionaries. `is_fuzzy` is for people who don't distinguish some sounds of Chinese.
    fn load(&mut self, is_fuzzy: bool);
    fn fetch(&mut self);
    fn stop_fetching(&mut self);
    /// Forget what was chosen. The dictionaries aren't used any more, and have to be loaded again.
    fn forget(&mut self);
}

/// How far a download is
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub done: u64,
    /// 0 if nobody knows
    pub total: u64,
}

/// Where the caret is, as whoever draws the text says it
struct Caret {
    target: String,
    /// The object that it is in. It is the target itself if nobody knows more.
    object: String,
    index: Option<usize>,
}

/// Something that is shown for a moment
struct Flash {
    mark: &'static str,
    name: &'static str,
    until: Instant,
}

struct Person {
    number: u32,
    source: &'static Source,
    previous: Option<&'static Source>,
    /// What it was before we were started again
    wanted: Option<&'static Source>,
    /// They stay in the mode that they were in.
    engines: HashMap<&'static str, Box<dyn Engine>>,
    has_ime: bool,
    /// What has the focus, the last one first of all
    targets: Vec<String>,
    /// What something is being composed in, and what that is
    composing: Option<(String, Composition)>,
    caret: Option<Caret>,
    /// On the screen
    rect: Option<Rect>,
    measure_at: Option<Instant>,
    /// The candidate that was last moved to where one can see it, in the strip above a keyboard
    revealed: usize,
    /// Of the window at the caret
    size: Option<(f64, f64)>,
    is_above: bool,
    scrolled: f64,
    /// Since when Shift is down, if nothing else was pressed since
    shift_since: Option<Instant>,
    /// The right Alt key is down.
    has_right_alt: bool,
    flash: Option<Flash>,
}

/// Shift that is held for longer isn't a tap.
const TAP: Duration = Duration::from_millis(300);

/// What an answer is about
struct Question {
    seat: String,
    target: String,
    /// So many characters were inserted after it was asked.
    ahead: usize,
}

/// A keyboard on the screen
struct Keyboard {
    /// Of its `reserve`
    id: String,
    /// The object of the screen that it is on, or nothing for the main one
    screen: String,
    height: f64,
    /// So much of that at its top is for candidates. It can be 0.
    strip: f64,
    /// Where that is on the screen, and how wide, if it isn't right above the bottom
    at: Option<[f64; 3]>,
}

pub struct Service {
    out: SharedOut,
    work: Box<dyn Work>,
    sources: Vec<&'static Source>,
    /// What those who aren't there right now have typed with
    left: HashMap<String, &'static Source>,
    options: Options,
    is_fuzzy: bool,
    words: Words,
    is_loading: bool,
    /// Whether they were looked for since something needed them
    was_loaded: bool,
    /// The `version` of the object of `byo-components`, which can install and remove dictionaries, too
    components: Option<String>,
    /// How far the download is, if there is one
    fetching: Option<Progress>,
    /// For the download, also for one that has failed until someone has seen that
    task: Option<Task>,
    trouble: Option<String>,
    people: BTreeMap<String, Person>,
    last_number: u32,
    /// Who has typed last. The panel shows what they do.
    last_seat: String,
    has_menu: bool,
    /// The keyboard on a desktop is shown, which `byo-keyboard` does.
    has_screen_keys: bool,
    seqs: HashMap<&'static str, u64>,
    questions: HashMap<(&'static str, u64), Question>,
    /// How large the main screen is
    screen: (f64, f64),
    /// All that there are. With only one, how large that is is enough.
    screens: Screens,
    keyboard: Option<Keyboard>,
    has_frame: bool,
    /// All screens together, if what is on one of them can't be seen on another
    around: Option<Place>,
    shortcuts: BTreeSet<&'static str>,
    tray: Option<Vec<Prop>>,
    told: Vec<Prop>,
    drawn: Parts,
}

fn is_modifier(key: &str) -> bool {
    matches!(
        key,
        "Shift"
            | "Control"
            | "Alt"
            | "Meta"
            | "AltGraph"
            | "CapsLock"
            | "NumLock"
            | "Fn"
            | "FnLock"
            | "Super"
            | "Hyper"
            | "ScrollLock"
    )
}

/// Whether it is a key for the language of a keyboard, and that is the one for letters like ours
fn language_key(props: &[Prop]) -> Option<bool> {
    let part = |name| get(props, name).unwrap_or_default();
    match (part("key"), part("code")) {
        ("HangulMode", _) | (_, "Lang1") => Some(false),
        ("Eisu" | "HanjaMode", _) | (_, "Lang2") => Some(true),
        _ => None,
    }
}

fn count(text: &str) -> usize {
    text.chars().count()
}

/// Our own objects have no colon in their names.
fn plain_id(name: &str) -> String {
    let is_good = |c: char| c.is_ascii_alphanumeric() || c == '-';
    name.chars()
        .map(|c| if is_good(c) { c } else { '_' })
        .collect()
}

impl Person {
    fn new(number: u32) -> Self {
        Self {
            number,
            source: &SOURCES[0],
            previous: None,
            wanted: None,
            engines: HashMap::new(),
            has_ime: false,
            targets: Vec::new(),
            composing: None,
            caret: None,
            rect: None,
            measure_at: None,
            revealed: 0,
            size: None,
            is_above: false,
            scrolled: 0.0,
            shift_since: None,
            has_right_alt: false,
            flash: None,
        }
    }

    fn engine(&mut self) -> Option<&mut Box<dyn Engine>> {
        self.engines.get_mut(self.source.id)
    }

    /// What is typed with: a character for it, and what it is called
    fn mark(&self) -> (&'static str, &'static str) {
        let (mark, name) = match self.engines.get(self.source.id) {
            Some(engine) if engine.modes().len() > 1 => (engine.mode().mark, engine.mode().name),
            Some(engine) => (engine.mode().mark, self.source.name),
            None => ("A", self.source.name),
        };
        (mark, tr_now!(name))
    }

    /// Nothing is at the caret any more.
    fn forget_place(&mut self) {
        self.caret = None;
        self.rect = None;
        self.measure_at = None;
    }

    /// The character of what is being composed that the window belongs to
    fn offset(&self) -> usize {
        let choices = self.engines.get(self.source.id).and_then(|e| e.choices());
        choices.map_or(0, |c| c.at)
    }
}

impl Service {
    pub fn new(out: SharedOut, work: Box<dyn Work>) -> Self {
        Self {
            out,
            work,
            sources: vec![&SOURCES[0]],
            left: HashMap::new(),
            options: Options::default(),
            is_fuzzy: false,
            words: Words::default(),
            is_loading: false,
            was_loaded: false,
            components: None,
            fetching: None,
            task: None,
            trouble: None,
            people: BTreeMap::new(),
            last_number: 0,
            last_seat: String::new(),
            has_menu: false,
            has_screen_keys: false,
            seqs: HashMap::new(),
            questions: HashMap::new(),
            screen: (0.0, 0.0),
            screens: Screens::default(),
            keyboard: None,
            has_frame: false,
            around: None,
            shortcuts: BTreeSet::new(),
            tray: None,
            told: Vec::new(),
            drawn: Parts::default(),
        }
    }

    pub fn start(&mut self) {
        self.out.batch(|em| {
            em.observe_many(&["seat", "components", "reserve", "screen"])?;
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "input"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            let props = [
                val("domain", "keyboard"),
                val("key", "panel"),
                val("default", "false"),
            ];
            em.upsert("setting", SCREEN_KEYS, &props)?;
            Ok(())
        });
        byo_kit::formats::observe(&self.out);
        self.tell();
    }

    /// Whoever shows the settings knows from this what there is.
    fn tell(&mut self) {
        let lines = SOURCES
            .iter()
            .map(|s| format!("{}={}", s.id, tr_now!(s.name)));
        let mut props = vec![val("available", lines.collect::<Vec<_>>().join("\n"))];
        let chosen = self.sources.iter().map(|s| s.id);
        props.push(val("chosen", chosen.collect::<Vec<_>>().join("\n")));
        let missing = self.missing().map(|n| n.name());
        let missing = byo_kit::formats::list(&missing.collect::<Vec<_>>());
        if self.was_loaded && !self.is_loading && !missing.is_empty() {
            props.push(val("missing", missing));
        }
        flag_if(&mut props, "fetching", self.fetching.is_some());
        props.extend(self.trouble.as_ref().map(|t| val("trouble", t.as_str())));
        if props != self.told {
            self.out
                .batch(|em| em.upsert("input-methods", "methods", &props));
            self.told = props;
        }
    }

    /// Dictionaries that someone needs, but that aren't there
    fn missing(&self) -> impl Iterator<Item = Needs> {
        let needs: BTreeSet<Needs> = self.sources.iter().filter_map(|s| s.needs).collect();
        let words = self.words.clone();
        needs.into_iter().filter(move |n| !n.is_met(&words))
    }

    fn seq(&mut self, kind: &'static str) -> u64 {
        let next = self.seqs.entry(kind).or_default();
        *next += 1;
        *next - 1
    }

    fn person(&mut self, seat: &str) -> &mut Person {
        if !self.people.contains_key(seat) {
            self.last_number += 1;
            self.people
                .insert(seat.to_owned(), Person::new(self.last_number));
        }
        self.people.get_mut(seat).expect("it was just made")
    }

    /// Someone has just come.
    fn arrive(&mut self, seat: &str) {
        // The compositor may have started again.
        let before = self.left.remove(seat);
        if let Some(before) = before.filter(|b| self.sources.iter().any(|s| s.id == b.id)) {
            return self.switch(seat, before, false);
        }
        let first = self.sources[0];
        if self.person(seat).source.is_plain() && !first.is_plain() {
            self.switch(seat, first, false);
        }
    }

    fn seat_of(&self, number: u32) -> Option<String> {
        let mut people = self.people.iter();
        let found = people.find(|(_, p)| p.number == number);
        found.map(|(seat, _)| seat.clone())
    }

    // -- Sources -----------------------------------------------------------------

    fn set(&mut self, key: &str, value: &str) {
        let is_on = value != "false";
        match key {
            "sources" => return self.set_sources(sources::parse(value)),
            "predictions" => self.options.predicts = is_on,
            "wide-space" => self.options.has_wide_spaces = is_on,
            "shift-switches" => self.options.shift_switches = is_on,
            "wide-punctuation" => self.options.has_wide_punctuation = is_on,
            "learn" => self.options.learns = is_on,
            "similar-sounds" => {
                if std::mem::replace(&mut self.is_fuzzy, is_on) != is_on && self.was_loaded {
                    self.close_words();
                    self.load();
                }
                return;
            }
            _ => return,
        }
        for person in self.people.values_mut() {
            for engine in person.engines.values_mut() {
                engine.set_options(&self.options);
            }
        }
    }

    fn set_sources(&mut self, new: Vec<&'static Source>) {
        self.sources = new;
        let needs_words = self.sources.iter().any(|s| s.needs.is_some());
        if needs_words && !self.was_loaded && !self.is_loading {
            self.load();
        }
        if !self.has_frame && self.sources.iter().any(|s| !s.is_plain()) {
            self.has_frame = true;
            let mut page = Page::new(());
            draw::frame(&mut page);
            page.send(&self.out);
        }
        self.set_shortcuts();
        let seats: Vec<String> = self.people.keys().cloned().collect();
        for seat in seats {
            let first = self.sources[0];
            let sources = self.sources.clone();
            let person = self.person(&seat);
            person.previous = person.previous.filter(|p| sources.contains(p));
            let wanted = person.wanted.take().filter(|w| sources.contains(w));
            let is_there = sources.contains(&person.source);
            if let Some(source) = wanted {
                self.switch(&seat, source, false);
            } else if !is_there {
                self.switch(&seat, first, false);
            }
        }
    }

    /// Keys for changing between them, if there is something to change
    fn set_shortcuts(&mut self) {
        const ALL: [(&str, &str); 4] = [
            ("last", "Ctrl+Space"),
            ("next", "Ctrl+Alt+Space"),
            ("own-letters", "Lang1 HangulMode"),
            ("our-letters", "Lang2 Eisu"),
        ];
        let has_keys = |s: &&Source| s.is_korean() || s.is_japanese();
        let has_keys = self.sources.iter().any(has_keys);
        for (id, keys) in ALL {
            let is_wanted = self.sources.len() > 1 && (has_keys || !id.ends_with("letters"));
            if is_wanted && self.shortcuts.insert(id) {
                self.out
                    .batch(|em| em.upsert("shortcut", id, &[val("keys", keys)]));
            } else if !is_wanted && self.shortcuts.remove(id) {
                self.out.batch(|em| em.destroy("shortcut", id));
            }
        }
    }

    /// Have the `ime` that a seat needs, or none.
    fn update_ime(&mut self, seat: &str) {
        let person = self.person(seat);
        let (number, needs_it) = (person.number, !person.source.is_plain());
        if person.has_ime == needs_it {
            return;
        }
        person.has_ime = needs_it;
        if !needs_it {
            // It won't be told about them any more.
            person.targets.clear();
        }
        let id = format!("method-{number}");
        self.out.batch(|em| match needs_it {
            true => em.upsert("ime", &id, &[val("seat", seat)]),
            false => em.destroy("ime", &id),
        });
    }

    /// Have someone type with another source from now on.
    fn switch(&mut self, seat: &str, source: &'static Source, is_shown: bool) {
        self.commit(seat);
        let (options, words) = (self.options.clone(), self.words.clone());
        let person = self.person(seat);
        if person.source != source {
            person.previous = Some(person.source);
            person.source = source;
        }
        if !person.engines.contains_key(source.id)
            && let Some(mut engine) = source.engine()
        {
            engine.set_options(&options);
            engine.set_words(&words);
            person.engines.insert(source.id, engine);
        }
        let target = person.targets.last().cloned();
        let mut state = vec![val("seat", seat), val("source", source.id)];
        state.extend(person.previous.map(|p| val("previous", p.id)));
        let number = person.number;
        let id = format!("person-{}", plain_id(seat));
        self.out.batch(|em| {
            em.upsert("state", &id, &state)?;
            // A keyboard on the screen has other letters on its keys then.
            let props = [val("seat", seat), val("source", source.id)];
            em.upsert("input-source", &format!("source-{number}"), &props)
        });
        self.update_ime(seat);
        if is_shown {
            self.flash(seat, target);
        }
    }

    /// Someone else has a choice of them, such as the keyboard on the screen.
    fn use_source(&mut self, props: &[Prop]) {
        let source = get(props, "source").and_then(sources::find);
        let source = source.filter(|s| self.sources.contains(s));
        let seat = get(props, "seat").unwrap_or(&self.last_seat).to_owned();
        if let (Some(source), Some(person)) = (source, self.people.get(&seat))
            && person.source != source
        {
            self.last_seat.clone_from(&seat);
            self.switch(&seat, source, false);
        }
    }

    /// Say what is typed with, next to the caret.
    fn flash(&mut self, seat: &str, target: Option<String>) {
        let person = self.person(seat);
        let (mark, name) = person.mark();
        person.flash = Some(Flash {
            mark,
            name,
            until: Instant::now() + BRIEF,
        });
        person.forget_place();
        if let Some(target) = target {
            self.ask_context(seat, &target, 0);
        }
    }

    /// The one before, or the next one of all
    fn switch_to_other(&mut self, seat: &str, is_last: bool) {
        let sources = self.sources.clone();
        let person = self.person(seat);
        let at = sources.iter().position(|s| *s == person.source);
        let next = sources[at.map_or(0, |at| (at + 1) % sources.len())];
        let last = person.previous.filter(|p| is_last && sources.contains(p));
        self.switch(seat, last.unwrap_or(next), true);
    }

    /// The keys on Japanese and Korean keyboards that say what the others type. Returns whether that means anything
    /// here.
    fn switch_letters(&mut self, seat: &str, to_ours: bool) -> bool {
        let sources = self.sources.clone();
        let now = self.person(seat).source;
        let find = |f: fn(&Source) -> bool| sources.iter().copied().find(|s| f(s));
        let plain = find(Source::is_plain).or(find(Source::is_latin));
        let to = match to_ours {
            // Next to it is the one for Hanja.
            true if now.is_korean() => return false,
            true if now.is_japanese() => plain,
            true => return false,
            false if now.is_korean() => {
                // There is only one key on that keyboard, which goes back, too.
                let before = self.person(seat).previous.filter(|p| !p.is_korean());
                before.filter(|p| sources.contains(p)).or(plain)
            }
            false if now.is_japanese() => None,
            false => find(Source::is_japanese).or(find(Source::is_korean)),
        };
        if let Some(to) = to {
            self.switch(seat, to, true);
        }
        if self.person(seat).source.is_japanese() {
            let mode = if to_ours { "latin" } else { "hiragana" };
            self.set_mode(seat, mode);
        }
        to.is_some() || now.is_japanese()
    }

    fn set_mode(&mut self, seat: &str, mode: &str) {
        let person = self.person(seat);
        let Some(engine) = person.engine().filter(|e| e.mode().id != mode) else {
            return;
        };
        let done = engine.set_mode(mode);
        let target = person.composing.as_ref().map(|(t, _)| t.clone());
        let target = target.or_else(|| person.targets.last().cloned());
        if let Some(target) = &target {
            self.show(seat, target, &done);
        }
        self.flash(seat, target);
    }

    // -- Text --------------------------------------------------------------------

    /// Finish what someone is composing, as it is.
    fn commit(&mut self, seat: &str) {
        let person = self.person(seat);
        let Some((target, _)) = person.composing.clone() else {
            return;
        };
        let done = person.engine().map(|e| e.finish()).unwrap_or_default();
        self.show(seat, &target, &done);
    }

    /// Insert what is done, and show what isn't.
    fn show(&mut self, seat: &str, target: &str, done: &str) {
        let person = self.person(seat);
        let needs_words = person.source.needs.is_some();
        let Some(engine) = person.engine() else {
            return;
        };
        let new = engine.composition();
        let has_window = engine.choices().is_some() || engine.misses_words();
        let was_composing = person.composing.is_some();
        if done.is_empty() && new.is_empty() && !was_composing {
            return;
        }
        if !new.is_empty() {
            person.flash = None;
        }
        // Korean has no window that belongs somewhere.
        if needs_words && !new.is_empty() {
            if !was_composing {
                // Before the text changes, so that it is clear what the answer means.
                person.forget_place();
                self.ask_context(seat, target, count(done));
            } else if !done.is_empty() {
                // It begins that much later, whether that is known already or not.
                if let Some(caret) = &mut person.caret {
                    caret.index = caret.index.map(|i| i + count(done));
                }
                let questions = self.questions.values_mut();
                for question in questions.filter(|q| q.seat == seat) {
                    question.ahead += count(done);
                }
            }
        }
        let person = self.person(seat);
        if new.is_empty() {
            person.forget_place();
        } else if has_window {
            person.measure_at = Some(Instant::now() + SETTLED);
        }
        let is_same = done.is_empty()
            && person
                .composing
                .as_ref()
                .is_some_and(|(_, old)| *old == new);
        let props = (!is_same && !(new.is_empty() && !done.is_empty())).then(|| {
            let mut props = vec![
                val("text", new.text.as_str()),
                val("cursor", new.cursor.to_string()),
                val("seat", seat),
            ];
            if !new.spans.is_empty() {
                props.push(val("spans", new.spans()));
            }
            props
        });
        person.composing = (!new.is_empty()).then(|| (target.to_owned(), new));
        if done.is_empty() && props.is_none() {
            return;
        }
        self.out.batch(|em| {
            if !done.is_empty() {
                em.message("text", target, &[val("text", done), val("seat", seat)])?;
            }
            match &props {
                Some(props) => em.message("compose", target, props),
                None => Ok(()),
            }
        });
    }

    /// Returns whether it is for us.
    fn key(&mut self, seat: &str, props: &[Prop]) -> bool {
        let name = get(props, "key").unwrap_or_default();
        let Some(target) = get(props, "target") else {
            return false;
        };
        let held = ["mod-ctrl", "mod-alt", "mod-meta"].map(|m| has(props, m));
        let person = self.person(seat);
        person.shift_since = None;
        if is_modifier(name) {
            let is_alone = name == "Shift" && held == [false; 3] && !has(props, "repeat");
            person.shift_since = is_alone.then(Instant::now);
            person.has_right_alt |= get(props, "code") == Some("AltRight");
            return false;
        }
        let is_elsewhere = person.composing.as_ref().is_some_and(|(t, _)| t != target);
        if is_elsewhere {
            self.commit(seat);
        }
        self.last_seat = seat.to_owned();
        let [ctrl, alt, meta] = held;
        let is_on_screen = self.is_on_screen(props);
        let person = self.person(seat);
        let has_option = person.has_right_alt || HAS_OPTION && alt;
        let engine = person.engines.get(person.source.id);
        let takes_option = engine.is_some_and(|e| e.takes_option());
        let takes_screen_keys = engine.is_none_or(|e| e.takes_screen_keys());
        let is_for_app = meta || alt && !(has_option && takes_option);
        if is_for_app || is_on_screen && !takes_screen_keys {
            self.commit(seat);
            return false;
        }
        if let Some(to_ours) = language_key(props).filter(|_| !ctrl)
            && self.switch_letters(seat, to_ours)
        {
            return true;
        }
        let key = Key {
            key: name.to_owned(),
            code: get(props, "code").unwrap_or_default().to_owned(),
            shift: has(props, "mod-shift"),
            ctrl,
            alt: has_option,
            repeats: has(props, "repeat"),
        };
        let person = self.person(seat);
        let Some(engine) = person.engine() else {
            return false;
        };
        let mode = engine.mode();
        let (done, is_ours) = match engine.key(&key) {
            Some(done) => (done, true),
            None => (engine.finish(), false),
        };
        let has_changed = engine.mode() != mode;
        self.show(seat, target, &done);
        if has_changed {
            self.flash(seat, Some(target.to_owned()));
        }
        is_ours
    }

    /// Whether a key is one of the keyboard on the screen
    fn is_on_screen(&self, props: &[Prop]) -> bool {
        let client = |id: &str| id.split_once(':').map(|(client, _)| client.to_owned());
        let screen = self.keyboard.as_ref().and_then(|k| client(&k.id));
        let from = get(props, "keyboard").and_then(client);
        screen.is_some() && screen == from
    }

    fn release(&mut self, seat: &str, props: &[Prop]) {
        let person = self.person(seat);
        if get(props, "code") == Some("AltRight") {
            person.has_right_alt = false;
        }
        // Whoever holds it selects something with the pointer, which we don't hear about.
        let since = person.shift_since.take();
        let is_alone = since.is_some_and(|since| since.elapsed() < TAP);
        let target = get(props, "target");
        let (true, Some("Shift"), Some(target)) = (is_alone, get(props, "key"), target) else {
            return;
        };
        let Some(engine) = person.engine() else {
            return;
        };
        let mode = engine.mode();
        let done = engine.tap_shift();
        let has_changed = engine.mode() != mode;
        self.show(seat, target, &done);
        if has_changed {
            self.flash(seat, Some(target.to_owned()));
        }
    }

    fn focus(&mut self, seat: &str, target: &str) {
        let person = self.person(seat);
        person.targets.retain(|t| t != target);
        person.targets.push(target.to_owned());
        // Something in front of the last one has it now.
        if person.composing.as_ref().is_some_and(|(t, _)| t != target) {
            self.commit(seat);
        }
        self.last_seat = seat.to_owned();
        if self.person(seat).flash.is_some() {
            self.ask_context(seat, target, 0);
        }
    }

    fn blur(&mut self, seat: &str, target: &str) {
        let person = self.person(seat);
        person.targets.retain(|t| t != target);
        // Whoever has the focus next may be told that they are released.
        (person.shift_since, person.has_right_alt) = (None, false);
        if person
            .composing
            .take_if(|(t, _)| t.as_str() == target)
            .is_some()
        {
            // The compositor has inserted it.
            if let Some(engine) = person.engine() {
                engine.clear();
            }
            person.forget_place();
        }
    }

    // -- Where it is -------------------------------------------------------------

    fn ask(&mut self, kind: &'static str, object: &str, props: &[Prop], question: Question) {
        let seq = self.seq(kind);
        self.questions.insert((kind, seq), question);
        self.out.batch(|em| em.request(kind, seq, object, props));
    }

    fn ask_context(&mut self, seat: &str, target: &str, ahead: usize) {
        let question = Question {
            seat: seat.to_owned(),
            target: target.to_owned(),
            ahead,
        };
        self.ask("text-context", target, &[val("seat", seat)], question);
    }

    fn measure(&mut self, seat: &str) {
        let person = self.person(seat);
        person.measure_at = None;
        let offset = person.offset();
        let Some(caret) = &person.caret else {
            return;
        };
        let (object, target) = (caret.object.clone(), caret.target.clone());
        let index = caret.index.map(|i| val("index", (i + offset).to_string()));
        let question = Question {
            seat: seat.to_owned(),
            target,
            ahead: 0,
        };
        self.ask("measure", &object, index.as_slice(), question);
    }

    fn answer(&mut self, kind: &'static str, seq: u64, props: &[Prop]) {
        let Some(question) = self.questions.remove(&(kind, seq)) else {
            return;
        };
        // Where nobody knows it, it is most likely what the keyboard is for.
        let screen = screen_of(&self.screens, self.keyboard.as_ref());
        let area = area_of(&self.screens, screen, self.screen);
        let Some(person) = self.people.get_mut(&question.seat) else {
            return;
        };
        let is_there = match &person.composing {
            Some((target, _)) => *target == question.target,
            None => person.flash.is_some(),
        };
        if !is_there {
            return;
        }
        if kind == "text-context" {
            // Only where it is. The text itself is nobody's business.
            let object = get(props, "caret").filter(|_| !has(props, "error"));
            let index = get(props, "caret-index").and_then(|i| i.parse::<usize>().ok());
            person.caret = Some(Caret {
                object: object.unwrap_or(&question.target).to_owned(),
                index: index
                    .filter(|_| object.is_some())
                    .map(|i| i + question.ahead),
                target: question.target,
            });
            // It is measured again once the text has its new layout.
            let later = person.measure_at;
            self.measure(&question.seat);
            self.person(&question.seat).measure_at = later;
            return;
        }
        let side = |name| number(props, name);
        let rect = (|| {
            Some(Rect {
                x: side("x")?,
                y: side("y")?,
                w: side("width").unwrap_or(0.0),
                h: side("height").unwrap_or(0.0),
            })
        })();
        let is_whole = person.caret.as_ref().is_none_or(|c| c.object == c.target);
        person.rect = Some(match rect {
            Some(rect) if is_whole => rect.last_line(),
            Some(rect) => rect,
            None => {
                let rect = Rect::bottom_of((area.width, area.height));
                rect.moved(area.x, area.y)
            }
        });
    }

    // -- Dictionaries ------------------------------------------------------------

    /// The dictionaries that there are
    pub fn loaded(&mut self, words: Words) {
        self.words = words;
        (self.is_loading, self.was_loaded) = (false, true);
        for person in self.people.values_mut() {
            for engine in person.engines.values_mut() {
                engine.set_words(&self.words);
            }
        }
        let seats: Vec<String> = self.people.keys().cloned().collect();
        for seat in seats {
            // It can say now what is meant.
            let target = self.people[&seat]
                .composing
                .as_ref()
                .map(|(t, _)| t.clone());
            if let Some(target) = target {
                self.show(&seat, &target, "");
            }
        }
        self.tell();
    }

    fn about(&self, progress: &Progress) -> Vec<Prop> {
        let names: Vec<_> = self.missing().map(Needs::name).collect();
        let mut props = vec![
            val("title", tr!("Downloading dictionaries")),
            val("status", byo_kit::formats::list(&names)),
            val("app-id", "byo-input"),
            val("icon", "sf:arrow.down.circle fd:folder-download"),
            val("can", "cancel"),
        ];
        if progress.total > 0 {
            props.extend([
                val("done", progress.done.to_string()),
                val("total", progress.total.to_string()),
                val("unit", "bytes"),
            ]);
        }
        props
    }

    fn fetch(&mut self) {
        if self.fetching.is_some() || self.missing().next().is_none() {
            return;
        }
        self.trouble = None;
        self.show_progress(Progress::default());
        self.work.fetch();
    }

    /// The download is so far.
    pub fn fetched(&mut self, progress: Progress) {
        // It can have been cancelled in the meantime.
        if self.fetching.is_some() {
            self.show_progress(progress);
        }
    }

    fn show_progress(&mut self, progress: Progress) {
        let props = self.about(&progress);
        if self.fetching.replace(progress).is_none() {
            self.task = None;
        }
        let task = self.task.get_or_insert_with(|| Task::new("fetching"));
        self.out.page(|page| task.set(props, page));
        self.tell();
    }

    /// The download has ended, and may have failed.
    pub fn fetch_ended(&mut self, result: Result<(), String>) {
        if self.fetching.take().is_none() {
            return;
        }
        match result {
            Ok(()) => {
                self.end_task();
                self.out
                    .batch(|em| em.message("look", SERVICE, &[] as &[Prop]));
                self.load();
            }
            Err(trouble) => {
                if let Some(task) = &mut self.task {
                    self.out.page(|page| task.failed(&trouble, page));
                }
                self.trouble = Some(trouble);
            }
        }
        self.tell();
    }

    fn stop_fetching(&mut self) {
        self.work.stop_fetching();
        self.fetching = None;
        self.end_task();
        self.tell();
    }

    fn end_task(&mut self) {
        if let Some(mut task) = self.task.take() {
            self.out.page(|page| task.end(page));
        }
    }

    fn load(&mut self) {
        self.is_loading = true;
        self.work.load(self.is_fuzzy);
    }

    /// They write what they have learned when nobody has them any more.
    fn close_words(&mut self) {
        self.words = Words::default();
        for person in self.people.values_mut() {
            for engine in person.engines.values_mut() {
                engine.set_words(&self.words);
            }
        }
    }

    fn forget(&mut self) {
        self.close_words();
        self.work.forget();
        self.load();
    }

    // -- What people do ----------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let own = get(props, "seat").map(str::to_owned);
        if let Some(n) = id.strip_prefix("method-").and_then(|n| n.parse().ok()) {
            let Some(seat) = self.seat_of(n) else {
                return false;
            };
            let target = get(props, "target").unwrap_or_default();
            match kind {
                "keydown" => return self.key(&seat, props),
                "keyup" => self.release(&seat, props),
                "focus" => self.focus(&seat, target),
                "blur" => self.blur(&seat, target),
                _ => {}
            }
            return false;
        }
        if let Some((n, index)) = draw::parse_id(id) {
            if let Some(seat) = self.seat_of(n) {
                self.window_event(kind, &seat, index, props);
            }
            return true;
        }
        // Without one, it is whoever was the last.
        let seat = own.unwrap_or_else(|| self.last_seat.clone());
        match (kind, id) {
            ("resize", "screen") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
            }
            ("change", SCREEN_KEYS) => {
                self.has_screen_keys = get(props, "value") == Some("true");
            }
            ("change", id) => {
                if let Some(key) = id.strip_prefix("set-") {
                    self.set(key, get(props, "value").unwrap_or_default());
                    self.tell();
                }
            }
            ("cancel", "fetching") => self.stop_fetching(),
            ("close", "fetching") => self.end_task(),
            ("open-menu", "source") => {
                if !seat.is_empty() {
                    self.last_seat.clone_from(&seat);
                    self.open_menu(&seat);
                }
            }
            ("close-menu", "source") => {
                if std::mem::take(&mut self.has_menu) {
                    self.out.batch(|em| em.destroy("menu", "menu"));
                }
            }
            ("activate", id) if !seat.is_empty() => {
                self.last_seat.clone_from(&seat);
                match id {
                    "last" => self.switch_to_other(&seat, true),
                    "next" => self.switch_to_other(&seat, false),
                    "own-letters" | "our-letters" => {
                        self.switch_letters(&seat, id == "our-letters");
                    }
                    "menu-fetch" => self.fetch(),
                    "menu-keyboard" => {
                        let props = [val("value", (!self.has_screen_keys).to_string())];
                        self.out.batch(|em| em.message("set", SCREEN_KEYS, &props));
                    }
                    _ => {
                        if let Some(source) = id.strip_prefix("use-").and_then(sources::find) {
                            self.switch(&seat, source, true);
                        } else if let Some(mode) = id.strip_prefix("mode-") {
                            self.set_mode(&seat, mode);
                        }
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Something happened to the window at the caret.
    fn window_event(&mut self, kind: &str, seat: &str, index: Option<usize>, props: &[Prop]) {
        let person = self.person(seat);
        match (kind, index) {
            ("resize", None) => {
                let side = |name| number(props, name).unwrap_or(0.0);
                person.size = Some((side("width"), side("height")));
            }
            ("press", None) => self.fetch(),
            ("click", Some(index)) => {
                let target = person.composing.as_ref().map(|(t, _)| t.clone());
                if let (Some(target), Some(engine)) = (target, person.engine()) {
                    let done = engine.choose(index);
                    self.show(seat, &target, &done);
                }
            }
            ("scroll", None) => {
                person.scrolled += number(props, "delta-y").unwrap_or(0.0);
                let target = person.composing.as_ref().map(|(t, _)| t.clone());
                if person.scrolled.abs() >= STEP
                    && let Some(target) = target
                {
                    // What is below comes with a negative one.
                    let forwards = std::mem::take(&mut person.scrolled) < 0.0;
                    if let Some(engine) = person.engine() {
                        engine.turn(forwards);
                    }
                    self.show(seat, &target, "");
                }
            }
            _ => {}
        }
    }

    fn open_menu(&mut self, seat: &str) {
        let sources = self.sources.clone();
        let is_missing = self.missing().next().is_some() && self.was_loaded && !self.is_loading;
        let is_fetching = self.fetching.is_some();
        let has_screen_keys = self.has_screen_keys;
        let person = self.person(seat);
        let chosen = person.source;
        let modes = person.engine().map(|e| (e.modes(), e.mode()));
        let mut page = Page::new(());
        page.patch_with("tray-item", "source", |page| {
            page.put_with("menu", "menu", &[], |page| {
                let mut item = |id: &str, label: &str, is_on: bool| {
                    let mut props = vec![val("label", label), val("type", "radio")];
                    flag_if(&mut props, "checked", is_on);
                    page.put("menu-item", id, &props);
                };
                for source in &sources {
                    item(
                        &format!("use-{}", source.id),
                        tr_now!(source.name),
                        *source == chosen,
                    );
                }
                let line = [val("type", "separator")];
                if let Some((modes, mode)) = modes.filter(|(modes, _)| modes.len() > 1) {
                    page.put("menu-item", "line-modes", &line);
                    for one in modes {
                        let label = format!("{}  {}", one.mark, tr_now!(one.name));
                        let mut props = vec![val("label", label), val("type", "radio")];
                        flag_if(&mut props, "checked", one == mode);
                        page.put("menu-item", &format!("mode-{}", one.id), &props);
                    }
                }
                if is_missing {
                    page.put("menu-item", "line-fetch", &line);
                    let mut props = vec![val("label", tr!("Download Dictionaries"))];
                    flag_if(&mut props, "disabled", is_fetching);
                    page.put("menu-item", "menu-fetch", &props);
                }
                page.put("menu-item", "line-keyboard", &line);
                let label = match has_screen_keys {
                    true => tr!("Hide Keyboard"),
                    false => tr!("Show Keyboard"),
                };
                page.put("menu-item", "menu-keyboard", &[val("label", label)]);
            });
        });
        page.send(&self.out);
        self.has_menu = true;
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        if byo_kit::formats::is_new(&commands) {
            self.tell();
        }
        for command in commands {
            if self.screens.apply(&command) {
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
                    let id = local(&id);
                    let handled = [val("handled", self.event(kind, id, &props).to_string())];
                    self.out.batch(|em| em.ack(kind, seq, &handled));
                }
                Command::Response {
                    kind, seq, props, ..
                } => match kind.as_str() {
                    "text-context" => self.answer("text-context", seq, &props),
                    "measure" => self.answer("measure", seq, &props),
                    _ => {}
                },
                Command::Message { kind, props, .. } => match kind.as_str() {
                    "use" => self.use_source(&props),
                    "fetch" => self.fetch(),
                    "forget" => self.forget(),
                    _ => {}
                },
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                Command::Upsert { kind, id, .. } if kind == "seat" => self.arrive(&id),
                Command::Destroy { kind, id } if kind == "seat" => self.leave(&id),
                Command::Upsert { kind, id, props } if kind == "reserve" => {
                    if has(&props, "keyboard") {
                        let side = |name| number(&props, name).unwrap_or(0.0);
                        let (height, strip) = (side("bottom"), side("candidates"));
                        let at = get(&props, "candidates-at").unwrap_or_default();
                        let at: Vec<f64> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
                        let at = <[f64; 3]>::try_from(at).ok();
                        let id = id.to_string();
                        let screen = get(&props, "screen").unwrap_or_default().to_owned();
                        self.keyboard = Some(Keyboard {
                            id,
                            screen,
                            height,
                            strip,
                            at,
                        });
                    }
                }
                Command::Destroy { kind, id } if kind == "reserve" => {
                    self.keyboard.take_if(|k| id == k.id.as_str());
                }
                Command::Upsert { kind, props, .. } if kind == "components" => {
                    let version = get(&props, "version").map(str::to_owned);
                    let old = std::mem::replace(&mut self.components, version);
                    if old.is_some() && old != self.components && self.was_loaded {
                        self.load();
                    }
                }
                // From before we were started again
                Command::Upsert { kind, props, .. } if kind == "state" => {
                    let source = |name| get(&props, name).and_then(sources::find);
                    if let Some(seat) = get(&props, "seat") {
                        let person = self.person(seat);
                        person.wanted = source("source");
                        person.previous = source("previous");
                    }
                }
                _ => {}
            }
        }
    }

    /// Someone isn't there any more.
    fn leave(&mut self, seat: &str) {
        let Some(person) = self.people.remove(seat) else {
            return;
        };
        self.left.insert(seat.to_owned(), person.source);
        let id = format!("person-{}", plain_id(seat));
        self.out.batch(|em| {
            if person.has_ime {
                em.destroy("ime", &format!("method-{}", person.number))?;
            }
            em.destroy("input-source", &format!("source-{}", person.number))?;
            em.destroy("state", &id)
        });
        if self.last_seat == seat {
            self.last_seat.clear();
        }
    }

    // -- Showing it --------------------------------------------------------------

    /// What is at the caret of someone, if anything is
    fn content(&self, person: &Person) -> Option<Content> {
        if let Some(flash) = &person.flash {
            return Some(Content::Source(flash.mark, flash.name));
        }
        let engine = person.engines.get(person.source.id)?;
        person.composing.as_ref()?;
        if let Some(choices) = engine.choices() {
            return Some(Content::Choices(choices));
        }
        let needs = person.source.needs?;
        if !engine.misses_words() || needs.is_met(&self.words) || self.is_loading {
            return None;
        }
        let name = needs.name();
        Some(match (&self.fetching, &self.trouble) {
            (Some(Progress { done, total }), _) if *total > 0 => {
                let percent = byo_kit::formats::percent((*done as f64 / *total as f64).min(1.0));
                let what = tr!(
                    "Downloading the {name} dictionary: {percent}",
                    name,
                    percent
                );
                Content::Notice(what, false)
            }
            (Some(_), _) => {
                let what = tr!("Downloading the {name} dictionary", name);
                Content::Notice(what, false)
            }
            (None, Some(trouble)) => {
                let what = tr!(
                    "The {name} dictionary can’t be downloaded: {trouble}",
                    name,
                    trouble
                );
                Content::Notice(what, true)
            }
            (None, None) => {
                let what = tr!("The {name} dictionary isn’t installed", name);
                Content::Notice(what, true)
            }
        })
    }

    pub fn draw(&mut self) {
        self.draw_tray();
        if !self.has_frame {
            return;
        }
        let (screens, main) = (&self.screens, self.screen);
        let all = around_all(screens);
        let corner = all.map_or((0.0, 0.0), |a| (a.x, a.y));
        let is_moved = std::mem::replace(&mut self.around, all) != all;
        let keyboard = self.keyboard.as_ref();
        let on = screen_of(screens, keyboard);
        let has_several = screens.len() > 1;
        let covered = keyboard.map_or(0.0, |k| k.height);
        let area = area_of(screens, on, main);
        let strip = keyboard.filter(|k| k.strip > 0.0).map(|k| Strip {
            y: area.y + k.at.map_or((area.height - covered).max(0.0), |at| at[1]) - corner.1,
            height: k.strip,
            across: match k.at {
                Some([x, _, width]) => Some((area.x + x - corner.0, width)),
                None => has_several.then_some((area.x - corner.0, area.width)),
            },
            device: device_of(screens, on),
        });
        // The one that a caret is on, if that can be another one than that of the keyboard
        let around = |rect: Rect| match has_several {
            true => screens.at(rect.x, rect.y),
            false => on,
        };
        let is_there = |rect: Option<Rect>| match rect {
            Some(rect) => around(rect).map(|s| &s.id) == on.map(|s| &s.id),
            None => !has_several,
        };
        // What someone types with is only shown for a moment, also then.
        let is_in_strip = |content: &Content, rect: Option<Rect>| {
            let is_brief = matches!(content, Content::Source(..));
            strip.filter(|_| !is_brief && is_there(rect))
        };
        let contents = self.people.iter().filter_map(|(seat, person)| {
            let content = self.content(person)?;
            // It would only jump from somewhere else.
            let has_place = person.rect.is_some() || is_in_strip(&content, person.rect).is_some();
            has_place.then(|| (seat.clone(), content))
        });
        let mut contents: HashMap<String, Content> = contents.collect();
        let mut windows = Vec::new();
        let mut revealed = Vec::new();
        for (seat, person) in &mut self.people {
            let Some(content) = contents.remove(seat) else {
                (person.size, person.is_above) = (None, false);
                continue;
            };
            if let Some(place) = is_in_strip(&content, person.rect) {
                (person.size, person.is_above) = (None, false);
                let current = match &content {
                    Content::Choices(choices) => choices.current.unwrap_or(0),
                    _ => 0,
                };
                if std::mem::replace(&mut person.revealed, current) != current {
                    revealed.push(draw::choice_id(person.number, current));
                }
                let shown = Shown {
                    number: person.number,
                    content,
                    lang: person.source.lang,
                    at: None,
                    device: None,
                };
                windows.push(draw::strip(&shown, place));
                continue;
            }
            // Only what is in the strip needs none.
            let Some(rect) = person.rect else {
                continue;
            };
            let area = area_of(screens, around(rect), main);
            // What is below a keyboard can't be seen.
            let bottom = match is_there(Some(rect)) {
                true => (area.height - covered).max(0.0),
                false => area.height,
            };
            let at = person.size.map(|size| {
                let rect = rect.moved(-area.x, -area.y);
                let (x, y, is_above) = at_caret(rect, size, (area.width, bottom), person.is_above);
                person.is_above = is_above;
                (x + area.x - corner.0, y + area.y - corner.1)
            });
            windows.push(draw::window(&Shown {
                number: person.number,
                content,
                lang: person.source.lang,
                at,
                device: device_of(screens, around(rect)),
            }));
        }
        let mut page = Page::new(());
        if is_moved {
            draw::cover(all, &mut page);
        }
        self.drawn.update("all", windows, &mut page);
        for candidate in &revealed {
            page.message("reveal", candidate, &[]);
        }
        page.send(&self.out);
    }

    /// What the panel shows, which is nothing if there is nothing to choose from
    fn draw_tray(&mut self) {
        let person = self.people.get(&self.last_seat);
        let person = person.or_else(|| self.people.values().next());
        let person = person.filter(|_| self.sources.len() > 1);
        let new = person.map(|person| {
            let (mark, name) = person.mark();
            vec![
                val("app-id", "byo-input"),
                // The panel shows the first character.
                val("title", format!("{mark} {name}")),
                val("tooltip", name),
                val("status", "active"),
                flag("has-menu"),
                flag("menu-only"),
            ]
        });
        if new == self.tray {
            return;
        }
        self.out.batch(|em| match (&new, &self.tray) {
            (Some(props), None) => em.upsert("tray-item", "source", props),
            (Some(props), Some(_)) => em.patch("tray-item", "source", props),
            (None, _) => em.destroy("tray-item", "source"),
        });
        if new.is_none() {
            self.has_menu = false;
        }
        self.tray = new;
    }

    // -- Time --------------------------------------------------------------------

    /// When there is something to do again
    pub fn next(&self) -> Option<Instant> {
        let people = self.people.values();
        let times = people.flat_map(|p| [p.measure_at, p.flash.as_ref().map(|f| f.until)]);
        times.flatten().min()
    }

    pub fn wait(&mut self, now: Instant) {
        let seats: Vec<String> = self.people.keys().cloned().collect();
        for seat in seats {
            let person = self.person(&seat);
            if person.flash.take_if(|f| f.until <= now).is_some() && person.composing.is_none() {
                person.forget_place();
            }
            if person.measure_at.is_some_and(|at| at <= now) {
                self.measure(&seat);
            }
        }
    }
}
