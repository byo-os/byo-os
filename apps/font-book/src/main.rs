//! Shows fonts, and installs them.
//!
//! `byo-fonts` knows which there are and changes them, see `FONTS.md`. Files that aren't installed
//! are shown with `font` objects, see `TEXT.md`.

mod draw;
mod fonts;

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use byo::{Command, Prop};
use byo_kit::find::rank;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use fonts::{Details, Family, Glyph, Style, table_of};

const APP: &str = "org.byo.FontBook";

/// What is copied
const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

const SIZE: f64 = 64.0;
const SIZES: (f64, f64) = (8.0, 200.0);

/// How many files of a family are open at once, to show all of its styles
const MAX_FILES: usize = 40;

/// Which font is shown
#[derive(Debug, Clone, PartialEq)]
enum Chosen {
    Family(String),
    /// It may not be installed.
    File(String),
}

/// What was asked for. The numbers say which font it was about.
enum Asked {
    Fonts,
    Details(u64),
    Glyphs(u64),
    Installed,
    Changed,
}

struct Book {
    out: SharedOut,
    /// Until someone closes the window
    is_open: bool,
    width: f64,
    /// The object of the service, and the version of what it knows
    service: Option<(String, String)>,
    opener: Option<String>,
    families: Vec<Family>,
    /// Which list of the sidebar: a category, `in Cyrl` and so on
    kind: String,
    text: String,
    /// Those in the list, as indexes
    shown: Vec<usize>,

    chosen: Option<Chosen>,
    /// Files that were opened
    files: Vec<String>,
    /// How often another font was chosen
    turn: u64,
    details: Option<Details>,
    error: Option<String>,
    is_installing: bool,
    style: usize,
    /// Where the axes of a variable font are, and what the sliders were told
    axes: Vec<f64>,
    axes_shown: Vec<f64>,
    size: f64,
    size_shown: f64,
    /// `sample`, `styles`, `characters` or `about`
    tab: String,
    /// What someone has typed to see it, and what the field had when it was made
    sample: String,
    sample_shown: String,

    glyphs: Option<Vec<Glyph>>,
    glyph_text: String,
    /// Those in the grid, as indexes, and which of them is chosen
    glyphs_shown: Vec<usize>,
    glyph: Option<usize>,
    copied: Option<char>,

    /// Which items the lists want
    ranges: HashMap<String, (usize, usize)>,
    is_asking: bool,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The `font` objects, by file and index
    fonts: HashMap<(String, String), String>,

    bar: Parts,
    kinds: Parts,
    scripts: Parts,
    top: Parts,
    items: Parts,
    head: Parts,
    stage: Parts,
    rows: Parts,
    cells: Parts,
    titles: Parts,
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs())
}

impl Book {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["font-library", "opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let book = Self {
            out,
            is_open: true,
            width: 0.0,
            service: None,
            opener: None,
            families: Vec::new(),
            kind: "all".to_owned(),
            text: String::new(),
            shown: Vec::new(),
            chosen: None,
            files: Vec::new(),
            turn: 0,
            details: None,
            error: None,
            is_installing: false,
            style: 0,
            axes: Vec::new(),
            axes_shown: Vec::new(),
            size: SIZE,
            size_shown: SIZE,
            tab: "sample".to_owned(),
            sample: String::new(),
            sample_shown: String::new(),
            glyphs: None,
            glyph_text: String::new(),
            glyphs_shown: Vec::new(),
            glyph: None,
            copied: None,
            ranges: HashMap::new(),
            is_asking: false,
            asked: HashMap::new(),
            next: 0,
            fonts: HashMap::new(),
            bar: Parts::default(),
            kinds: Parts::default(),
            scripts: Parts::default(),
            top: Parts::default(),
            items: Parts::default(),
            head: Parts::default(),
            stage: Parts::default(),
            rows: Parts::default(),
            cells: Parts::default(),
            titles: Parts::default(),
        };
        book.page(draw::window);
        book
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some((service, _)) = self.service.clone() else {
            return;
        };
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, &service, props));
    }

    /// What `?font` and `?glyphs` are about
    fn which(&self) -> Option<Prop> {
        Some(match self.chosen.as_ref()? {
            Chosen::Family(name) => val("family", name.as_str()),
            Chosen::File(path) => val("path", path.as_str()),
        })
    }

    fn load(&mut self) {
        self.ask("fonts", &[val("limit", "10000")], Asked::Fonts);
        self.load_details();
    }

    fn load_details(&mut self) {
        if let Some(which) = self.which() {
            self.ask("font", &[which], Asked::Details(self.turn));
        }
        self.load_glyphs();
    }

    /// The characters are only needed when someone looks at them, and can be many.
    fn load_glyphs(&mut self) {
        if self.tab == "characters"
            && self.glyphs.is_none()
            && let Some(which) = self.which()
        {
            self.ask("glyphs", &[which], Asked::Glyphs(self.turn));
        }
    }

    fn choose(&mut self, chosen: Option<Chosen>) {
        if self.chosen != chosen {
            self.chosen = chosen;
            self.turn += 1;
            self.details = None;
            self.error = None;
            self.style = 0;
            self.glyphs = None;
            self.glyph = None;
            self.glyphs_shown.clear();
            self.sample_shown.clone_from(&self.sample);
        }
        self.load_details();
        self.draw();
    }

    fn family(&self) -> Option<&str> {
        match self.chosen.as_ref()? {
            Chosen::Family(name) => Some(name),
            Chosen::File(_) => None,
        }
    }

    fn current_style(&self) -> Option<&Style> {
        self.details.as_ref()?.styles.get(self.style)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn has_side(&self) -> bool {
        self.width <= 0.0 || self.width >= draw::WIDE
    }

    /// Find out which families are in the list.
    fn filter(&mut self) {
        let now = now();
        let families = self.families.iter().enumerate();
        let families = families.filter(|(_, f)| f.is_in(&self.kind, now));
        self.shown = match self.text.is_empty() {
            true => families.map(|(i, _)| i).collect(),
            false => {
                let ranked =
                    families.filter_map(|(i, f)| Some((rank(&[f.name.as_str()], &self.text)?, i)));
                let mut ranked: Vec<_> = ranked.collect();
                ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                ranked.into_iter().map(|(_, i)| i).collect()
            }
        };
        if self.kind == "recent" {
            let families = &self.families;
            self.shown
                .sort_by_key(|i| std::cmp::Reverse(families[*i].added));
        }
    }

    fn filter_glyphs(&mut self) {
        let all = self.glyphs.iter().flatten().enumerate();
        let text = self.glyph_text.trim();
        let found = all.filter(|(_, g)| text.is_empty() || g.is_like(text));
        self.glyphs_shown = found.map(|(i, _)| i).collect();
        self.glyph = None;
        if !self.glyphs_shown.is_empty() && self.tab == "characters" {
            self.draw();
            let first = [val("index", "0")];
            self.page(|page| page.message("reveal", "glyphs", &first));
        }
    }

    fn shown_glyph(&self) -> Option<&Glyph> {
        let index = self.glyphs_shown.get(self.glyph?)?;
        self.glyphs.as_ref()?.get(*index)
    }

    fn choose_style(&mut self, index: usize) {
        self.style = index;
        let Some(details) = &self.details else {
            return;
        };
        let style = details.styles.get(index);
        let value = |axis: &fonts::Axis| {
            let value = style.and_then(|s| s.value(&axis.tag));
            value.unwrap_or(axis.default)
        };
        self.axes = details.axes.iter().map(value).collect();
        self.axes_shown.clone_from(&self.axes);
    }

    /// The axes as they are now, for `font-variation-settings`
    fn variations(&self) -> String {
        let axes = self.details.iter().flat_map(|d| &d.axes);
        let set = axes.zip(&self.axes).filter(|(axis, value)| {
            // Otherwise it goes with the size of the text.
            axis.tag != "opsz" || **value != axis.default
        });
        let set: Vec<_> = set.map(|(axis, v)| format!("{} {v}", axis.tag)).collect();
        set.join(", ")
    }

    /// Which files have to be there to show what is shown
    fn needed(&self) -> Vec<(String, String)> {
        let key = |s: &Style| (s.path.clone(), s.index.clone());
        let mut needed: Vec<_> = self.current_style().map(key).into_iter().collect();
        if self.tab == "styles" {
            for style in self.details.iter().flat_map(|d| &d.styles) {
                let key = key(style);
                if needed.len() < MAX_FILES && !needed.contains(&key) {
                    needed.push(key);
                }
            }
        }
        needed
    }

    fn resize(&mut self, size: f64) {
        self.size = size.clamp(SIZES.0, SIZES.1).round();
    }

    fn set_tab(&mut self, tab: &str) {
        if self.tab != tab {
            tab.clone_into(&mut self.tab);
            self.sample_shown.clone_from(&self.sample);
            self.size_shown = self.size;
            self.axes_shown.clone_from(&self.axes);
            self.glyph_text.clear();
            self.filter_glyphs();
            self.load_glyphs();
        }
    }

    fn open_files(&mut self, paths: &str) {
        let files: Vec<_> = paths.lines().map(str::to_owned).collect();
        if let Some(first) = files.first().cloned() {
            self.files = files;
            self.choose(Some(Chosen::File(first)));
        }
    }

    fn install(&mut self, files: &[String]) {
        if files.is_empty() || self.service.is_none() {
            return;
        }
        self.is_installing = true;
        self.error = None;
        let paths = [val("paths", files.join("\n"))];
        self.ask("install", &paths, Asked::Installed);
        self.draw();
    }

    fn change(&mut self, kind: &str) {
        if let Some(name) = self.family().map(str::to_owned) {
            self.ask(kind, &[val("family", name)], Asked::Changed);
        }
    }

    fn copy(&mut self, seat: &str) -> bool {
        let Some(glyph) = self.shown_glyph().map(|g| g.text) else {
            return false;
        };
        self.copied = Some(glyph);
        let props = [val("seat", seat), val("types", TEXT.join(","))];
        self.page(|page| page.put("clipboard", "copied", &props));
        self.draw();
        true
    }

    fn end_question(&mut self) {
        if std::mem::take(&mut self.is_asking) {
            self.page(|page| page.remove("app-window", "sure"));
        }
    }

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        // Some buttons are there twice.
        let name = name.split_once("-too").map_or(name, |(name, _)| name);
        if !draw::is_possible(self, name) {
            return false;
        }
        match name {
            "add" => self.page(draw::file_dialog),
            "install" => {
                let files = self.files.clone();
                self.install(&files);
            }
            "show" => {
                let file = self.details.as_ref().map(|d| d.file.clone());
                let folder = file.as_deref().and_then(|f| Path::new(f).parent());
                let (Some(folder), Some(opener)) = (folder, self.opener.clone()) else {
                    return false;
                };
                self.next += 1;
                let (seq, path) = (self.next, [val("paths", folder.to_string_lossy())]);
                self.out.batch(|em| em.request("open", seq, &opener, &path));
            }
            "toggle" => {
                let is_disabled = self.details.as_ref().is_some_and(|d| d.is_disabled);
                self.change(if is_disabled { "enable" } else { "disable" });
            }
            "remove" => {
                let name = self.family().unwrap_or_default().to_owned();
                self.is_asking = true;
                self.page(|page| draw::question(&name, page));
                self.page(|page| page.focus("sure-body", seat));
            }
            "remove-yes" => {
                self.end_question();
                self.change("remove");
            }
            "remove-no" => self.end_question(),
            "copy" => return self.copy(seat),
            "find" => {
                let place = match self.tab.as_str() {
                    "characters" if self.is_narrow() && self.chosen.is_some() => "find-glyph",
                    _ => "find",
                };
                if place == "find" && self.is_narrow() {
                    self.choose(None);
                }
                self.page(|page| page.focus(place, seat));
            }
            "sample" | "styles" | "characters" | "about" => {
                self.set_tab(name);
                self.draw();
            }
            "larger" | "smaller" | "normal" => {
                self.resize(match name {
                    "larger" => self.size * 1.25,
                    "smaller" => self.size / 1.25,
                    _ => SIZE,
                });
                self.size_shown = self.size;
                self.draw();
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "back" => self.choose(None),
            "close" => self.is_open = false,
            _ => return false,
        }
        true
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error").map(str::to_owned);
        match (asked, error) {
            (Asked::Fonts, Some(_)) => return,
            // It was asked again since then.
            (Asked::Details(turn) | Asked::Glyphs(turn), _) if turn != self.turn => return,
            (Asked::Details(_), Some(error)) => match self.chosen {
                // It has been removed.
                Some(Chosen::Family(_)) => return self.choose(None),
                _ => self.error = Some(error),
            },
            (Asked::Installed, Some(error)) => {
                self.is_installing = false;
                self.error = Some(error);
            }
            (_, Some(error)) => self.error = Some(error),

            (Asked::Fonts, None) => {
                if let Ok(table) = table_of(props) {
                    self.families = Family::read_all(&table);
                    self.filter();
                }
            }
            (Asked::Details(_), None) => self.set_details(props),
            (Asked::Glyphs(_), None) => match table_of(props) {
                Ok(table) => {
                    self.glyphs = Some(Glyph::read_all(&table));
                    self.filter_glyphs();
                }
                Err(error) => self.error = Some(error),
            },
            (Asked::Installed, None) => {
                self.is_installing = false;
                self.files.clear();
                let errors = get(props, "errors").map(str::to_owned);
                let first = get(props, "families").and_then(|f| f.lines().next());
                if let Some(first) = first.map(str::to_owned) {
                    // It should be in the list next to it.
                    if self.kind != "all" && self.kind != "mine" {
                        self.kind = "mine".to_owned();
                    }
                    self.filter();
                    self.choose(Some(Chosen::Family(first)));
                }
                self.error = errors;
            }
            (Asked::Changed, None) => {}
        }
        self.draw();
    }

    fn set_details(&mut self, props: &[Prop]) {
        let table = match table_of(props) {
            Ok(table) => table,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let details = Details::read(props, &table);
        let before = self.details.replace(details);
        let details = self.details.as_ref();
        if before.as_ref().map(|d| &d.styles) != details.map(|d| &d.styles) {
            // The one that is meant if nobody says anything
            let styles = details.map_or(&[][..], |d| &d.styles);
            let usual = styles.iter().position(|s| s.name == "Regular");
            self.choose_style(usual.unwrap_or(0));
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let paths = get(props, "paths").unwrap_or_default();
        match (id, kind) {
            ("main", "open") => {
                self.open_files(paths);
                self.page(|page| page.message("activate", "w", &[]));
            }
            ("main", "activate") => self.page(|page| page.message("activate", "w", &[])),
            ("main", "quit") | ("w", "close") => self.is_open = false,
            ("w", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") => self.page(|page| page.focus("list", seat)),
            ("sure", "close") => self.end_question(),
            ("sure-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.end_question(),
                Some("Enter") => return self.act("remove-yes", seat),
                _ => return false,
            },
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                let files: Vec<_> = paths.lines().map(str::to_owned).collect();
                self.install(&files);
            }
            (_, "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                let range = (at("first"), at("last").saturating_add(1));
                self.ranges.insert(id.to_owned(), range);
                self.draw();
            }
            (_, "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                return self.select(id, at);
            }
            ("glyphs", "open") => return self.copy(seat),
            ("styles", "open") => return self.act("sample", seat),
            ("list" | "kinds" | "scripts", "open") => {}
            (_, "input" | "change") => return self.typed(id, value),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                _ => return false,
            },
        }
        true
    }

    /// Something in a list was chosen, or nothing any more.
    fn select(&mut self, list: &str, at: Option<usize>) -> bool {
        match list {
            "list" => {
                let family = at.and_then(|i| self.families.get(*self.shown.get(i)?));
                let family = family.map(|f| Chosen::Family(f.name.clone()));
                self.choose(family);
            }
            "kinds" | "scripts" => {
                let kinds: Vec<String> = match list {
                    "kinds" => draw::KINDS.iter().map(|k| k.0.to_owned()).collect(),
                    _ => draw::script_kinds(self),
                };
                if let Some(kind) = at.and_then(|i| kinds.get(i)) {
                    self.set_kind(kind);
                }
                self.draw();
            }
            "styles" => {
                self.choose_style(at.unwrap_or(0));
                self.draw();
            }
            "glyphs" => {
                self.glyph = at;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    fn set_kind(&mut self, kind: &str) {
        kind.clone_into(&mut self.kind);
        self.filter();
    }

    /// A text field, a slider or a choice has something else in it.
    fn typed(&mut self, id: &str, value: &str) -> bool {
        match id {
            "find" => {
                value.trim().clone_into(&mut self.text);
                self.filter();
            }
            "kind" => self.set_kind(value),
            "tab" => self.set_tab(value),
            "file" => {
                let file = value.parse().ok().and_then(|i: usize| self.files.get(i));
                let file = file.cloned().map(Chosen::File);
                if file.is_some() {
                    self.choose(file);
                }
            }
            "style" => self.choose_style(value.parse().unwrap_or(0)),
            "sample" => value.clone_into(&mut self.sample),
            "find-glyph" => {
                value.clone_into(&mut self.glyph_text);
                self.filter_glyphs();
            }
            "size" => self.resize(value.parse().unwrap_or(SIZE)),
            _ => {
                let index = id
                    .strip_prefix("axis-")
                    .and_then(|i| i.parse::<usize>().ok());
                let axis = index.and_then(|i| self.axes.get_mut(i));
                let (Some(axis), Ok(value)) = (axis, value.parse::<f64>()) else {
                    return false;
                };
                *axis = value;
            }
        }
        self.draw();
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        let is_in_list = get(props, "target") == Some("list");
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.choose(None),
            "Delete" if is_in_list => return self.act("remove", seat),
            _ => return false,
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
            Command::Request {
                kind, seq, props, ..
            } => {
                let kinds = get(&props, "type").unwrap_or("*/*");
                let copied = self.copied.filter(|_| kind.as_str() == "paste");
                let answer = match copied {
                    None => vec![val("error", "unhandled")],
                    Some(c) => match byo::mime::choose(&TEXT, kinds) {
                        Some(kind) => vec![val("type", kind), val("text", c)],
                        None => vec![val("error", "no-such-type")],
                    },
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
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
                return self.is_open;
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                if kind == "font-library" =>
            {
                let version = get(&props, "version").map(str::to_owned);
                let service = version.map(|v| (id.to_string(), v));
                if service.is_some() && service != self.service {
                    self.service = service;
                    self.load();
                    self.draw();
                }
            }
            Command::Destroy { kind, .. } if kind == "font-library" => {
                self.service = None;
                self.is_installing = false;
                self.draw();
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            // Someone else has copied something.
            Command::Destroy { kind, .. } if kind == "clipboard" => {
                self.copied = None;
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
    let mut book = Book::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    let files = std::env::args_os()
        .skip(1)
        .filter_map(|a| std::path::absolute(a).ok());
    let files: Vec<_> = files.map(|f| f.to_string_lossy().into_owned()).collect();
    book.draw();
    book.open_files(&files.join("\n"));
    for commands in inputs {
        if !commands.into_iter().all(|c| book.command(c)) {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
