//! The settings of an app: a window that shows them, and what they are now. They are kept by
//! `byo-settings`, so other programs can change them, too. What someone changes counts at once.
//!
//! An app says what there is in [`Card`]s, shows the window with [`Settings::show`], and gives all
//! events to [`Settings::event`]. The IDs of all that is in it begin with `preference`.

use std::collections::BTreeMap;

use byo::Prop;

use crate::folders;
use crate::form::{card, row, select_as_wide, switch, with_own};
use crate::localized::Domain;
use crate::mirror;
use crate::out::{SharedOut, flag, val};
use crate::page::{Page, Part, Parts, shorten};
use crate::props::{get, has};
use crate::tr;

/// The window and what is in it
const WINDOW: &str = "preferences";
const BODY: &str = "preferences-body";
const ASK: &str = "preferences-ask";

/// The view for what an app puts there itself, see [`Settings::with_own`]
pub const OWN: &str = "preferences-own";

/// How long rows are. If they go from top to bottom, so is the window high, and as wide as there are rows.
const WIDTH: u32 = 480;
/// It scrolls if there is more.
const HIGHEST: u32 = 640;
const LOWEST: u32 = 160;
/// The same for its width if rows are next to each other. The title needs some space.
const WIDEST: u32 = 860;
const NARROWEST: u32 = 360;

/// Rows that belong together
pub struct Card {
    /// Can be empty
    pub title: &'static str,
    pub settings: &'static [Setting],
}

#[derive(Clone, Copy)]
pub struct Setting {
    /// Empty for that of the app
    domain: &'static str,
    key: &'static str,
    default: &'static str,
    label: &'static str,
    note: &'static str,
    control: Control,
}

#[derive(Clone, Copy)]
pub enum Control {
    /// `true` or `false`
    Switch,
    /// Values, and what they are called. [`Settings::offer`] changes what there is.
    Select(&'static [(&'static str, &'static str)]),
    /// Text, and a hint for when there is none
    Field(&'static str),
    /// A folder, and what is said if none was chosen
    Folder(&'static str),
    /// A font and its size, with the panel for that. `size` is the key of another setting, which is [`Control::Hidden`],
    /// and `category` which fonts there are, as in `FONTS.md`. All of them if it is empty
    Font {
        size: &'static str,
        category: &'static str,
    },
    /// It has no row of its own, as another one changes it, too.
    Hidden,
}

/// A setting of the app, which has to have the same `default` wherever it is read. `note` can be empty.
pub const fn setting(
    key: &'static str,
    default: &'static str,
    label: &'static str,
    note: &'static str,
    control: Control,
) -> Setting {
    Setting {
        domain: "",
        key,
        default,
        label,
        note,
        control,
    }
}

impl Setting {
    /// The same in another domain, for what several programs share
    pub const fn of(mut self, domain: &'static str) -> Self {
        self.domain = domain;
        self
    }

    fn is_shown(&self) -> bool {
        !matches!(self.control, Control::Hidden)
    }
}

/// What an event was about
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Heard {
    /// Something else
    Nothing,
    /// The window with the settings, and there is nothing more to do, unless it is closed now
    Window,
    /// Something is set to another value now. `is_first` is when it was only read, as the app has
    /// just started.
    Changed { key: &'static str, is_first: bool },
}

pub struct Settings {
    /// Whose texts the cards have
    texts: Domain,
    domain: &'static str,
    app_id: &'static str,
    /// What the app is called
    name: &'static str,
    cards: &'static [Card],
    /// How much space there is for what the app puts there
    own: u32,
    values: BTreeMap<&'static str, String>,
    /// Which ones `byo-settings` has said something about
    known: Vec<&'static str>,
    /// Lines with `value=label`, for those that aren't always the same
    offers: BTreeMap<&'static str, String>,
    is_open: bool,
    /// Whether the window was made for rows that go from top to bottom
    is_vertical: bool,
    /// The setting that a folder is chosen for
    asks: Option<&'static str>,
    parts: Parts,
}

impl Settings {
    /// `name` is what the app is called, for the title of the window. It and all that is in the `cards` is marked with
    /// [`tr_later!`](crate::tr_later) by the program whose `texts` they are: `here!()`.
    pub fn new(
        texts: Domain,
        domain: &'static str,
        app_id: &'static str,
        name: &'static str,
        cards: &'static [Card],
    ) -> Self {
        let all = cards.iter().flat_map(|c| c.settings);
        Self {
            texts,
            domain,
            app_id,
            name,
            cards,
            own: 0,
            values: all.map(|s| (s.key, s.default.to_owned())).collect(),
            known: Vec::new(),
            offers: BTreeMap::new(),
            is_open: false,
            is_vertical: false,
            asks: None,
            parts: Parts::default(),
        }
    }

    /// Have an empty view [`OWN`] before the first card, for what isn't just a row. The app fills it after
    /// [`Settings::show`], if it wasn't open before.
    pub fn with_own(mut self, height: u32) -> Self {
        self.own = height;
        self
    }

    fn all(&self) -> impl Iterator<Item = &'static Setting> + use<> {
        self.cards.iter().flat_map(|c| c.settings)
    }

    /// Whether `byo-settings` has said something about all of them
    pub fn is_known(&self) -> bool {
        self.all().all(|s| self.known.contains(&s.key))
    }

    fn find(&self, key: &str) -> Option<&'static Setting> {
        self.all().find(|s| s.key == key)
    }

    /// Ask for what is set.
    pub fn start(&self, out: &SharedOut) {
        out.batch(|em| {
            self.all().try_for_each(|s| {
                let domain = match s.domain {
                    "" => self.domain,
                    other => other,
                };
                let props = [
                    val("domain", domain),
                    val("key", s.key),
                    val("default", s.default),
                ];
                em.upsert("setting", &format!("preference-{}", s.key), &props)
            })
        });
    }

    pub fn get(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    /// Whether it is on. What makes no sense is as it is by default.
    pub fn is(&self, key: &str) -> bool {
        match self.find(key) {
            Some(s) if s.default == "true" => self.get(key) != "false",
            _ => self.get(key) == "true",
        }
    }

    /// A number, or that which it is by default if someone has written something else
    pub fn number(&self, key: &str) -> f64 {
        let parse = |text: &str| text.trim().parse().ok().filter(|n: &f64| n.is_finite());
        let default = || self.find(key).and_then(|s| parse(s.default));
        parse(self.get(key)).or_else(default).unwrap_or_default()
    }

    /// The folder that was chosen, if it is there
    pub fn folder(&self, key: &str) -> Option<std::path::PathBuf> {
        let text = self.get(key).trim();
        let path = match text.strip_prefix('~') {
            Some(rest) => folders::home().join(rest.trim_start_matches(std::path::is_separator)),
            None => text.into(),
        };
        (path.is_absolute() && path.is_dir()).then_some(path)
    }

    /// What there is to choose from now for a [`Control::Select`], besides what it has anyway
    pub fn offer<'a>(
        &mut self,
        key: &'static str,
        options: impl IntoIterator<Item = (&'a str, &'a str)>,
        out: &SharedOut,
    ) {
        let one_line = |text: &str| text.replace(char::is_control, " ");
        // The value ends at the first `=`.
        let options = options.into_iter().filter(|(v, _)| !v.contains('='));
        let lines = options.map(|(v, label)| format!("\n{}={}", one_line(v), one_line(label)));
        self.offers.insert(key, lines.collect());
        self.draw(out);
    }

    /// Change one. Nobody tells us about that again, unless it doesn't work.
    pub fn set(&mut self, key: &'static str, value: &str, out: &SharedOut) {
        self.values.insert(key, value.to_owned());
        let id = format!("preference-{key}");
        let mut props = vec![val("value", value)];
        // A word instead of a number, such as “none”, would be refused otherwise.
        let is_word =
            |text: &str| text.parse::<f64>().is_err() && !matches!(text, "true" | "false");
        if is_word(value) {
            props.push(val("type", "string"));
        }
        out.batch(|em| em.message("set", &id, &props));
        self.draw(out);
    }

    /// Open the window, or bring it to the front.
    pub fn show(&mut self, seat: &str, out: &SharedOut) {
        let mut page = Page::new(());
        let is_new = !std::mem::replace(&mut self.is_open, true);
        if is_new {
            self.is_vertical = mirror::is_vertical();
            self.window(&mut page);
            self.draw_in(&mut page);
        } else {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            page.message("activate", WINDOW, seat.as_slice());
        }
        page.focus(BODY, seat);
        page.send(out);
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Close it, also when the last window of the app is closed.
    pub fn close(&mut self, out: &SharedOut) {
        if !std::mem::take(&mut self.is_open) {
            return;
        }
        self.parts.clear();
        let mut page = Page::new(());
        if self.asks.take().is_some() {
            page.remove("file-dialog", ASK);
        }
        page.remove("app-window", WINDOW);
        page.send(out);
    }

    /// How large the window is, and can be. What doesn't count is taken away, as it may have been the other way around.
    fn size(&self) -> Vec<Prop> {
        let rows = |c: &Card| {
            let count = c.settings.iter().filter(|s| s.is_shown()).count() as u32;
            49 * count + if c.title.is_empty() { 28 } else { 56 }
        };
        let height = 40 + self.own + self.cards.iter().map(rows).sum::<u32>();
        let (long, lowest) = match self.is_vertical {
            true => (height.clamp(NARROWEST, WIDEST), NARROWEST),
            false => (height.min(HIGHEST), LOWEST),
        };
        let names = |across, along| match self.is_vertical {
            true => (along, across),
            false => (across, along),
        };
        let (width, height) = names("width", "height");
        let (min_width, min_height) = names("min-width", "min-height");
        let (max_width, max_height) = names("max-width", "max-height");
        vec![
            val(width, WIDTH.to_string()),
            val(min_width, WIDTH.to_string()),
            val(max_width, WIDTH.to_string()),
            val(height, long.to_string()),
            val(min_height, lowest.to_string()),
            Prop::remove(max_height),
        ]
    }

    fn window(&self, page: &mut Page) {
        let mut window = vec![
            val(
                "title",
                tr!("{app} Settings", app = self.texts.of(self.name)),
            ),
            val("app-id", self.app_id),
        ];
        // There is nothing to take away yet.
        let size = self.size().into_iter();
        window.extend(size.filter(|p| !matches!(p, Prop::Remove { .. })));
        let body = [
            val(
                "class",
                "w-full h-full flex flex-col skin-window-content dir-auto rounded-b-concentric overflow-clip",
            ),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("app-window", WINDOW, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                let class =
                    "w-full flex-1 min-h-0 flex flex-col p-page overflow-y-scroll flow-auto";
                page.view("preferences-all", class, |page| {
                    if self.own > 0 {
                        page.view(OWN, "w-full shrink-0 flex flex-col gap-stack pb-4", |_| ());
                    }
                    let class = "w-full shrink-0 flex flex-col gap-stack";
                    page.view("preferences-cards", class, |_| ());
                });
            });
        });
    }

    fn draw(&mut self, out: &SharedOut) {
        if self.is_open {
            let mut page = Page::new(());
            self.draw_in(&mut page);
            page.send(out);
        }
    }

    fn draw_in(&mut self, page: &mut Page) {
        let cards = self.cards.iter().enumerate().map(|(i, c)| {
            Part::new("view", format!("preferences-group-{i}"), |id, page| {
                page.view(id, "w-full shrink-0 flex flex-col gap-stack", |page| {
                    let id = format!("preferences-card-{i}");
                    card(&id, self.texts.of(c.title), page, |page| {
                        for s in c.settings.iter().filter(|s| s.is_shown()) {
                            self.row(s, page);
                        }
                    });
                });
            })
        });
        let cards = cards.collect();
        self.parts.update("preferences-cards", cards, page);
    }

    fn row(&self, s: &Setting, page: &mut Page) {
        let id = format!("preference-in-{}", s.key);
        let value = self.get(s.key);
        let mut note = self.texts.of(s.note).to_owned();
        if let Control::Folder(usual) = s.control {
            note = match value.trim() {
                "" => self.texts.of(usual).to_owned(),
                path => shorten(&from_home(path), 60),
            };
        }
        row(
            &format!("{id}-r"),
            self.texts.of(s.label),
            &note,
            page,
            |page| match s.control {
                Control::Switch => switch(&id, self.is(s.key), page),
                Control::Select(options) => {
                    let mut lines: Vec<_> = options
                        .iter()
                        .map(|(v, l)| format!("{v}={}", self.texts.of(l)))
                        .collect();
                    let more = self.offers.get(s.key).map_or("", String::as_str);
                    lines.extend(more.lines().filter(|l| !l.is_empty()).map(str::to_owned));
                    let all = with_own(&lines.join("\n"), value, || value.to_owned());
                    select_as_wide(&id, &all, value, "w-44 shrink-0", page);
                }
                Control::Field(hint) => {
                    let props = [
                        val("value", value),
                        val("placeholder", self.texts.of(hint)),
                        val("spelling", "off"),
                        val("aria-label", s.label),
                        val("events", "change"),
                        val("class", "w-44 shrink-0"),
                    ];
                    page.put("text-field", &id, &props);
                }
                Control::Folder(_) => {
                    if !value.trim().is_empty() {
                        let props = [
                            val("label", tr!("Reset")),
                            val("size", "sm"),
                            val("variant", "ghost"),
                        ];
                        page.put("button", &format!("preference-no-{}", s.key), &props);
                    }
                    let props = [val("label", tr!("Choose…")), val("size", "sm")];
                    page.put("button", &id, &props);
                }
                Control::Font { size, category } => {
                    let mut props = vec![
                        val("family", value),
                        val("size", self.get(size)),
                        val("parts", "search size preview"),
                        val("label", s.label),
                        val("class", "w-44 shrink-0"),
                    ];
                    if !category.is_empty() {
                        props.push(val("category", category));
                    }
                    page.put("font-well", &id, &props);
                }
                Control::Hidden => {}
            },
        );
    }

    fn ask_folder(&mut self, key: &'static str, out: &SharedOut) {
        self.asks = Some(key);
        let mut props = vec![
            val("mode", "folder"),
            val("title", tr!("Choose a Folder")),
            val("parent", WINDOW),
        ];
        let now = self.folder(key);
        props.extend(now.map(|f| val("folder", f.to_string_lossy())));
        out.batch(|em| em.upsert("file-dialog", ASK, &props));
    }

    /// To be called with all events of the app. Unless it is [`Heard::Nothing`], it was handled.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> Heard {
        let value = get(props, "value").unwrap_or_default();
        match (id, kind) {
            (WINDOW, "close") => self.close(out),
            (WINDOW, "activate") => {
                let mut page = Page::new(());
                page.focus(BODY, get(props, "seat").unwrap_or_default());
                page.send(out);
            }
            (WINDOW, "configure") => {
                let is_vertical = get(props, "direction") == Some("vertical");
                if std::mem::replace(&mut self.is_vertical, is_vertical) != is_vertical {
                    let size = self.size();
                    out.batch(|em| em.patch("app-window", WINDOW, &size));
                } else if let (Some(width), Some(height)) =
                    (get(props, "width"), get(props, "height"))
                {
                    let size = [val("width", width), val("height", height)];
                    out.batch(|em| em.patch("app-window", WINDOW, &size));
                }
            }
            (BODY, "keydown") => {
                let has_command = has(props, "mod-ctrl") || has(props, "mod-meta");
                match get(props, "key") {
                    Some("Escape") => self.close(out),
                    Some("w" | "W") if has_command => self.close(out),
                    _ => return Heard::Nothing,
                }
            }
            (ASK, "select" | "close") => {
                out.batch(|em| em.destroy("file-dialog", ASK));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                if let (Some(key), Some(path)) = (self.asks.take(), path) {
                    return self.change(key, path, out);
                }
            }
            (WINDOW | BODY | ASK, _) => {}
            _ => return self.event_of_one(kind, id, value, props, out),
        }
        Heard::Window
    }

    fn event_of_one(
        &mut self,
        kind: &str,
        id: &str,
        value: &str,
        props: &[Prop],
        out: &SharedOut,
    ) -> Heard {
        let Some(name) = id.strip_prefix("preference-") else {
            return Heard::Nothing;
        };
        if let Some(s) = self.find(name) {
            if kind != "change" {
                return Heard::Nothing;
            }
            let is_first = !self.known.contains(&s.key);
            if is_first {
                self.known.push(s.key);
            }
            self.values.insert(s.key, value.to_owned());
            self.draw(out);
            return Heard::Changed {
                key: s.key,
                is_first,
            };
        }
        let of = |start| name.strip_prefix(start).and_then(|key| self.find(key));
        if let Some(s) = of("in-") {
            return match (kind, s.control) {
                ("change", Control::Font { size, .. }) => self.change_font(s.key, size, props, out),
                // It is saved once someone has typed all of the size.
                ("input", Control::Font { .. }) => Heard::Window,
                ("change", _) => self.change(s.key, get(props, "checked").unwrap_or(value), out),
                ("press", Control::Folder(_)) => {
                    self.ask_folder(s.key, out);
                    Heard::Window
                }
                _ => Heard::Nothing,
            };
        }
        match of("no-").filter(|_| kind == "press") {
            Some(s) => self.change(s.key, "", out),
            None => Heard::Nothing,
        }
    }

    /// These are two settings, but the app only hears about one of them.
    fn change_font(
        &mut self,
        key: &'static str,
        size: &'static str,
        props: &[Prop],
        out: &SharedOut,
    ) -> Heard {
        let mut heard = Heard::Window;
        for (name, key) in [("size", size), ("family", key)] {
            if let Some(value) = get(props, name).filter(|v| *v != self.get(key)) {
                heard = self.change(key, value, out);
            }
        }
        heard
    }

    fn change(&mut self, key: &'static str, value: &str, out: &SharedOut) -> Heard {
        self.set(key, value, out);
        Heard::Changed {
            key,
            is_first: false,
        }
    }
}

/// A path as people know it
fn from_home(path: &str) -> String {
    let home = folders::home();
    match path.strip_prefix(&*home.to_string_lossy()) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with(std::path::is_separator) && home.as_os_str().len() > 1 => {
            format!("~{rest}")
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::test_out;

    static CARDS: [Card; 2] = [
        Card {
            title: "",
            settings: &[
                setting(
                    "sort",
                    "name",
                    "Sort by",
                    "",
                    Control::Select(&[("name", "Name"), ("size", "Size")]),
                ),
                setting("first", "auto", "First day", "", Control::Field("Monday")).of("calendar"),
            ],
        },
        Card {
            title: "Files",
            settings: &[
                setting("folder", "", "Folder", "", Control::Folder("Downloads")),
                setting(
                    "ask",
                    "true",
                    "Ask first",
                    "Before something is deleted",
                    Control::Switch,
                ),
                setting("count", "20", "How many", "", Control::Select(&[])),
            ],
        },
    ];

    #[test]
    fn a_font() {
        static CARDS: [Card; 1] = [Card {
            title: "",
            settings: &[
                setting(
                    "font",
                    "",
                    "Font",
                    "",
                    Control::Font {
                        size: "font-size",
                        category: "monospace",
                    },
                ),
                setting("font-size", "14", "", "", Control::Hidden),
            ],
        }];
        let (out, take) = test_out();
        let mut s = Settings::new(crate::here!(), "notes", "org.byo.Notes", "Notes", &CARDS);
        s.start(&out);
        assert!(take().contains("key=font-size default=14"));
        s.show("", &out);
        let said = take();
        assert!(
            said.contains("+font-well preference-in-font family=\"\" size=14"),
            "{said}"
        );
        assert!(!said.contains("preference-in-font-size"), "{said}");
        let mut send =
            |kind: &str, props: &[Prop]| s.event(kind, "preference-in-font", props, &out);
        let props = [val("family", "Hack"), val("size", "16")];
        assert_eq!(send("input", &props), Heard::Window);
        assert!(take().is_empty());
        let changed = |key| Heard::Changed {
            key,
            is_first: false,
        };
        assert_eq!(send("change", &props), changed("font"));
        let said = take();
        assert!(said.contains(".set preference-font value=Hack type=string"));
        assert!(
            said.contains(".set preference-font-size value=16"),
            "{said}"
        );
        let props = [val("family", "Hack"), val("size", "18")];
        assert_eq!(send("change", &props), changed("font-size"));
        assert_eq!(send("change", &props), Heard::Window);
    }

    #[test]
    fn a_window() {
        let (out, take) = test_out();
        let mut s =
            Settings::new(crate::here!(), "notes", "org.byo.Notes", "Notes", &CARDS).with_own(50);
        s.start(&out);
        let said = take();
        assert!(
            said.contains("+setting preference-sort domain=notes key=sort default=name"),
            "{said}"
        );
        assert!(said.contains("domain=calendar key=first"), "{said}");
        let is_first = |is_first| Heard::Changed {
            key: "sort",
            is_first,
        };
        assert_eq!(
            s.event("change", "preference-sort", &[val("value", "size")], &out),
            is_first(true)
        );
        assert_eq!(
            s.event("change", "preference-sort", &[val("value", "name")], &out),
            is_first(false)
        );
        // Nothing is shown before someone wants to see it.
        assert!(take().is_empty());

        s.show("", &out);
        let said = take();
        assert!(
            said.contains("+app-window preferences title=\"Notes Settings\""),
            "{said}"
        );
        assert!(!said.contains("parent=") && said.contains("+view preferences-own"));
        assert!(said.contains("+select preference-in-sort"), "{said}");
        assert!(said.contains("note=Downloads"), "{said}");
        assert!(said.contains("+form-group preferences-card-1"), "{said}");
        assert_eq!(
            s.event(
                "change",
                "preference-in-sort",
                &[val("value", "size")],
                &out
            ),
            is_first(false)
        );
        let said = take();
        assert!(said.contains(".set preference-sort value=size"), "{said}");
        assert!(!said.contains("preference-in-ask"), "{said}");
        s.event(
            "change",
            "preference-in-ask",
            &[val("checked", "false")],
            &out,
        );
        assert!(!s.is("ask"));

        s.offer("count", [("5", "Five"), ("a=b", "Never")], &out);
        let said = take();
        assert!(said.contains("5=Five") && !said.contains("Never"), "{said}");
        assert_eq!(s.number("count"), 20.0);
        s.event("change", "preference-count", &[val("value", "many")], &out);
        assert_eq!(s.number("count"), 20.0);

        s.event("press", "preference-in-folder", &[], &out);
        assert!(take().contains("+file-dialog preferences-ask mode=folder"));
        s.event("select", "preferences-ask", &[val("paths", "/")], &out);
        assert_eq!(s.folder("folder"), Some("/".into()));
        assert!(take().contains("+button preference-no-folder"));
        s.event("press", "preference-no-folder", &[], &out);
        assert_eq!(s.folder("folder"), None);

        assert_eq!(
            s.event("keydown", "preferences-body", &[val("key", "a")], &out),
            Heard::Nothing
        );
        assert_eq!(
            s.event("keydown", "preferences-body", &[val("key", "Escape")], &out),
            Heard::Window
        );
        assert!(!s.is_open());
        s.show("", &out);
        take();
        // Rows that go from top to bottom are as long, so it is that high.
        let size = [val("width", "480"), val("height", "300")];
        let turned = [size.to_vec(), vec![val("direction", "vertical")]].concat();
        s.event("configure", "preferences", &turned, &out);
        let said = take();
        assert!(
            said.contains("height=480 min-height=480 max-height=480"),
            "{said}"
        );
        assert!(said.contains("min-width=360 ~max-width"), "{said}");
        s.event("configure", "preferences", &turned, &out);
        assert!(take().contains("@app-window preferences width=480 height=300"));
        s.event("configure", "preferences", &size, &out);
        assert!(take().contains("max-width=480"));
        // It comes to the front.
        s.show("c:s", &out);
        let said = take();
        assert!(
            said.contains(".activate preferences seat=c:s") && !said.contains("+app-window"),
            "{said}"
        );
        let w = [val("key", "w"), flag("mod-meta")];
        assert_eq!(
            s.event("keydown", "preferences-body", &w, &out),
            Heard::Window
        );
        assert!(take().contains("-app-window preferences"));
        assert_eq!(s.event("press", "something", &[], &out), Heard::Nothing);
    }
}
