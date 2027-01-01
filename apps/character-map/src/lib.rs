//! Emoji, symbols and all other characters, and what there is to know about them.
//!
//! `byo-characters` has them, and draws the grid, see `CHARACTERS.md`. This is only what is around it.

mod draw;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::device;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_kit::{routes, share};

const APP: &str = "org.byo.CharacterMap";

/// What comes in front of a code in a URL, for others who want to show one here
const SCHEME: &str = "character:";

/// The category that there is at first
const FIRST: &str = "emoji-smileys";

/// How large the cells can be
const SIZES: [u32; 6] = [36, 44, 52, 64, 80, 104];

#[derive(Debug, Clone, PartialEq)]
struct Category {
    id: String,
    label: String,
    group: String,
    glyph: String,
}

/// One in the list at the side
#[derive(Debug, Clone, PartialEq)]
enum Row {
    /// A group, and whether what is in it is shown
    Heading(String, bool),
    /// Its number in `categories`
    One(usize),
}

/// What was asked for
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Categories,
    Details,
}

struct Map {
    out: SharedOut,
    is_open: bool,
    width: f64,
    /// The object that knows everything, once it is there
    service: Option<String>,
    categories: Vec<Category>,
    /// The groups of them that are open
    groups: HashSet<String>,
    category: String,
    /// What it is called, and how many there are in it
    name: String,
    count: usize,
    /// What is searched for
    text: String,
    /// How often the grid was told to show something else, and hasn't answered yet
    waiting: usize,
    /// The code of what is chosen, and what there is to know about it
    chosen: Option<String>,
    details: Option<Vec<Prop>>,
    /// What was copied of it
    copied: Option<String>,
    /// Something to go to as soon as that is possible
    wanted: Option<String>,
    has_info: bool,
    /// Whether that is wanted as a sheet, on a phone, and whether it is there
    has_sheet: bool,
    is_in_sheet: bool,
    /// If there is no space for both, whether it is the list that is shown
    has_side: bool,
    size: usize,
    /// Which rows the list wants
    range: (usize, usize),
    asked: HashMap<u64, Asked>,
    next: u64,
    bar: Parts,
    side: Parts,
    info: Parts,
    titles: Parts,
}

/// The code in a URL
fn code_of(url: &str) -> Option<String> {
    let code = url.strip_prefix(SCHEME)?;
    let is_code = |c: char| c.is_ascii_hexdigit() || c == '-';
    (!code.is_empty() && code.chars().all(is_code)).then(|| code.to_owned())
}

impl Map {
    fn new(out: SharedOut) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("characters")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            is_open: false,
            width: 0.0,
            service: None,
            categories: Vec::new(),
            groups: ["Emoji", "Symbols"].map(str::to_owned).into(),
            category: FIRST.to_owned(),
            name: String::new(),
            count: 0,
            text: String::new(),
            waiting: 0,
            chosen: None,
            details: None,
            copied: None,
            wanted: None,
            has_info: true,
            has_sheet: false,
            is_in_sheet: false,
            has_side: false,
            size: 2,
            range: (0, 60),
            asked: HashMap::new(),
            next: 0,
            bar: Parts::default(),
            side: Parts::default(),
            info: Parts::default(),
            titles: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(|page| draw::window(self, page));
        self.draw();
    }

    fn close(&mut self) {
        self.is_open = false;
        self.has_sheet = false;
        let had_sheet = std::mem::take(&mut self.is_in_sheet);
        self.page(|page| {
            if had_sheet {
                page.remove("app-window", "details");
            }
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        for parts in [
            &mut self.bar,
            &mut self.side,
            &mut self.info,
            &mut self.titles,
        ] {
            parts.clear();
        }
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut group = "";
        for (i, category) in self.categories.iter().enumerate() {
            let is_open = category.group.is_empty() || self.groups.contains(&category.group);
            if category.group != group {
                group = &category.group;
                rows.push(Row::Heading(category.group.clone(), is_open));
            }
            if is_open {
                rows.push(Row::One(i));
            }
        }
        rows
    }

    /// Where the category is in the list, unless its group is closed
    fn row(&self) -> Option<usize> {
        let at = self.categories.iter().position(|c| c.id == self.category)?;
        self.rows().iter().position(|r| *r == Row::One(at))
    }

    // -- The service ----------------------------------------------------------

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some(service) = &self.service else {
            return;
        };
        self.next += 1;
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, service, props));
        // Only the last answer counts.
        self.asked.retain(|_, a| *a != asked);
        self.asked.insert(seq, asked);
    }

    fn tell(&self, kind: &str, props: &[Prop]) {
        if let Some(service) = &self.service {
            self.page(|page| page.message(kind, service, props));
        }
    }

    /// Ask again what there is to know, as some of it can change.
    fn load(&mut self) {
        if let Some(code) = self.chosen.clone() {
            self.ask("character", &[val("code", code)], Asked::Details);
        }
    }

    fn found_service(&mut self, id: &str) {
        self.service = Some(id.to_owned());
        self.ask("categories", &[], Asked::Categories);
        self.load();
        if let Some(code) = self.wanted.take() {
            self.reveal(&code);
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        if has(props, "error") {
            return;
        }
        match asked {
            Asked::Categories => {
                let lines = |name| get(props, name).unwrap_or_default().split('\n');
                let rest = lines("groups").zip(lines("glyphs"));
                let all = lines("ids").zip(lines("labels")).zip(rest);
                let all = all.map(|((id, label), (group, glyph))| Category {
                    id: id.to_owned(),
                    label: label.to_owned(),
                    group: group.to_owned(),
                    glyph: glyph.to_owned(),
                });
                self.categories = all.collect();
            }
            Asked::Details => self.details = Some(props.to_vec()),
        }
        self.draw();
    }

    fn reveal(&mut self, code: &str) {
        match self.service {
            Some(_) => self.page(|page| page.message("reveal", "chars", &[val("code", code)])),
            None => self.wanted = Some(code.to_owned()),
        }
    }

    fn navigate(&mut self) {
        self.waiting += 1;
        let props = [val("category", &*self.category), val("text", &*self.text)];
        self.page(|page| page.message("navigate", "chars", &props));
    }

    /// Everything in another language, also what the service says
    fn translate(&mut self) {
        if self.is_open {
            let title = [val("title", tr!("Character Map"))];
            self.page(|page| page.patch("app-window", "w", &title));
        }
        self.ask("categories", &[], Asked::Categories);
        self.load();
        self.draw();
    }

    /// Show what something else than the grid has chosen.
    fn choose(&mut self, code: &str) {
        if self.chosen.as_deref() != Some(code) {
            self.copied = None;
        }
        self.chosen = Some(code.to_owned());
        self.load();
    }

    /// Something about what is chosen
    fn detail(&self, name: &str) -> Option<&str> {
        let details = self.details.as_ref()?;
        get(details, name).filter(|v| !v.is_empty())
    }

    // -- What people do ---------------------------------------------------------

    /// The field takes what we say for old, unless it hears back everything that is typed.
    fn set_field(&self, text: &str) {
        self.page(|page| page.patch("text-field", "find", &[val("value", text)]));
    }

    /// It is about something else now.
    fn clear_find(&mut self) {
        if !self.text.is_empty() {
            self.text.clear();
            self.set_field("");
        }
    }

    fn toggle(&mut self, group: &str) {
        if !self.groups.remove(group) {
            self.groups.insert(group.to_owned());
        }
        self.draw();
        // It has another place in the list now.
        let row = self.row().map_or(String::new(), |r| r.to_string());
        self.page(|page| page.message("select", "cats", &[val("selected", row)]));
    }

    fn copy(&mut self, name: &str, seat: &str) -> bool {
        let (Some(text), Some(of)) = (self.detail(name), self.detail("text")) else {
            return false;
        };
        let props = [val("text", text), val("of", of), val("seat", seat)];
        self.tell("copy", &props);
        self.copied = Some(name.to_owned());
        self.draw();
        true
    }

    /// Something from the menu, the toolbar or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "share" => {
                let Some(text) = self.detail("text") else {
                    return false;
                };
                let mut what = vec![val("text", text)];
                what.extend(self.detail("name").map(|name| val("title", name)));
                self.page(|page| share::ask("share", "w", what, seat, page));
            }
            "copy" => return self.copy("text", seat),
            "copy-code" => return self.copy("points", seat),
            "copy-html" => return self.copy("html", seat),
            "copy-name" => return self.copy("name", seat),
            "favor" => {
                let Some(text) = self.detail("text") else {
                    return false;
                };
                let mut props = vec![val("text", text)];
                if self.is_favorite() {
                    props.push(flag("off"));
                }
                self.tell("favor", &props);
            }
            "block" => {
                // It is about to be seen in the grid.
                self.has_sheet = false;
                let place = self
                    .detail("group-category")
                    .or(self.detail("block-category"));
                let Some(place) = place.map(str::to_owned) else {
                    return false;
                };
                self.clear_find();
                self.category = place;
                match self.chosen.clone() {
                    Some(code) => {
                        self.navigate();
                        self.reveal(&code);
                    }
                    None => self.navigate(),
                }
            }
            "find" => self.page(|page| page.focus("find", seat)),
            "larger" | "smaller" | "usual" => {
                let last = SIZES.len() - 1;
                self.size = match name {
                    "larger" => (self.size + 1).min(last),
                    "smaller" => self.size.saturating_sub(1),
                    _ => 2,
                };
                let size = [val("size", SIZES[self.size].to_string())];
                self.page(|page| page.patch("character-view", "chars", &size));
                self.draw();
            }
            "info" if device::is_phone("w") => {
                self.has_sheet = !self.has_sheet && self.chosen.is_some();
                self.draw();
            }
            "info" => {
                self.has_info = !self.has_info;
                self.draw();
            }
            "side" => {
                self.has_side = !self.has_side;
                self.draw();
            }
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &seat));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn is_favorite(&self) -> bool {
        self.details.as_ref().is_some_and(|d| has(d, "favorite"))
    }

    fn route(&self) -> String {
        routes::of([&self.category])
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let id = match routes::parts(route).as_deref() {
            Some([]) => FIRST.to_owned(),
            Some([id]) if self.categories.iter().any(|c| c.id == *id) => id.clone(),
            _ => return false,
        };
        self.show(id);
        true
    }

    /// Someone has chosen a category at the side.
    fn go(&mut self, row: Option<usize>) {
        let Some(Row::One(at)) = row.and_then(|r| self.rows().get(r).cloned()) else {
            // A heading is only on the way for the keys.
            return;
        };
        self.show(self.categories[at].id.clone());
    }

    fn show(&mut self, category: String) {
        self.clear_find();
        self.category = category;
        self.has_side = false;
        self.navigate();
        self.draw();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let at = |name| Some(number(props, name)? as usize);
        match (id, kind) {
            ("main", "open") => {
                self.open();
                if let Some(code) = get(props, "url").and_then(code_of) {
                    self.reveal(&code);
                }
            }
            ("main", "activate") => self.open(),
            ("w", "close") => self.close(),
            ("w" | "details", "configure") => {
                if id == "w" && device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize(id, props));
            }
            ("details", "close") => {
                self.has_sheet = false;
                self.draw();
            }
            ("details-body", "keydown") => {
                if get(props, "key") != Some("Escape") {
                    return self.key(props, seat);
                }
                self.has_sheet = false;
                self.draw();
            }
            // The keyboard would cover half of them there.
            ("w", "activate") if device::is_phone("w") => {}
            ("w", "activate") => self.page(|page| page.focus("find", seat)),
            ("split", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("split", "back") => {
                self.has_side = true;
                self.draw();
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") if self.has_side && get(props, "key") == Some("Escape") => {
                self.has_side = false;
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("find-box", "keydown") => match get(props, "key") {
                Some("ArrowDown" | "Enter") => self.page(|page| page.focus("chars", seat)),
                Some("Escape") if !self.text.is_empty() => {
                    self.clear_find();
                    self.navigate();
                }
                _ => return false,
            },
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                self.set_field(text);
                if text != self.text {
                    text.clone_into(&mut self.text);
                    self.has_side = false;
                    self.navigate();
                }
            }
            ("cats", "range") => {
                self.range = (
                    at("first").unwrap_or(0),
                    at("last").map_or(0, |l| l.saturating_add(1)),
                );
                self.draw();
            }
            ("cats", "select") => {
                let row = get(props, "selected").and_then(|s| s.parse().ok());
                self.go(row);
            }
            ("cats", "open") => {
                let row = at("index").and_then(|i| self.rows().get(i).cloned());
                match row {
                    Some(Row::Heading(group, _)) => self.toggle(&group),
                    _ => self.go(at("index")),
                }
            }
            ("chars", "navigate") => self.went(props),
            ("chars", "select") => {
                if let Some(code) = get(props, "code") {
                    self.choose(code);
                }
            }
            // A tap
            ("chars", "open") if device::is_phone("w") => {
                if let Some(code) = get(props, "code") {
                    self.choose(code);
                }
                self.has_sheet = true;
                self.draw();
            }
            ("chars", "open") => return self.act("copy", seat),
            // From its menu
            ("chars", "share") => {
                if let Some(text) = get(props, "text") {
                    let what = vec![val("text", text)];
                    self.page(|page| share::ask("share", "w", what, seat, page));
                }
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            _ => return self.press(kind, id, seat),
        }
        true
    }

    /// The grid shows something else.
    fn went(&mut self, props: &[Prop]) {
        let of = |name| get(props, name).unwrap_or_default();
        self.count = of("count").parse().unwrap_or(0);
        of("name").clone_into(&mut self.name);
        if self.category != of("category") {
            of("category").clone_into(&mut self.category);
            let category = self.categories.iter().find(|c| c.id == self.category);
            if let Some(group) = category.map(|c| c.group.clone()) {
                self.groups.insert(group);
            }
        }
        if self.waiting == 0 && !has(props, "found") {
            // It went by itself to a character that isn't in what was found.
            self.clear_find();
        }
        self.waiting = self.waiting.saturating_sub(1);
        self.draw();
        if let Some(row) = self.row() {
            self.page(|page| page.message("reveal", "cats", &[val("index", row.to_string())]));
        }
    }

    fn press(&mut self, kind: &str, id: &str, seat: &str) -> bool {
        match (id.split_once('-'), kind) {
            (Some(("do" | "menu", name)), "press" | "activate") => return self.act(name, seat),
            (Some(("copy", name)), "press") => return self.copy(name, seat),
            (Some(("tone", code)), "press") => self.choose(code),
            (Some(("rel", code)), "press") => self.reveal(code),
            (Some(("head", group)), "change") => self.toggle(group),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        match found {
            Some(name) => self.act(name, seat),
            None => false,
        }
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                // What this does for a window that is gone, or whether it still runs
                let is_handled = is_handled || kind.as_str() == "ping";
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return !(kind.as_str() == "quit" && id == "main") && self.is_open;
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Upsert { kind, id, .. } if kind == "characters" => {
                let is_again = self.service.is_some();
                self.found_service(&id);
                if is_again {
                    // It has started again, and only knows what it was told at first.
                    self.waiting = 0;
                    self.navigate();
                }
            }
            Command::Patch { kind, .. } if kind == "characters" => self.load(),
            _ => {}
        }
        true
    }
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut map = Map::new(SharedOut::new(io.output));
    map.wanted = args.first().and_then(|code| code_of(code));
    map.open();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)))
    });
    for commands in inputs {
        if byo_kit::formats::is_new(&commands) {
            map.translate();
        }
        if !commands.into_iter().all(|c| map.update(c)) {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;
