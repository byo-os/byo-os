//! Shows what was copied before, and changes what is kept of it. `byo-clipboard` has it, see
//! `services/clipboard/CLIPBOARD_HISTORY.md`.

mod draw;
mod preferences;

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::{Command, Prop, memory};
use byo_clipboard::look::{Content, PICTURE};
use byo_clipboard::row::{Kind, Row};
use byo_clipboard::settings::{self, Settings};
use byo_kit::alert::Answer;
use byo_kit::device;
use byo_kit::icons;
use byo_kit::keys::KeyStyle;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings as Preferences};
use byo_kit::{context, share};

const APP: &str = "org.byo.Clipboard";

/// Small pictures aren't larger than that.
const MOST: u64 = 16 * 1024 * 1024;

/// How long ago something was changes.
const MINUTE: Duration = Duration::from_secs(60);

enum Asked {
    Entries,
    Entry(u64),
    /// All of it, to share it, and who does that
    Whole(Row, String),
}

/// What to share of something that was copied, once all of it is there
fn whole(row: &Row, props: &[Prop]) -> Option<Vec<Prop>> {
    let path = get(props, "path")?;
    if row.kind == Kind::Picture {
        let kind = get(props, "type").unwrap_or("image/png");
        // The file has no name of its own.
        let end = kind.trim_start_matches("image/").split(['+', ';']).next();
        let end = end.unwrap_or("png").replace("jpeg", "jpg");
        let name = val("name", format!("Image.{end}"));
        return Some(vec![val("paths", path), name, val("type", kind)]);
    }
    let text = String::from_utf8(memory::read(path, MOST).ok()?).ok()?;
    let name = match row.kind {
        Kind::Files => "paths",
        Kind::Link => "url",
        _ => "text",
    };
    Some(vec![val(name, text.trim_end_matches('\n'))])
}

/// What the service says about itself
#[derive(Clone, PartialEq)]
struct Service {
    id: String,
    version: String,
}

struct App {
    out: SharedOut,
    is_open: bool,
    width: f64,
    /// Of what is next to the list, once that is known
    rest: f64,
    service: Option<Service>,
    preferences: Preferences,
    /// What they mean, and whether it is paused
    settings: Settings,
    style: KeyStyle,
    text: String,
    kind: Option<Kind>,
    rows: Vec<Row>,
    /// They have arrived once.
    is_known: bool,
    chosen: Option<u64>,
    /// What is in that, once it is known
    content: Option<(u64, Content)>,
    picture: Option<(u64, Image)>,
    range: (usize, usize),
    /// It asks whether to forget everything.
    is_asking: bool,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// In seconds since 1970
    clock: i64,
    drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
struct Drawn {
    bar: Parts,
    side: Parts,
    items: Parts,
    stage: Parts,
    menus: Parts,
}

fn clock() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |t| t.as_secs() as i64)
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["clipboard-history", "key-bindings"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            // Someone presses a button for this one, it isn't in the window with the others.
            let paused = [
                val("domain", settings::DOMAIN),
                val("key", "paused"),
                val("default", "false"),
            ];
            em.upsert("setting", "paused", &paused)
        });
        let preferences = Preferences::new(settings::DOMAIN, APP, "Clipboard", &preferences::CARDS);
        preferences.start(&out);
        Self {
            out,
            is_open: false,
            width: 0.0,
            rest: 0.0,
            service: None,
            preferences,
            settings: Settings::default(),
            style: KeyStyle::default(),
            text: String::new(),
            kind: None,
            rows: Vec::new(),
            is_known: false,
            chosen: None,
            content: None,
            picture: None,
            range: (0, 0),
            is_asking: false,
            asked: HashMap::new(),
            next: 0,
            clock: clock(),
            drawn: Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    fn close(&mut self) {
        self.is_open = false;
        self.preferences.close(&self.out);
        self.show_picture(None);
        self.page(|page| {
            page.remove("menu", "bar");
            if self.is_asking {
                page.remove("alert", "sure");
            }
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn row(&self) -> Option<&Row> {
        self.rows.iter().find(|r| Some(r.id) == self.chosen)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    // -- The service ----------------------------------------------------------

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some(service) = &self.service else {
            return;
        };
        self.next += 1;
        self.asked.insert(self.next, asked);
        self.out
            .batch(|em| em.request(kind, self.next, &service.id, props));
    }

    fn tell(&self, kind: &str, props: &[Prop]) {
        if let Some(service) = &self.service {
            self.page(|page| page.message(kind, &service.id, props));
        }
    }

    fn load(&mut self) {
        let mut props = Vec::new();
        if !self.text.trim().is_empty() {
            props.push(val("text", &*self.text));
        }
        props.extend(self.kind.map(|k| val("kind", k.name())));
        self.ask("entries", &props, Asked::Entries);
    }

    fn load_entry(&mut self) {
        if let Some(id) = self.chosen {
            self.ask("entry", &[val("id", id.to_string())], Asked::Entry(id));
        }
    }

    fn choose(&mut self, id: Option<u64>) {
        if self.chosen != id {
            self.chosen = id;
            self.content = None;
            self.show_picture(None);
            self.load_entry();
        }
        self.draw();
    }

    /// Have this one instead of the last.
    fn show_picture(&mut self, new: Option<(u64, icons::Picture)>) {
        let mut out = self.out.lock();
        let new = new.map(|(id, picture)| (id, out.upload(&picture)));
        if let Some((_, old)) = std::mem::replace(&mut self.picture, new) {
            out.forget(old);
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let is_wrong = has(props, "error");
        match asked {
            Asked::Entries if is_wrong => {
                self.rows.clear();
            }
            Asked::Entries => {
                let at = self.rows.iter().position(|r| Some(r.id) == self.chosen);
                self.rows = Row::read_all(props);
                self.is_known = true;
                if self.row().is_none() {
                    // The one that is there now, if something was chosen that is gone
                    let last = self.rows.len().saturating_sub(1);
                    let next = at.and_then(|at| self.rows.get(at.min(last)));
                    let next = next.map(|r| r.id).filter(|_| !self.is_narrow());
                    return self.choose(next);
                }
                // A picture can have got its size.
                self.load_entry();
            }
            Asked::Entry(id) if Some(id) == self.chosen && !is_wrong => {
                let side = |name| number(props, name).unwrap_or(0.0) as u32;
                let content = Content {
                    text: get(props, "text").unwrap_or_default().to_owned(),
                    is_cut: has(props, "cut"),
                    width: side("width"),
                    height: side("height"),
                };
                self.content = Some((id, content));
                if self.picture.as_ref().is_none_or(|(i, _)| *i != id) {
                    let data = match (get(props, "picture"), get(props, "picture-path")) {
                        (Some(data), _) => BASE64.decode(data).ok(),
                        (_, Some(path)) => memory::read(path, MOST).ok(),
                        _ => None,
                    };
                    let picture = data.and_then(|d| icons::decode(&d, PICTURE));
                    self.show_picture(picture.map(|p| (id, p)));
                }
            }
            Asked::Entry(_) => {}
            Asked::Whole(row, seat) => {
                if let Some(what) = whole(&row, props).filter(|_| self.is_open) {
                    self.page(|page| share::ask("share", "w", what, &seat, page));
                }
            }
        }
        self.draw();
    }

    // -- What people do -------------------------------------------------------

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let row = self.row().cloned();
        let about = |row: &Row| vec![val("id", row.id.to_string())];
        match (name, row) {
            ("copy" | "copy-plain", Some(row)) => {
                let mut props = about(&row);
                props.push(val("seat", seat));
                props.extend((name == "copy-plain").then(|| flag("plain")));
                self.tell("copy", &props);
            }
            ("pin", Some(row)) => {
                let mut props = about(&row);
                props.extend(row.is_pinned.then(|| flag("off")));
                self.tell("pin", &props);
            }
            ("share", Some(row)) => {
                let mut props = about(&row);
                props.push(flag("whole"));
                self.ask("entry", &props, Asked::Whole(row, seat.to_owned()));
            }
            ("remove", Some(row)) => self.tell("remove", &about(&row)),
            ("clear", _) => self.tell("clear", &[]),
            ("clear-all", _) => self.ask_to_clear(),
            ("pause", _) => {
                let value = if self.settings.is_paused {
                    "false"
                } else {
                    "true"
                };
                self.page(|page| page.message("set", "paused", &[val("value", value)]));
                self.settings.set("paused", value);
                self.draw();
            }
            ("settings", _) => self.preferences.show(seat, &self.out),
            ("find", _) => self.page(|page| page.focus("find", seat)),
            ("toolbar", _) => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", props.as_slice()));
            }
            ("back", _) => self.choose(None),
            ("close", _) => self.close(),
            _ => return false,
        }
        true
    }

    fn ask_to_clear(&mut self) {
        self.close_question();
        self.is_asking = true;
        self.page(draw::question);
    }

    fn close_question(&mut self) {
        if std::mem::take(&mut self.is_asking) {
            self.page(|page| page.remove("alert", "sure"));
        }
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        let is_in_field = get(props, "target").is_some_and(|t| t != "body" && t != "list");
        if let Some((name, ..)) = found {
            // These are for the text there.
            let is_text = is_in_field && ["copy", "remove"].contains(name);
            return !is_text && self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.choose(None),
            "Delete" | "Backspace" if !is_in_field => return self.act("remove", seat),
            "ArrowDown" if is_in_field => self.page(|page| page.focus("list", seat)),
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0) as usize;
        match self.preferences.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.settings.set(key, self.preferences.get(key));
                self.draw();
                return true;
            }
        }
        match (id, kind) {
            (_, "ping") => {}
            ("paused", "change") => {
                self.settings.set("paused", value);
                self.draw();
            }
            ("main", "activate" | "open") => self.open(),
            ("main", "action") => {
                self.open();
                self.act("settings", seat);
            }
            ("main", _) => return false,
            ("w", "close") => self.close(),
            ("w", "configure") => {
                device::configured("w", props);
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
            }
            // The keyboard would cover half of them there.
            ("w", "activate") if device::is_phone("w") => {}
            ("w", "activate") => self.page(|page| page.focus("find", seat)),
            ("sure", "press") => {
                if Answer::of(props).button == "clear" {
                    self.tell("clear", &[flag("all")]);
                }
                self.close_question();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("right", "resize") => {
                self.rest = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("find", "input") => {
                value.clone_into(&mut self.text);
                self.load();
            }
            ("kind", "change") => {
                self.kind = Kind::from_name(value);
                self.load();
                self.draw();
            }
            ("list", "range") => {
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("list", "select") => {
                let index = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                let id = index.and_then(|i| Some(self.rows.get(i)?.id));
                self.choose(id);
            }
            ("list", "open") => return self.act("copy", seat),
            ("list-box", "pointerdown") => {
                let Some(row) = self.row().filter(|_| context::is_wanted(props, "item-")) else {
                    return false;
                };
                let items = [
                    ("copy", "Copy", true),
                    ("share", share::LABEL, true),
                    ("-", "", true),
                    ("pin", if row.is_pinned { "Unpin" } else { "Pin" }, true),
                    ("remove", "Delete", true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                _ => return false,
            },
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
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
                return !(kind.as_str() == "quit" && id == "main") && self.is_open;
            }
            Command::Upsert { kind, id, props } if kind == "clipboard-history" => {
                let service = Service {
                    id: id.to_string(),
                    version: get(&props, "version").unwrap_or_default().to_owned(),
                };
                if self.service.as_ref() != Some(&service) {
                    self.service = Some(service);
                    self.load();
                }
            }
            Command::Destroy { kind, .. } if kind == "clipboard-history" => {
                self.service = None;
                self.is_known = false;
                self.rows.clear();
                self.choose(None);
            }
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" =>
            {
                self.style = KeyStyle::from_props(&props);
                self.draw();
            }
            _ => {}
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.open();
    if std::env::args().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    loop {
        match inputs.recv_timeout(MINUTE) {
            Ok(commands) => {
                app.clock = clock();
                if !commands.into_iter().all(|c| app.command(c)) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                app.clock = clock();
                app.draw();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
