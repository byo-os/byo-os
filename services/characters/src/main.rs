//! Characters for everyone: emoji, symbols and all others that Unicode has. See `CHARACTERS.md`.
//!
//! It owns `character-view`, a grid of them, which the app `byo-character-map` shows. It also has a small one
//! itself, which appears where someone types.

mod categories;
mod data;
mod details;
mod picker;
mod search;
mod sideways;
mod used;
mod view;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::protocol::RequestKind;
use byo::{Command, Prop, mime};
use byo_kit::floating::{self, Rect};
use byo_kit::keys::KeyStyle;
use byo_kit::opening;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::data::{DATA, Item, LAST, codes, from_codes};
use crate::picker::{COLUMNS, Picker, REFRESH, ROWS};
use crate::used::Used;
use crate::view::{Settings, Told, View};

/// The app with more about each
const APP: &str = "apps:byo-character-map";

/// The object that everything is asked for which isn't about a view
const SELF: &str = "characters";

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// One that was moved doesn't follow the caret any more, so there is nothing to look at.
const LONG: Duration = Duration::from_secs(3600);

/// Whose part something is
#[derive(Clone, PartialEq)]
enum Place {
    /// The ID that an app gave to a view
    View(String),
    Picker(u64),
}

/// What an answer is for: a picker, by its number
#[derive(Clone, Copy)]
enum Asked {
    /// Where its text goes
    Context(u64),
    /// Where that is
    Caret(u64),
    Bottom(u64),
}

struct Characters {
    out: SharedOut,
    /// What others know us as
    client: String,
    used: Used,
    /// Where that is saved
    path: Option<PathBuf>,
    views: HashMap<String, View>,
    /// By the number that is in the names of their parts
    numbers: HashMap<u64, String>,
    next: u64,
    /// It changes with what `?character` says.
    version: u64,
    sequences: HashMap<String, u64>,
    requests: u64,
    asked: HashMap<u64, Asked>,
    /// What was copied last, and the ID of its object, by seat
    clips: HashMap<String, (String, String)>,
    /// What is dragged
    drags: HashMap<String, String>,
    pickers: Vec<Picker>,
    now: Instant,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

/// What a message or request is about: `text`, or `code` for what can't be written
fn text_of(props: &[Prop]) -> Option<String> {
    let text = get(props, "text").filter(|t| !t.is_empty());
    text.map(str::to_owned)
        .or_else(|| from_codes(get(props, "code")?))
}

fn item_of(props: &[Prop]) -> Option<Item> {
    if let Some(text) = text_of(props) {
        return DATA.item(&text).map(|(item, _)| item);
    }
    // Something that isn't a character
    let code = u32::from_str_radix(get(props, "code")?, 16).ok()?;
    (code <= LAST).then_some(Item::Char(code))
}

fn keys(style: KeyStyle) -> &'static str {
    match style {
        KeyStyle::Mac => "Ctrl+Meta+Space",
        KeyStyle::Pc => "Ctrl+Meta+Space Meta+Period",
    }
}

impl Characters {
    fn new(out: SharedOut, client: String, used: Used, path: Option<PathBuf>) -> Self {
        Self {
            out,
            client,
            used,
            path,
            views: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
            version: 0,
            sequences: HashMap::new(),
            requests: 0,
            asked: HashMap::new(),
            clips: HashMap::new(),
            drags: HashMap::new(),
            pickers: Vec::new(),
            now: Instant::now(),
        }
    }

    fn start(&self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.claim_many(&["character-view"])?;
            let messages = ["navigate", "reveal", "focus"].map(|m| format!("character-view?{m}"));
            em.handle_many(&messages.each_ref().map(String::as_str))?;
            em.observe_many(&["clipboard", "key-bindings"])
        });
        self.page(|page| {
            page.put(SELF, SELF, &[val("version", "0")]);
            page.put(
                "shortcut",
                "pick",
                &[val("keys", keys(KeyStyle::default()))],
            );
        });
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn emit(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let next = self.sequences.entry(kind.to_owned()).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, id, props));
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], asked: Option<Asked>) {
        self.requests += 1;
        let seq = self.requests;
        self.out.batch(|em| em.request(kind, seq, target, props));
        self.asked.extend(asked.map(|a| (seq, a)));
    }

    // -- What people use ----------------------------------------------------

    fn save(&self) {
        if let Some(path) = &self.path
            && let Err(e) = self.used.store(path)
        {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }

    /// Someone has made use of a character.
    fn note(&mut self, text: &str) {
        if DATA.item(text).is_some() {
            // What is on the screen stays where it is, as someone may be about to press the next one.
            self.used.note(text);
            self.save();
        }
    }

    /// Everything that is open in another language
    fn translate(&mut self) {
        let mut page = Page::new(());
        let pickers = self.pickers.iter_mut().filter(|p| p.is_open);
        let views = self.views.values_mut().chain(pickers.map(|p| &mut p.view));
        views.for_each(|view| view.refresh(&self.used, &mut page));
        page.send(&self.out);
    }

    /// What someone likes, or the color of the skin, is something else now.
    fn changed(&mut self) {
        self.save();
        self.version += 1;
        let mut page = Page::new(());
        let version = [val("version", self.version.to_string())];
        page.patch(SELF, SELF, &version);
        let pickers = self.pickers.iter_mut().filter(|p| p.is_open);
        let views = self.views.values_mut().chain(pickers.map(|p| &mut p.view));
        views.for_each(|view| view.refresh(&self.used, &mut page));
        page.send(&self.out);
        // There are more or fewer of them now.
        let views = self.views.iter().filter(|(_, v)| v.has_favorites());
        let places: Vec<_> = views.map(|(id, _)| Place::View(id.clone())).collect();
        for place in places {
            self.told(&place, vec![Told::Shown]);
        }
    }

    fn favor(&mut self, text: &str, is_favorite: bool) {
        self.used.favor(text, is_favorite);
        self.changed();
    }

    // -- The clipboard, and dragging ----------------------------------------

    fn copy(&mut self, text: String, seat: &str) {
        self.note(&text);
        self.next += 1;
        let id = format!("copy{}", self.next);
        let mut props = vec![val("types", TEXT.join(","))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let old = self.clips.insert(seat.to_owned(), (id.clone(), text));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    /// Someone else has copied something. There is only one at a time.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        if let Some((old, _)) = self.clips.remove(get(props, "seat").unwrap_or_default()) {
            self.page(|page| page.remove("clipboard", &old));
        }
    }

    fn paste(&self, target: &str, wanted: &str) -> Vec<Prop> {
        let target = local(target);
        let clip = self.clips.values().find(|(id, _)| id == target);
        let text = clip.map(|(_, text)| text).or(self.drags.get(target));
        match (text, mime::choose(&TEXT, wanted)) {
            (Some(text), Some(kind)) => vec![val("type", kind), val("text", &**text)],
            (Some(_), None) => vec![val("error", "no-such-type")],
            _ => vec![val("error", "unhandled")],
        }
    }

    fn drag(&mut self, item: Item, seat: &str) {
        let text = DATA.text(item, self.used.tone);
        if text.is_empty() {
            return;
        }
        self.next += 1;
        let id = format!("drag{}", self.next);
        let props = [
            val("types", TEXT.join(",")),
            val("actions", "copy"),
            val("x", "10"),
            val("y", "10"),
            val("seat", seat),
        ];
        let look = details::look(item, self.used.tone);
        self.page(|page| {
            page.put_with("drag", &id, &props, |page| {
                let class = "px-2 py-1 skin-drag-file";
                page.view(&format!("{id}-box"), class, |page| {
                    page.text(&format!("{id}-text"), look.text(), "text-2xl text-fg");
                });
            });
        });
        self.drags.insert(id, text);
    }

    fn end_drag(&mut self, id: &str) {
        if self.drags.remove(id).is_some() {
            self.page(|page| page.remove("drag", id));
        }
    }

    // -- Views ----------------------------------------------------------------

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let settings = Settings::parse(props);
        let is_new = !self.views.contains_key(id);
        let mut has_others = is_new;
        if let Some(view) = self.views.get_mut(id) {
            has_others = view.set(settings, &self.used);
        } else {
            self.next += 1;
            self.numbers.insert(self.next, id.to_owned());
            let view = View::new(format!("v{}", self.next), settings, false, &self.used);
            self.views.insert(id.to_owned(), view);
        }
        let mut page = Page::new(());
        let view = self.views.get_mut(id).expect("it was put there");
        view.draw(&self.used, &mut page);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        if has_others {
            let mut page = Page::new(());
            if view.selected.is_some() || !is_new {
                view.scroll(&mut page);
            }
            page.send(&self.out);
            self.told(&Place::View(id.to_owned()), vec![Told::Shown]);
        }
    }

    /// Whose part it is, and what that is called
    fn place_of<'a>(&self, id: &'a str) -> Option<(Place, &'a str)> {
        let (start, part) = id.split_once('-')?;
        if let Some(number) = start.strip_prefix('v') {
            let object = self.numbers.get(&number.parse().ok()?)?;
            return Some((Place::View(object.clone()), part));
        }
        let number = start.strip_prefix('k')?.parse().ok()?;
        self.pickers.iter().find(|p| p.number == number)?;
        Some((Place::Picker(number), part))
    }

    fn picker(&mut self, number: u64) -> Option<&mut Picker> {
        self.pickers.iter_mut().find(|p| p.number == number)
    }

    fn view(&mut self, place: &Place) -> Option<&mut View> {
        match place {
            Place::View(id) => self.views.get_mut(id),
            Place::Picker(number) => self.picker(*number).map(|p| &mut p.view),
        }
    }

    /// Something in a grid. Returns whether it was handled.
    fn view_event(&mut self, place: &Place, kind: &str, part: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if let Some(name) = part.strip_prefix("do-") {
            self.act(place, name, seat);
            return true;
        }
        if (part, kind) == ("menu", "close") {
            let Some(view) = self.view(place) else {
                return false;
            };
            let menu = format!("{}-menu", view.prefix);
            self.page(|page| page.remove("popup", &menu));
            if let Place::Picker(number) = place {
                self.focus_field(*number);
            }
            return true;
        }
        let used = self.used.clone();
        let mut page = Page::new(());
        let mut told = Vec::new();
        let Some(view) = self.view(place) else {
            return false;
        };
        let is_handled = view.event(kind, part, props, &used, &mut page, &mut told);
        page.send(&self.out);
        self.told(place, told);
        is_handled
    }

    /// Something from the menu of a character
    fn act(&mut self, place: &Place, name: &str, seat: &str) {
        let Some(item) = self.view(place).and_then(|v| v.asked) else {
            return;
        };
        let text = DATA.text(item, self.used.tone);
        match name {
            "copy" if !text.is_empty() => self.copy(text, seat),
            "favor" if !text.is_empty() => {
                let is_favorite = !self.used.is_favorite(&text);
                self.favor(&text, is_favorite);
            }
            "reveal" => self.reveal(place, item),
            "share" => {
                if let (Place::View(id), false) = (place, text.is_empty()) {
                    self.emit("share", id, &[val("text", text), val("seat", seat)]);
                }
            }
            _ => {
                let tone = name.strip_prefix("tone").and_then(|t| t.parse().ok());
                if let Some(tone) = tone {
                    self.set_tone(tone);
                }
            }
        }
    }

    fn set_tone(&mut self, tone: usize) {
        if tone <= data::TONES.len() {
            self.used.tone = tone;
            self.changed();
        }
    }

    fn reveal(&mut self, place: &Place, item: Item) {
        let used = self.used.clone();
        let mut page = Page::new(());
        let Some(view) = self.view(place) else {
            return;
        };
        let is_other = view.reveal(item, &used, &mut page);
        page.send(&self.out);
        let mut told = vec![Told::Selected];
        if is_other {
            told.insert(0, Told::Shown);
        }
        self.told(place, told);
    }

    /// An app wants to show something else, also if people have gone somewhere else since.
    fn navigate(&mut self, id: &str, props: &[Prop]) {
        let mut page = Page::new(());
        if let Some(view) = self.views.get_mut(id) {
            let text = get(props, "text").unwrap_or_default();
            view.show(get(props, "category"), text, &self.used, &mut page);
        }
        page.send(&self.out);
        self.told(&Place::View(id.to_owned()), vec![Told::Shown]);
    }

    fn told(&mut self, place: &Place, told: Vec<Told>) {
        for one in told {
            match one {
                Told::Copy(seat) => {
                    let item = self.view(place).and_then(|v| v.current());
                    let text = item.map(|i| DATA.text(i, self.used.tone));
                    if let Some(text) = text.filter(|t| !t.is_empty()) {
                        self.copy(text, &seat);
                    }
                }
                Told::Drag(seat) => {
                    if let Some(item) = self.view(place).and_then(|v| v.asked) {
                        self.drag(item, &seat);
                    }
                }
                Told::Menu(at) => {
                    let used = self.used.clone();
                    let mut page = Page::new(());
                    if let Some(view) = self.view(place)
                        && let Some(item) = view.asked
                    {
                        view.draw_menu(item, &at, &used, &mut page);
                    }
                    page.send(&self.out);
                }
                Told::Chosen { .. } if matches!(place, Place::View(_)) => {
                    let used = self.used.clone();
                    let about = self.view(place).map(|v| v.about(&used));
                    let about = about.unwrap_or_default();
                    // It counts as used, as in the picker.
                    if let (Place::View(id), Some(text)) = (place, get(&about, "text"))
                        && !text.is_empty()
                    {
                        self.emit("open", id, &about);
                        self.note(text);
                    }
                }
                one => match place {
                    Place::View(id) => self.tell(id, &one),
                    Place::Picker(number) => self.told_picker(*number, &one),
                },
            }
        }
    }

    /// Tell the app what has happened in its view.
    fn tell(&mut self, id: &str, told: &Told) {
        let Some(view) = self.views.get(id) else {
            return;
        };
        let (about, place) = (view.about(&self.used), view.place());
        match told {
            Told::Selected if !about.is_empty() => self.emit("select", id, &about),
            Told::Opened if !about.is_empty() => self.emit("open", id, &about),
            Told::Shown => {
                self.emit("navigate", id, &place);
                if !about.is_empty() {
                    self.emit("select", id, &about);
                }
            }
            _ => {}
        }
    }

    // -- Where someone types --------------------------------------------------

    /// Open it, or close it if it is there. An `ime` is told about what has the focus, and only exists while
    /// it is needed, so nothing sees what is typed otherwise.
    fn toggle(&mut self, seat: &str) {
        let open = self.pickers.iter().find(|p| p.seat == seat);
        if let Some(number) = open.map(|p| p.number) {
            return self.close(number);
        }
        self.next += 1;
        let picker = Picker::new(self.next, seat.to_owned(), &self.used, self.now);
        self.page(|page| page.put("ime", &picker.id("ime"), &[val("seat", seat)]));
        self.pickers.push(picker);
    }

    fn close(&mut self, number: u64) {
        let Some(at) = self.pickers.iter().position(|p| p.number == number) else {
            return;
        };
        let picker = self.pickers.remove(at);
        self.page(|page| {
            page.remove("ime", &picker.id("ime"));
            if picker.is_open {
                page.remove(floating::KIND, &picker.root());
            }
        });
    }

    /// What the input method gets to know. It leaves all keys to others.
    fn ime_event(&mut self, number: u64, kind: &str, props: &[Prop]) {
        // How the text daemon calls the parts of a field in the picker
        let own = format!("{}_-k{number}-", self.client.replace('_', "__"));
        let Some(picker) = self.picker(number) else {
            return;
        };
        let target = get(props, "target").unwrap_or_default();
        // Later, it is the field for the search.
        let is_other = !picker.is_open || (picker.is_pinned && !target.contains(&own));
        match kind {
            "focus" if is_other && !target.is_empty() => {
                if get(props, "purpose") == Some("password") {
                    return;
                }
                // There can be several, one over the other. The last one has the keys.
                picker.target = Some(target.to_owned());
                if !picker.is_open {
                    self.find_caret(number);
                }
            }
            // One that was moved waits for the next field.
            "blur" if picker.is_pinned && picker.target.as_deref() == Some(target) => {
                picker.target = None;
            }
            "blur" if picker.target.as_deref() == Some(target) => self.close(number),
            _ => {}
        }
    }

    fn find_caret(&mut self, number: u64) {
        let Some(picker) = self.picker(number) else {
            return;
        };
        let Some(target) = picker.target.clone() else {
            return;
        };
        picker.is_asking = true;
        let seat = [val("seat", &*picker.seat)];
        self.ask("text-context", &target, &seat, Some(Asked::Context(number)));
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        match asked {
            Asked::Context(number) => {
                let caret = get(props, "caret").filter(|c| !c.is_empty() && !c.ends_with(':'));
                if let Some(caret) = caret {
                    let index = get(props, "caret-index").map(|i| val("index", i));
                    self.ask(
                        "measure",
                        caret,
                        index.as_slice(),
                        Some(Asked::Caret(number)),
                    );
                } else if let Some(target) = self.picker(number).and_then(|p| p.target.clone()) {
                    // Some don't say where it is.
                    self.ask("measure", &target, &[], Some(Asked::Bottom(number)));
                }
            }
            Asked::Caret(number) | Asked::Bottom(number) => {
                let rect = Rect::measured(props);
                let rect = rect.map(|r| match asked {
                    // Above the last lines of it
                    Asked::Bottom(_) if r.height > 60.0 => Rect {
                        y: r.y + r.height - 40.0,
                        height: 0.0,
                        ..r
                    },
                    _ => r,
                });
                self.found_caret(number, rect);
            }
        }
    }

    fn found_caret(&mut self, number: u64, rect: Option<Rect>) {
        let Some(picker) = self.picker(number) else {
            return;
        };
        picker.is_asking = false;
        let has_moved = rect.is_some_and(|r| picker.follow(r));
        if !picker.is_open {
            self.open(number);
        } else if has_moved {
            let mut page = Page::new(());
            picker.move_along(&mut page);
            page.send(&self.out);
        }
    }

    fn open(&mut self, number: u64) {
        let Some(picker) = self.pickers.iter_mut().find(|p| p.number == number) else {
            return;
        };
        let mut page = Page::new(());
        picker.next = self.now + REFRESH;
        picker.open(&self.used, &mut page);
        page.send(&self.out);
        let mut page = Page::new(());
        picker.view.scroll(&mut page);
        page.send(&self.out);
        self.focus_field(number);
    }

    fn focus_field(&self, number: u64) {
        if let Some(picker) = self.pickers.iter().find(|p| p.number == number) {
            self.page(|page| page.focus(&picker.id("find"), &picker.seat));
        }
    }

    /// Something in the grid of the picker
    fn told_picker(&mut self, number: u64, told: &Told) {
        match told {
            Told::Chosen { goes_on } => self.choose(number, *goes_on),
            Told::Over(item) => {
                let name = details::title(*item);
                self.say(number, Some(name));
            }
            // The grid has got the keys from the field by that.
            Told::Selected => {
                self.say(number, None);
                self.focus_field(number);
            }
            _ => {}
        }
    }

    fn say(&mut self, number: u64, name: Option<String>) {
        let mut page = Page::new(());
        if let Some(picker) = self.picker(number) {
            picker.say(name, &mut page);
        }
        page.send(&self.out);
    }

    /// Insert what is selected.
    fn choose(&mut self, number: u64, goes_on: bool) {
        let tone = self.used.tone;
        let Some(picker) = self.picker(number) else {
            return;
        };
        let text = picker.view.current().map(|i| DATA.text(i, tone));
        let (Some(text), Some(target)) = (text, picker.target.clone()) else {
            return;
        };
        if text.is_empty() {
            // It isn't a character.
            return;
        }
        // One that was moved is there for more than one of them.
        let stays = goes_on || picker.is_pinned;
        let props = [val("text", &*text), val("seat", &*picker.seat)];
        self.page(|page| page.message("text", &target, &props));
        self.note(&text);
        match stays {
            true => self.focus_field(number),
            false => self.close(number),
        }
    }

    fn show(&mut self, number: u64, category: Option<&str>, text: &str) {
        let used = self.used.clone();
        let mut page = Page::new(());
        if let Some(picker) = self.picker(number) {
            picker.show(category, text, &used, &mut page);
        }
        page.send(&self.out);
    }

    /// The field takes what we say for old, unless it hears back everything that is typed.
    fn set_field(&self, number: u64, text: &str) {
        let id = format!("k{number}-find");
        self.page(|page| page.patch("text-field", &id, &[val("value", text)]));
    }

    fn show_kind(&mut self, number: u64, category: &str) {
        if self.picker(number).is_some_and(|p| !p.view.text.is_empty()) {
            // What was typed isn't about that any more.
            self.set_field(number, "");
        }
        self.show(number, Some(category), "");
    }

    /// Returns whether it was handled.
    fn picker_event(&mut self, number: u64, kind: &str, part: &str, props: &[Prop]) -> bool {
        match (part, kind) {
            ("ime", _) => {
                self.ime_event(number, kind, props);
                return false;
            }
            ("panel", "keydown") => return self.picker_key(number, props),
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                self.set_field(number, text);
                if self.picker(number).is_some_and(|p| p.view.text != text) {
                    self.show(number, None, text);
                }
            }
            ("app", "press") => {
                let item = self.picker(number).and_then(|p| p.view.current());
                let text = item.map(|i| DATA.text(i, self.used.tone));
                let mut wish = opening::asked_by(props);
                let text = text.filter(|t| !t.is_empty());
                wish.extend(text.map(|t| val("url", format!("character:{}", codes(&t)))));
                self.close(number);
                self.ask("launch", APP, &wish, None);
            }
            _ => {
                let Some(category) = part.strip_prefix("kind-").filter(|_| kind == "press") else {
                    return false;
                };
                self.show_kind(number, category);
                self.focus_field(number);
            }
        }
        true
    }

    /// A key, before the field gets it
    fn picker_key(&mut self, number: u64, props: &[Prop]) -> bool {
        let has_shift = has(props, "mod-shift");
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" => self.close(number),
            "Enter" => self.choose(number, has_shift),
            "Tab" => {
                let next = self.picker(number).map(|p| p.next_kind(has_shift));
                self.show_kind(number, &next.unwrap_or_default());
            }
            // To select in the field
            key if key.starts_with("Arrow") && has_shift => return false,
            key => {
                let mut page = Page::new(());
                let Some(picker) = self.picker(number) else {
                    return false;
                };
                let has_moved = picker.view.go(key, COLUMNS, ROWS, &mut page);
                if has_moved {
                    picker.say(None, &mut page);
                }
                page.send(&self.out);
                return has_moved;
            }
        }
        true
    }

    /// What has to be done after some time
    fn wait(&mut self, now: Instant) {
        self.now = now;
        let due = self.pickers.iter().filter(|p| p.next <= now);
        let due: Vec<_> = due
            .map(|p| (p.number, p.is_open, p.target.is_some()))
            .collect();
        for (number, is_open, has_target) in due {
            match (is_open, has_target) {
                // Nothing that has the focus takes text, or it is a password.
                (false, false) => self.close(number),
                (false, true) => self.open(number),
                (true, _) => {
                    if let Some(picker) = self.picker(number) {
                        picker.next = now + if picker.is_pinned { LONG } else { REFRESH };
                        if !picker.is_asking && !picker.is_pinned {
                            self.find_caret(number);
                        }
                    }
                }
            }
        }
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = local(id);
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => return true,
            ("pick", "activate") => self.toggle(get(props, "seat").unwrap_or_default()),
            _ if self.drags.contains_key(id) => {
                // Whoever has taken it says when they have it.
                if kind == "dragend" && get(props, "action").is_none() {
                    self.end_drag(id);
                }
            }
            _ => {
                if let Some(number) = id.strip_prefix('k').and_then(|n| n.parse().ok()) {
                    match kind {
                        "close" => self.close(number),
                        "moved" => {
                            if let Some(picker) = self.picker(number) {
                                picker.is_pinned = true;
                            }
                        }
                        _ => return false,
                    }
                    return true;
                }
                let Some((place, part)) = self.place_of(id) else {
                    return false;
                };
                return match (&place, part.strip_prefix("v-")) {
                    (Place::Picker(number), None) => self.picker_event(*number, kind, part, props),
                    (_, in_grid) => self.view_event(&place, kind, in_grid.unwrap_or(part), props),
                };
            }
        }
        true
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        let seat = get(props, "seat").unwrap_or_default();
        if let Some(view) = self.views.get(target) {
            let grid = format!("{}-grid", view.prefix);
            match (kind, item_of(props)) {
                ("focus", _) => self.page(|page| page.focus(&grid, seat)),
                ("reveal", Some(item)) => self.reveal(&Place::View(target.to_owned()), item),
                ("navigate", _) => self.navigate(target, props),
                _ => {}
            }
            return;
        }
        let target = local(target);
        if kind == "dropped" {
            return self.end_drag(target);
        }
        if target != SELF {
            return;
        }
        match (kind, text_of(props)) {
            ("pick", _) => self.toggle(seat),
            ("copy", Some(text)) => {
                self.copy(text, seat);
                // The object that stands for it is something else, such as a name.
                if let Some(used) = get(props, "of") {
                    self.note(used);
                }
            }
            ("favor", Some(text)) if DATA.item(&text).is_some() => {
                self.favor(&text, !has(props, "off"));
            }
            ("tone", _) => {
                let tone = get(props, "value").and_then(|v| v.parse().ok());
                self.set_tone(tone.unwrap_or(0));
            }
            _ => {}
        }
    }

    fn request(&self, kind: &str, target: &str, props: &[Prop]) -> Vec<Prop> {
        match (kind, local(target)) {
            ("paste", id) => self.paste(id, get(props, "type").unwrap_or("*/*")),
            ("categories", SELF) => {
                let all = categories::all();
                let lines = |of: fn(&categories::Category) -> &str| {
                    all.iter().map(of).collect::<Vec<_>>().join("\n")
                };
                vec![
                    val("ids", lines(|c| &c.id)),
                    val("labels", lines(|c| &c.label)),
                    val("groups", lines(|c| c.group)),
                    val("glyphs", lines(|c| &c.glyph)),
                ]
            }
            ("character", SELF) => {
                let text = text_of(props).unwrap_or_default();
                let code = get(props, "code").filter(|_| text.is_empty());
                let code = code.and_then(|c| u32::from_str_radix(c, 16).ok());
                let details = details::details(&text, code, &self.used);
                details.unwrap_or_else(|| vec![val("error", "not-found")])
            }
            _ => vec![val("error", "unhandled")],
        }
    }

    fn command(&mut self, command: Command, now: Instant) {
        self.now = now;
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                if kind == RequestKind::Expand {
                    return self.expand(seq, &target, &props);
                }
                let answer = self.request(kind.as_str(), &target, &props);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" =>
            {
                let keys = [val("keys", keys(KeyStyle::from_props(&props)))];
                self.page(|page| page.put("shortcut", "pick", &keys));
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.clipboard(&id, &props);
            }
            Command::Destroy { kind, id } if kind == "character-view" => {
                self.views.remove(id.as_ref());
                self.numbers.retain(|_, object| *id != **object);
            }
            _ => {}
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| SELF.into());
    let path = used::path();
    let used = Used::load(&path);
    let mut characters = Characters::new(SharedOut::new(io::stdout()), client, used, Some(path));
    characters.start();
    // Reading all names takes a moment, which the first search shouldn't have to wait for.
    std::thread::spawn(|| search::search("a"));
    let (sender, inputs) = mpsc::channel();
    // Nobody listens any more if everything ends.
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    loop {
        let next = characters.pickers.iter().map(|p| p.next).min();
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    characters.translate();
                }
                let now = Instant::now();
                commands
                    .into_iter()
                    .for_each(|c| characters.command(c, now));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        characters.wait(Instant::now());
    }
}

#[cfg(test)]
mod tests;
