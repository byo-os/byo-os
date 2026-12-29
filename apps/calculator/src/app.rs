//! A calculator: a simple one, a scientific one, and one for programmers.
//!
//! What is calculated, and how, is in modules that know nothing of windows. This is about what is
//! pressed, typed, copied and pasted.

use crate::{calculator, decimal, format, functions, word};
#[path = "draw.rs"]
mod draw;
#[path = "saved.rs"]
mod saved;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;

use byo::mime::TEXT;
use byo::{Command, Prop};
use byo_kit::copied::Copied;
use byo_kit::device;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::{context, share};
use calculator::{Calculator, Mode};
use decimal::Decimal;
use format::Style;
use functions::Angle;
use word::{Base, Word};

const APP: &str = "org.byo.Calculator";

/// More than this isn't a calculation that someone wants to paste.
const LARGEST_PASTE: u64 = 64 * 1024;

struct App {
    embedded: bool,
    out: SharedOut,
    calculator: Calculator,
    /// Where to keep things, if they are kept
    #[cfg(feature = "desktop")]
    path: Option<PathBuf>,
    /// What is there already
    stored: String,
    /// What a successor would get after a crash
    draft: String,

    size: (f64, f64),
    /// The window has the size that it wants, and doesn't fill the screen or a part of it.
    is_floating: bool,
    has_tape: bool,
    /// The keys of the keyboard that are down, and the names of ours that they press
    held: BTreeMap<String, String>,
    /// Something to say until the next key
    note: Option<&'static str>,

    /// The entry of the tape that someone has chosen
    chosen: Option<u64>,
    /// Those that the list wants
    range: (usize, usize),

    /// What was copied here last
    copied: Copied,
    /// What others have copied, for each seat
    clips: HashMap<String, String>,
    requests: u64,
    asked: Option<u64>,
    client: String,

    bar: Parts,
    display: Parts,
    panel: Parts,
    pad: Parts,
    /// The mode that its keys are for, and whether there was another before
    pad_mode: Option<Mode>,
    has_switched: bool,
    side_look: String,
    /// Those of the number, and of what is around the keys
    fit_look: [String; 3],
    tape_state: (usize, Option<usize>),
    items: Parts,
    tape_buttons: Parts,
    menus: Parts,
}

impl App {
    #[cfg(any(test, feature = "desktop"))]
    fn new(out: SharedOut, style: Style, path: Option<PathBuf>, client: String) -> Self {
        let stored = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        Self::from_saved(out, style, path, client, stored)
    }

    fn from_saved(
        out: SharedOut,
        style: Style,
        path: Option<PathBuf>,
        client: String,
        stored: String,
    ) -> Self {
        #[cfg(not(feature = "desktop"))]
        let _ = path;
        let mut calculator = Calculator::new(style);
        let has_tape = saved::read(&stored, &mut calculator);
        out.batch(|em| {
            em.observe("clipboard")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let mut app = Self {
            embedded: false,
            out,
            calculator,
            #[cfg(feature = "desktop")]
            path,
            stored,
            draft: String::new(),
            size: (0.0, 0.0),
            is_floating: true,
            has_tape,
            held: BTreeMap::new(),
            note: None,
            chosen: None,
            range: (0, 0),
            copied: Copied::default(),
            clips: HashMap::new(),
            requests: 0,
            asked: None,
            client,
            bar: Parts::default(),
            display: Parts::default(),
            panel: Parts::default(),
            pad: Parts::default(),
            pad_mode: None,
            has_switched: false,
            side_look: "hidden".into(),
            fit_look: draw::USUAL.map(str::to_owned),
            tape_state: (0, None),
            items: Parts::default(),
            tape_buttons: Parts::default(),
            menus: Parts::default(),
        };
        app.size = app.wanted();
        app.page(|page| draw::window(&app, page));
        app.draw();
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        let draft = self.calculator.draft();
        if draft != self.draft {
            match draft.is_empty() {
                true => page.remove("state", "draft"),
                false => page.put("state", "draft", &[val("text", &*draft)]),
            }
            self.draft = draft;
        }
        page.send(&self.out);
        #[cfg(feature = "desktop")]
        self.store();
    }

    #[cfg(feature = "desktop")]
    fn store(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let text = saved::write(&self.calculator, self.has_tape);
        if text == self.stored {
            return;
        }
        if let Err(e) = byo_kit::files::store(path, &text) {
            tracing::warn!("can't write to {}: {e}", path.display());
        }
        // If it didn't work, it wouldn't a moment later, either.
        self.stored = text;
    }

    // The window

    fn tape_width(&self) -> f64 {
        match self.has_tape && !device::is_phone("w") {
            true => draw::TAPE,
            false => 0.0,
        }
    }

    /// How large the window should be for the mode
    fn wanted(&self) -> (f64, f64) {
        let (width, height) = draw::size(self.calculator.mode);
        (width + self.tape_width(), height)
    }

    /// Without the tape
    fn main_width(&self) -> f64 {
        self.size.0 - self.tape_width()
    }

    fn size_props(&self) -> Vec<Prop> {
        vec![
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
        ]
    }

    fn resize(&mut self, size: (f64, f64)) {
        if self.is_floating {
            self.size = size;
        }
        let props = self.size_props();
        self.page(|page| page.patch("app-window", "w", &props));
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.calculator.mode == mode {
            return;
        }
        self.calculator.set_mode(mode);
        self.held.clear();
        self.resize(self.wanted());
    }

    fn toggle_tape(&mut self) {
        let old = self.tape_width();
        self.has_tape = !self.has_tape;
        let width = self.size.0 - old + self.tape_width();
        self.resize((width, self.size.1));
    }

    // The clipboard

    fn copy(&mut self, text: Option<String>, seat: &str) {
        let Some(text) = text else {
            return;
        };
        self.clips.remove(seat);
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    fn paste(&mut self, seat: &str) {
        if self.embedded {
            self.page(|page| page.put("paste-request", "paste", &[]));
            return;
        }
        if let Some(clip) = self.clips.get(seat) {
            self.requests += 1;
            let seq = self.requests;
            self.asked = Some(seq);
            self.out
                .batch(|em| em.request("paste", seq, clip, &[val("type", TEXT)]));
        } else if let Some(text) = self.copied.text().map(str::to_owned) {
            self.insert(&text);
        }
    }

    fn insert(&mut self, text: &str) {
        if !self.calculator.paste(text) {
            self.note = Some("Can’t paste this here");
        }
    }

    fn take_pasted(&mut self, props: &[Prop]) {
        let text = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => Ok(text.to_owned()),
            (_, Some(path)) => byo::memory::read(path, LARGEST_PASTE)
                .map(|data| String::from_utf8_lossy(&data).into_owned()),
            _ => Err(io::Error::other(get(props, "error").unwrap_or("no text"))),
        };
        #[cfg(feature = "desktop")]
        if let Err(e) = &text {
            tracing::warn!("can't paste that: {e}");
        }
        self.insert(&text.unwrap_or_default());
        self.draw();
    }

    /// Someone has copied something.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        self.clips.insert(seat, id.to_owned());
        // There is only one at a time.
        let mut page = Page::new(());
        self.copied.drop(&mut page);
        page.send(&self.out);
    }

    fn chosen_value(&self) -> Option<(Decimal, String)> {
        let mut entries = self.calculator.history.iter();
        let entry = entries.find(|e| Some(e.id) == self.chosen)?;
        let style = self.calculator.style;
        let text = style.copied(&entry.value, self.calculator.look().most);
        Some((entry.value.clone(), text))
    }

    /// Something from the menu, the toolbar or a shortcut. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if let Some(mode) = Mode::by_name(name) {
            self.set_mode(mode);
            return true;
        }
        let is_programmer = self.calculator.mode == Mode::Programmer;
        if let Some(base) = Base::by_name(name) {
            if is_programmer {
                self.calculator.set_base(base);
            }
            return true;
        }
        match name {
            "share" | "share-result" => {
                let text = match name {
                    "share" => self.calculator.copied_all(),
                    _ => self.chosen_value().map(|(_, text)| text),
                };
                if let Some(text) = text {
                    let what = vec![val("text", text)];
                    self.page(|page| share::ask("share", "w", what, seat, page));
                }
            }
            "copy" => {
                let text = self.calculator.copied();
                self.copy(text, seat);
            }
            "copy-all" => {
                let text = self.calculator.copied_all();
                self.copy(text, seat);
            }
            "copy-result" => {
                let text = self.chosen_value().map(|(_, text)| text);
                self.copy(text, seat);
            }
            "paste" => self.paste(seat),
            "use-result" => {
                if let Some((value, _)) = self.chosen_value() {
                    self.calculator.insert(&value);
                }
                if device::is_phone("w") {
                    // Back to the keys
                    self.has_tape = false;
                }
                self.page(|page| page.focus("body", seat));
            }
            "clear-tape" => {
                self.calculator.history.clear();
                self.chosen = None;
            }
            "tape" => self.toggle_tape(),
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar", &seat));
            }
            "degrees" => self.calculator.angle = Angle::Degrees,
            "radians" => self.calculator.angle = Angle::Radians,
            "signed" if is_programmer => {
                let word = self.calculator.word;
                self.set_signed(!word.is_signed);
            }
            "signed" => {}
            "memory-clear" | "memory-recall" | "memory-add" | "memory-subtract" => {
                return self.calculator.press(name);
            }
            _ => return false,
        }
        true
    }

    fn set_signed(&mut self, is_signed: bool) {
        let word = self.calculator.word;
        self.calculator.set_word(Word { is_signed, ..word });
    }

    fn close(&self) -> bool {
        if self.embedded {
            self.page(|page| page.remove("app-window", "w"));
            true
        } else {
            std::process::exit(0)
        }
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        match found {
            Some("close") => return self.close(),
            Some(name) => return self.act(name, seat),
            None => {}
        }
        if has(props, "mod-ctrl") || has(props, "mod-meta") {
            return false;
        }
        let key = get(props, "key").unwrap_or_default();
        // On a Mac, characters such as π are typed with Option.
        if has(props, "mod-alt") && key.is_ascii() {
            return false;
        }
        let Some(name) = self.calculator.key_for(key) else {
            return self.calculator.type_letter(key);
        };
        self.calculator.press(&name);
        let code = get(props, "code").unwrap_or(key);
        self.held.insert(code.to_owned(), name);
        true
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            // It has crashed, and this was typed before.
            Command::Upsert { kind, id, props } if kind == "state" => {
                if id == "draft"
                    && let Some(text) = get(&props, "text")
                {
                    self.calculator.restore(text);
                    self.draw();
                }
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.clipboard(&id, &props);
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clips.retain(|_, clip| *clip != *id);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } if self.asked == Some(seq) => {
                self.asked = None;
                self.take_pasted(&props);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                let is_end = matches!(
                    (kind.as_str(), id.as_ref()),
                    ("quit", "main") | ("close", "w")
                );
                return !is_end;
            }
            _ => {}
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let (part, rest) = id.split_once('-').unwrap_or((id, ""));
        if matches!(kind, "press" | "keydown" | "activate" | "pointerdown") {
            self.note = None;
        }
        let is_handled = match (part, kind) {
            ("main", "action") => {
                let mode = get(props, "name").and_then(Mode::by_name);
                if let Some(mode) = mode {
                    self.set_mode(mode);
                }
                mode.is_some()
            }
            ("main", "quit") => return true,
            // Its window comes to the front by itself.
            ("main", _) => return false,
            ("key", "press") => {
                self.page(|page| page.focus("body", seat));
                self.calculator.press(rest)
            }
            ("do", "press") => self.act(rest, seat),
            ("menu", "activate") => match rest {
                "close" => self.close(),
                _ => self.act(rest, seat),
            },
            ("body", "paste") => {
                if let Some(text) = get(props, "text").filter(|t| t.len() <= LARGEST_PASTE as usize)
                {
                    self.insert(text);
                }
                self.page(|page| page.remove("paste-request", "paste"));
                true
            }
            ("body", "keydown") => self.key(props, seat),
            ("body", "keyup") => {
                let key = get(props, "key").unwrap_or_default();
                let code = get(props, "code").unwrap_or(key);
                self.held.remove(code).is_some()
            }
            ("body", "blur") => {
                self.held.clear();
                true
            }
            ("mode", "change") => {
                if let Some(mode) = get(props, "value").and_then(Mode::by_name) {
                    self.set_mode(mode);
                }
                self.page(|page| page.focus("body", seat));
                true
            }
            ("word", "change") => {
                let bits = get(props, "value").and_then(|v| v.parse().ok());
                if let Some(bits) = bits.filter(|b| [8, 16, 32, 64].contains(b)) {
                    let word = self.calculator.word;
                    self.calculator.set_word(Word { bits, ..word });
                }
                self.page(|page| page.focus("body", seat));
                true
            }
            ("sign", "change") => {
                self.set_signed(get(props, "checked") == Some("true"));
                true
            }
            ("base" | "bit", "pointerdown") if get(props, "button").unwrap_or("0") != "0" => {
                return false;
            }
            ("base", "pointerdown") => self.act(rest, seat),
            ("bit", "pointerdown") => {
                if let Ok(bit) = rest.parse() {
                    self.calculator.toggle_bit(bit);
                }
                true
            }
            ("pop", "activate") => self.act(rest, seat),
            ("popup", "close") => {
                self.page(|page| page.remove("popup", "popup"));
                true
            }
            ("share", "done" | "close") => {
                self.page(|page| page.remove("share", "share"));
                true
            }
            ("tape", "pointerdown") => {
                let target = get(props, "target").unwrap_or_default();
                let entry = target.rsplit("item-").next().unwrap_or_default();
                let entry = entry.split('-').next().and_then(|id| id.parse().ok());
                let has = |id: &u64| self.calculator.history.iter().any(|e| e.id == *id);
                let entry = entry.filter(has);
                if !context::is_wanted(props, "item-") || entry.is_none() {
                    return false;
                }
                self.chosen = entry;
                let items = [
                    ("use-result", "Use", true),
                    ("copy-result", "Copy", true),
                    ("share-result", share::LABEL, true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
                true
            }
            ("tape", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                true
            }
            ("tape", "select") => {
                let current = number(props, "current").map(|c| c as usize);
                let is_none = get(props, "selected").is_none_or(str::is_empty);
                let current = current.filter(|_| !is_none);
                let entry = current.and_then(|c| self.calculator.history.iter().rev().nth(c));
                self.chosen = entry.map(|e| e.id);
                // The list shows it already.
                self.tape_state.1 = current.filter(|_| self.chosen.is_some());
                true
            }
            ("tape", "open") => {
                let index = number(props, "index").unwrap_or(0.0) as usize;
                let entry = self.calculator.history.iter().rev().nth(index);
                self.chosen = entry.map(|e| e.id);
                self.act("use-result", seat)
            }
            ("w", "configure") => {
                self.is_floating = matches!(get(props, "mode"), None | Some("floating"));
                let is_other = device::configured("w", props);
                if is_other && device::is_phone("w") {
                    // The history would cover the keys at first.
                    self.has_tape = false;
                }
                // On a phone, it fills the screen, but is only told how large that is, as its size is fixed.
                let size_of = |name: &str| {
                    let most =
                        || number(props, &format!("max-{name}")).filter(|_| device::is_phone("w"));
                    number(props, name).or_else(most)
                };
                if let (Some(width), Some(height)) = (size_of("width"), size_of("height")) {
                    self.size = (width, height);
                    let size = [
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
                if is_other || device::is_phone("w") {
                    self.draw();
                }
                true
            }
            ("w", "activate") => {
                self.held.clear();
                self.page(|page| page.focus("body", seat));
                true
            }
            ("w", "close") => return true,
            _ => return false,
        };
        self.draw();
        is_handled
    }
}

#[cfg(feature = "desktop")]
pub fn run() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "calculator".into());
    let mut app = App::new(out, Style::of_system(), Some(saved::path()), client);
    byo_kit::input::read(|commands| {
        for command in commands {
            if !app.update(command) {
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// The same controller and page writer as the desktop executable, with
/// an in-process transport and app-scoped storage supplied by the host.
pub struct Embedded {
    app: App,
    drain: Box<dyn Fn() -> Vec<u8>>,
}

impl Default for Embedded {
    fn default() -> Self {
        Self::new(String::new(), Style::default())
    }
}

impl Embedded {
    pub fn new(saved: String, style: Style) -> Self {
        let (out, drain) = SharedOut::capture();
        let mut app = App::from_saved(out, style, None, "calculator".into(), saved);
        app.embedded = true;
        Self {
            app,
            drain: Box::new(drain),
        }
    }

    pub fn restore_draft(&mut self, draft: &str) {
        if !draft.is_empty() {
            self.app.update(Command::Upsert {
                kind: "state".into(),
                id: "draft".into(),
                props: vec![val("text", draft)],
            });
        }
    }

    pub fn start(&mut self) -> Vec<Command> {
        let mut commands = vec![];
        byo_runtime::Frames::default().feed(&(self.drain)(), |batch| {
            commands.extend(batch.expect("Calculator emitted invalid BYO"));
        });
        let text = saved::write(&self.app.calculator, self.app.has_tape);
        if text != self.app.stored {
            self.app.stored = text;
            commands.push(Command::Upsert {
                kind: "state".into(),
                id: "settings".into(),
                props: vec![val("text", &*self.app.stored)],
            });
        }
        for command in &mut commands {
            if let Command::Upsert { kind, id, props } = command
                && kind == "clipboard"
                && Some(id.as_ref()) == self.app.copied.id()
                && let Some(text) = self.app.copied.text()
            {
                props.push(val("text", text));
            }
        }
        commands
    }

    pub fn update(&mut self, event: Command) -> Vec<Command> {
        self.app.update(event);
        self.start()
    }
}
