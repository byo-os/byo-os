//! Shows fonts, and installs them.
//!
//! `byo-fonts` knows which there are and changes them, see `FONTS.md`. Files that aren't installed
//! are shown with `font` objects, see `TEXT.md`.

mod draw;
mod fonts;
mod texts;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::find::rank;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_kit::tr;
use byo_kit::{context, routes, share};
use fonts::{Details, Family, Glyph, Style, table_of};
use texts::Reading;

const APP: &str = "org.byo.FontBook";

/// What is copied
const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

const SIZE: f64 = 36.0;
const SIZES: (f64, f64) = (8.0, 200.0);

/// Sizes of the letters in the grid, and which one there is at first
const CARDS: [u32; 6] = [32, 44, 60, 80, 104, 136];
const USUAL_CARD: usize = 2;

/// What is remembered for the next time: the object, the key and what it is at first
const SETTINGS: [(&str, &str, &str); 4] = [
    ("set-view", "view", "list"),
    ("set-list", "list-sample", "name"),
    ("set-grid", "grid-sample", "letters"),
    ("set-size", "grid-size", "60"),
];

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
    /// This family, and whether that was to redo it
    Removed(String, bool),
    Restored(String),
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
    /// Those in the list or the grid, as indexes
    shown: Vec<usize>,
    is_grid: bool,
    /// Whether one font has taken the place of the grid
    is_full: bool,
    /// Someone has closed the sidebar, so the buttons of the window are over the list.
    is_side_closed: bool,
    /// The place in `CARDS`
    card: usize,
    /// What the list and the grid show of each font, one of `draw::SHOWS`
    shows: [String; 2],

    chosen: Option<Chosen>,
    /// Whether there has been one since the start
    has_chosen: bool,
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
    /// `specimen`, `pangrams`, `characters` or `about`
    tab: String,
    reading: Reading,
    /// What someone has typed to see it, and what the fields were told, above the list and in
    /// the pangrams
    own: String,
    own_shown: [String; 2],

    glyphs: Option<Vec<Glyph>>,
    chars: HashSet<char>,
    glyph_text: String,
    /// Those in the grid, as indexes, and which of them is chosen
    glyphs_shown: Vec<usize>,
    glyph: Option<usize>,
    copied: Option<char>,

    /// Which items the lists want
    ranges: HashMap<String, (usize, usize)>,
    /// The font that there is a question about
    asking: Option<String>,
    /// Families that were removed, to bring them back, and those that came back
    undo: Vec<String>,
    redo: Vec<String>,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The `font` objects, by file and index
    fonts: HashMap<(String, String), String>,

    bar: Parts,
    kinds: Parts,
    top: Parts,
    middle: Parts,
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
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["font-library", "opener"])?;
            for (id, key, default) in SETTINGS {
                let props = [
                    val("domain", "font-book"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", id, &props)?;
            }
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
            is_grid: false,
            is_full: false,
            is_side_closed: false,
            card: USUAL_CARD,
            shows: ["name".to_owned(), "letters".to_owned()],
            chosen: None,
            has_chosen: false,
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
            tab: "specimen".to_owned(),
            reading: Reading::Best,
            own: String::new(),
            own_shown: Default::default(),
            glyphs: None,
            chars: HashSet::new(),
            glyph_text: String::new(),
            glyphs_shown: Vec::new(),
            glyph: None,
            copied: None,
            ranges: HashMap::new(),
            asking: None,
            undo: Vec::new(),
            redo: Vec::new(),
            asked: HashMap::new(),
            next: 0,
            fonts: HashMap::new(),
            bar: Parts::default(),
            kinds: Parts::default(),
            top: Parts::default(),
            middle: Parts::default(),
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
        self.out.page(f);
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
    }

    /// Everything in another language
    fn translate(&mut self) {
        if self.is_open {
            let title = [val("title", tr!("Font Book"))];
            self.page(|page| page.patch("app-window", "w", &title));
            self.draw();
        }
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

    /// The characters are only needed when someone looks at them, and can be many. They also say
    /// which pangrams there are.
    fn load_glyphs(&mut self) {
        if matches!(self.tab.as_str(), "characters" | "pangrams")
            && self.glyphs.is_none()
            && let Some(which) = self.which()
        {
            self.ask("glyphs", &[which], Asked::Glyphs(self.turn));
        }
    }

    fn choose(&mut self, chosen: Option<Chosen>) {
        self.has_chosen |= chosen.is_some();
        self.is_full &= chosen.is_some();
        if self.chosen != chosen {
            self.chosen = chosen;
            self.turn += 1;
            self.details = None;
            self.error = None;
            self.style = 0;
            self.glyphs = None;
            self.glyph = None;
            self.glyphs_shown.clear();
            self.chars.clear();
            self.own_shown = [self.own.clone(), self.own.clone()];
        }
        self.load_details();
        self.draw();
    }

    /// Show the first font once there is one, so that the window doesn't begin half empty.
    fn choose_first(&mut self) {
        // How much space there is isn't known at once, and a narrow window has only the list.
        if self.has_chosen || self.width <= 0.0 || self.is_narrow() {
            return;
        }
        let first = self.shown.first().and_then(|i| self.families.get(*i));
        if let Some(first) = first.map(|f| Chosen::Family(f.name.clone())) {
            self.choose(Some(first));
        }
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

    /// Whether what is about one font is only a column next to the grid
    fn is_beside_grid(&self) -> bool {
        self.is_grid && !self.is_full && !self.is_narrow()
    }

    /// Whether the list or the grid can be seen
    fn has_list(&self) -> bool {
        match self.is_narrow() {
            true => self.chosen.is_none(),
            false => !(self.is_grid && self.is_full),
        }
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
        if matches!(self.tab.as_str(), "specimen" | "pangrams") {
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
            self.own_shown = [self.own.clone(), self.own.clone()];
            self.size_shown = self.size;
            self.axes_shown.clone_from(&self.axes);
            self.glyph_text.clear();
            self.filter_glyphs();
            self.load_glyphs();
        }
    }

    fn save(&self, setting: &str, value: &str) {
        self.page(|page| page.message("set", setting, &[val("value", value)]));
    }

    /// Show the list or the grid.
    fn set_grid(&mut self, is_grid: bool) {
        self.is_full = false;
        self.is_grid = is_grid;
        self.draw();
    }

    fn set_card(&mut self, card: usize) {
        self.card = card.min(CARDS.len() - 1);
        self.draw();
    }

    /// A setting has changed, or is known now.
    fn set(&mut self, setting: &str, value: &str) {
        match setting {
            "set-view" if self.is_grid != (value == "grid") => self.set_grid(value == "grid"),
            "set-size" => {
                let card = CARDS.iter().position(|c| c.to_string() == value);
                self.set_card(card.unwrap_or(USUAL_CARD));
            }
            "set-list" | "set-grid" if draw::SHOWS.iter().any(|s| s.0 == value) => {
                value.clone_into(&mut self.shows[usize::from(setting == "set-grid")]);
                self.draw();
            }
            _ => {}
        }
    }

    /// Give the whole window to a font of the grid.
    fn open_card(&mut self, index: usize) {
        let family = self.shown.get(index).and_then(|i| self.families.get(*i));
        let Some(name) = family.map(|f| f.name.clone()) else {
            return;
        };
        self.is_full = true;
        match self.family() == Some(&name) {
            true => self.draw(),
            false => self.choose(Some(Chosen::Family(name))),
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

    fn remove(&mut self, name: String, is_redo: bool) {
        let family = [val("family", &*name)];
        self.ask("remove", &family, Asked::Removed(name, is_redo));
    }

    /// The file of the style that is shown
    fn file(&self) -> Option<&Path> {
        let own = self.current_style().map(|s| &s.path);
        let file = own.filter(|p| !p.is_empty());
        let file = file.or_else(|| self.details.as_ref().map(|d| &d.file));
        file.filter(|p| !p.is_empty()).map(Path::new)
    }

    /// The files of all styles of what is shown
    fn share(&self, seat: &str) {
        let Some(details) = &self.details else {
            return;
        };
        let mut paths: Vec<_> = details.styles.iter().map(|s| s.path.as_str()).collect();
        paths.push(&details.file);
        paths.retain(|p| !p.is_empty());
        paths.sort_unstable();
        paths.dedup();
        let what = vec![
            val("paths", paths.join("\n")),
            val("title", &*details.family),
        ];
        self.page(|page| share::ask("share", "w", what, seat, page));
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
        if self.asking.take().is_some() {
            self.page(|page| page.remove("alert", "sure"));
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
                self.page(|page| draw::question(&name, seat, page));
                self.asking = Some(name);
            }
            "undo" => {
                if let Some(name) = self.undo.pop() {
                    let family = [val("family", &*name)];
                    self.ask("restore", &family, Asked::Restored(name));
                    self.draw();
                }
            }
            // Someone has said yes already.
            "redo" => {
                if let Some(name) = self.redo.pop() {
                    self.remove(name, true);
                    self.draw();
                }
            }
            "share" => self.share(seat),
            "copy" => return self.copy(seat),
            "find" => {
                let place = match self.tab.as_str() {
                    "characters" if !self.has_list() => "find-glyph",
                    _ => "find",
                };
                if place == "find" && !self.has_list() {
                    self.back();
                }
                self.page(|page| page.focus(place, seat));
            }
            "list" | "grid" => {
                self.set_grid(name == "grid");
                self.save("set-view", name);
            }
            "specimen" | "pangrams" | "characters" | "about" => {
                self.set_tab(name);
                self.draw();
            }
            "next" => {
                self.reading = draw::next_reading(self);
                self.draw();
            }
            "larger" | "smaller" | "normal" if self.is_grid && self.has_list() => {
                self.set_card(match name {
                    "larger" => self.card + 1,
                    "smaller" => self.card - 1,
                    _ => USUAL_CARD,
                });
                self.save("set-size", &CARDS[self.card].to_string());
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
            "back" => self.back(),
            "close" => self.is_open = false,
            _ => return false,
        }
        true
    }

    /// From one font to the list or the grid
    fn back(&mut self) {
        match self.is_narrow() {
            true => self.choose(None),
            false => {
                self.is_full = false;
                self.draw();
            }
        }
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
                    self.choose_first();
                }
            }
            (Asked::Details(_), None) => self.set_details(props),
            (Asked::Glyphs(_), None) => match table_of(props) {
                Ok(table) => {
                    let glyphs = Glyph::read_all(&table);
                    self.chars = glyphs.iter().map(|g| g.text).collect();
                    self.glyphs = Some(glyphs);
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
            (Asked::Removed(name, is_redo), None) => {
                if !is_redo {
                    self.redo.clear();
                }
                self.undo.push(name);
            }
            (Asked::Restored(name), None) => {
                self.redo.push(name.clone());
                self.choose(Some(Chosen::Family(name)));
            }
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
        let list = if self.is_grid { "grid" } else { "list" };
        match (id, kind) {
            ("main", "open") => {
                self.open_files(paths);
                self.page(|page| page.message("activate", "w", &[]));
            }
            ("main", "activate") => self.page(|page| page.message("activate", "w", &[])),
            ("main", "quit") | ("w", "close") => self.is_open = false,
            ("w", "configure") => {
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus(list, seat)),
            ("sure", "press") => {
                let name = self.asking.clone();
                self.end_question();
                if let Some(name) = name.filter(|_| Answer::of(props).button == "remove") {
                    self.remove(name, false);
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("split" | "pages", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
                self.choose_first();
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
            ("grid", "open") => self.open_card(number(props, "index").unwrap_or(0.0) as usize),
            ("list" | "kinds", "open") => {}
            // The list has chosen it already.
            ("left", "pointerdown") => {
                let start = if self.is_grid { "card-" } else { "item-" };
                if !context::is_wanted(props, start) || self.family().is_none() {
                    return false;
                }
                let mut all = self.families.iter();
                let family = all.find(|f| self.family() == Some(&f.name));
                let is_mine = family.is_some_and(|f| f.is_mine);
                let items = [
                    ("show", tr!("Show in Files"), self.opener.is_some()),
                    ("share", share::LABEL, true),
                    ("-", "", true),
                    ("remove", tr!("Move to Trash"), is_mine),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("split", "change") => {
                self.is_side_closed = get(props, "collapsed") == Some("true");
                self.draw();
            }
            (_, "change") if id.starts_with("set-") => self.set(id, value),
            (_, "input" | "change") => return self.typed(id, value),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                // A style in the specimen
                (Some(("pick", i)), "pointerdown") if number(props, "button") != Some(2.0) => {
                    self.choose_style(i.parse().unwrap_or(0));
                    self.draw();
                }
                _ => return false,
            },
        }
        true
    }

    /// Something in a list was chosen, or nothing any more.
    fn select(&mut self, list: &str, at: Option<usize>) -> bool {
        match list {
            "list" | "grid" => {
                let family = at.and_then(|i| self.families.get(*self.shown.get(i)?));
                let family = family.map(|f| Chosen::Family(f.name.clone()));
                self.choose(family);
            }
            "kinds" => self.go(at),
            "glyphs" => {
                self.glyph = at;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// A row of the sidebar was chosen.
    fn go(&mut self, row: Option<usize>) {
        let rows = draw::side_kinds(self);
        let now = rows.iter().position(|r| r.as_ref() == Some(&self.kind));
        let row = match (row, now) {
            // A heading is only on the way for the keys.
            (Some(row), Some(now)) if rows.get(row) == Some(&None) => match now {
                now if now + 1 == row => row + 1,
                now if now == row + 1 => row - 1,
                now => now,
            },
            (row, now) => row.or(now).unwrap_or(0),
        };
        if let Some(Some(kind)) = rows.get(row) {
            self.set_kind(kind);
            // Its fonts are in the grid.
            self.is_full = false;
        }
        self.draw();
        // The list may have selected the heading.
        let selected = [val("selected", row.to_string())];
        self.page(|page| page.message("select", "kinds", &selected));
    }

    /// A file that isn't installed has no address, as it is only a place on this computer.
    fn route(&self) -> String {
        routes::of(std::iter::once(self.kind.as_str()).chain(self.family()))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let parts = routes::parts(route).unwrap_or_default();
        let (kind, family) = match parts.as_slice() {
            [] if route.starts_with('/') => ("all", None),
            [kind] => (kind.as_str(), None),
            [kind, family] => (kind.as_str(), Some(family)),
            _ => return false,
        };
        let has_kind = (draw::side_kinds(self).iter().flatten()).any(|k| k == kind);
        if !has_kind || family.is_some_and(|name| self.families.iter().all(|f| f.name != *name)) {
            return false;
        }
        self.set_kind(kind);
        // Beside the grid, there is less space for one.
        self.is_full = family.is_some() && self.is_grid;
        self.choose(family.map(|name| Chosen::Family(name.clone())));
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
            "shows" => {
                value.clone_into(&mut self.shows[usize::from(self.is_grid)]);
                let setting = if self.is_grid { "set-grid" } else { "set-list" };
                self.save(setting, value);
            }
            "reading" => {
                self.reading = match value {
                    "own" => Reading::Own,
                    "usual" => Reading::Usual,
                    _ => value.parse().map_or(Reading::Best, Reading::Pangram),
                }
            }
            "own" | "own-list" => {
                value.clone_into(&mut self.own);
                // The other field has the same text. The one that someone types in knows it.
                value.clone_into(&mut self.own_shown[usize::from(id == "own-list")]);
            }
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
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            // They are about the text in a field.
            let fields = ["find", "own", "own-list", "find-glyph"];
            let is_in_field = get(props, "target").is_some_and(|t| fields.contains(&t));
            let is_text = is_in_field && ["undo", "redo"].contains(&name);
            return !is_text && self.act(name, seat);
        }
        let is_in_list = matches!(get(props, "target"), Some("list" | "grid"));
        match get(props, "key").unwrap_or_default() {
            "Escape" if !self.has_list() => self.back(),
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

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut book = Book::new(SharedOut::new(io.output));
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)))
    });
    let files = args.into_iter().filter_map(|a| std::path::absolute(a).ok());
    let files: Vec<_> = files.map(|f| f.to_string_lossy().into_owned()).collect();
    book.draw();
    book.open_files(&files.join("\n"));
    for commands in inputs {
        if byo_kit::formats::is_new(&commands) {
            book.translate();
        }
        if !commands.into_iter().all(|c| book.command(c)) {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;
