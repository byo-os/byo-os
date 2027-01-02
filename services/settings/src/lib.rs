//! Settings for everyone, similar to `defaults` on a Mac: each has a domain and a key, and is in
//! a file that people can edit, too. See `SETTINGS.md`.

mod colors;
mod command;
mod images;
mod store;
mod themes;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use byo::pipes::Io;
use byo::screens::{self, Screen, Screens, Wanted};
use byo::{Command, Prop};
use byo_kit::formats::{self, Formats};
use byo_kit::language;
use byo_kit::native;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::watch::Watch;

use store::{Domain, Edit, Setting, Store, kind_of};
use themes::{APP_ACCENTS, Themes};

/// Domains that everyone sees as an object: its type, and what it is called
const OBJECTS: [(&str, &str, &str); 4] = [
    ("appearance", "appearance", "look"),
    ("keys", "key-bindings", "keys"),
    ("display", "display-settings", "display"),
    ("region", formats::OBSERVED, "region"),
];

/// The key in the domain `display` for where screens are, and so on. Each has an object for it.
const SCREENS: &str = "screens";

/// What this runs on, in the domain `appearance`: `auto`, `desktop` or `phone`. It is about the main screen. The others have
/// it in [`SCREENS`]. See `PHONES.md`.
const DEVICE: &str = "device";

/// Screens whose shorter side is less than that are those of phones.
const PHONE_WIDTH: f64 = 500.0;

/// If an app has a window of another platform, how large that is says nothing about the device, unless this is `auto`. That is
/// for platforms where a window is as large as the screen, such as iOS.
const DEVICE_THERE: &str = "BYO_DEVICE";

/// What a screen is used as, if nobody has chosen that. There is nothing for a desktop.
fn usual_device(screen: &Screen) -> Option<&'static str> {
    let is_window_there = screen.is_window && screen.of.is_some();
    if is_window_there && std::env::var_os(DEVICE_THERE).is_none_or(|d| d != "auto") {
        return None;
    }
    // Old monitors show 640 × 480, and so do others if each pixel is as large as several. Phones have their display built in, and
    // it is high.
    let is_coarse = screen.mode.is_some() || screen.pixel_size > 1.0;
    let is_monitor = is_coarse && !screen.key().starts_with("dsi") && screen.is_wide();
    let whole = screen.whole();
    let is_small = whole.width.min(whole.height) < PHONE_WIDTH;
    (is_small && !is_monitor).then_some("phone")
}

/// Which keys people are used to
const STYLE: &str = "style";
/// Whether Tab goes to buttons and other controls, too
const NAVIGATION: &str = "keyboard-navigation";

enum Input {
    Commands(Vec<Command>),
    /// Someone has written to a file.
    Changed,
    /// Nobody says anything any more.
    End,
}

/// Where a program writes down who may get what people say or write. It asks them itself, in its own window, so nobody else
/// can add something to it.
const ALLOWED: &str = "allowed";
const ASKS: [(&str, &str); 2] = [("dictation", "dictation"), ("writing-tools", "assistant")];

/// Whether the object `id` belongs to the program that asks people about that domain
fn is_of(id: &str, domain: &str) -> bool {
    let client = id.split(':').next().unwrap_or_default();
    match ASKS.iter().find(|(of, _)| *of == domain) {
        Some((_, asks)) => *asks == client,
        None => true,
    }
}

/// Whether there is a line in `new` that wasn't in `old`
fn has_more(new: &str, old: &str) -> bool {
    new.lines().any(|line| !old.lines().any(|o| o == line))
}

/// A `setting` object of someone who wants to know a value
#[derive(Default)]
struct Wish {
    props: Vec<Prop>,
    /// What they were told, and whether someone had chosen that, or `None` if it hasn't happened yet
    told: Option<(Option<Setting>, bool)>,
}

/// A `settings-domain` object
struct Listed {
    id: String,
    version: u64,
    domain: Domain,
}

struct Settings {
    out: SharedOut,
    store: Store,
    themes: Themes,
    /// The props of each object, as they were sent
    shown: [Vec<Prop>; OBJECTS.len()],
    /// The same for those of themes, by their types and IDs
    shown_themes: BTreeMap<(&'static str, String), Vec<Prop>>,
    /// What people have decided about each screen
    shown_screens: BTreeMap<String, Vec<Prop>>,
    wishes: BTreeMap<String, Wish>,
    /// Which screens there are, to know which of them are phones
    screens: Screens,
    /// What people have chosen in the system that our apps run in, if the compositor there says it
    around: Vec<Prop>,
    /// Whether there is a key to turn one of them
    has_turn: bool,
    changes: u64,
    /// By their names
    listed: BTreeMap<String, Listed>,
    /// How many there were, for their IDs
    count: u64,
    /// The version of the store that these are from
    listed_from: Option<u64>,
}

/// Whether icons in toolbars keep their colors (`own`) or have the accent color (`accent`), or `auto`
const ICON_COLORS: &str = "icon-colors";

/// Say what `auto` means for these two: without an accent color that someone has chosen, everything has its own colors.
/// `is_chosen` is what the theme knows about that, if it has accent colors, and `has_one` whether apps have the same
/// color as everything else then, as without a theme. In `appearance`, `app-accents` is a flag then.
fn settle_accents(props: &mut Vec<Prop>, is_chosen: Option<bool>, has_one: bool) {
    let is_chosen = is_chosen
        .unwrap_or_else(|| get(props, "accent").is_some_and(|accent| accent != "multicolor"));
    let has_app_accents = match get(props, APP_ACCENTS) {
        Some("on") => true,
        Some("off") => false,
        Some("multicolor") => !is_chosen,
        _ => !is_chosen && !has_one,
    };
    let icons = match get(props, ICON_COLORS) {
        Some("own") => "own",
        Some("accent") => "accent",
        _ if is_chosen => "accent",
        _ => "own",
    };
    props.retain(|p| ![APP_ACCENTS, ICON_COLORS].contains(&p.key()));
    props.extend(has_app_accents.then(|| flag(APP_ACCENTS)));
    props.push(val(ICON_COLORS, icons));
}

impl Wish {
    fn of(&self, name: &str) -> &str {
        get(&self.props, name).unwrap_or_default()
    }

    /// The domain is that of whoever asks, if they don't say it.
    fn domain<'a>(&'a self, id: &'a str) -> &'a str {
        match self.of("domain") {
            "" => id.split_once(':').map_or(id, |(client, _)| client),
            domain => domain,
        }
    }
}

impl Settings {
    fn new(out: SharedOut, store: Store, themes: Themes) -> Self {
        Self {
            out,
            store,
            themes,
            shown: Default::default(),
            shown_themes: BTreeMap::new(),
            shown_screens: BTreeMap::new(),
            wishes: BTreeMap::new(),
            screens: Screens::default(),
            around: Vec::new(),
            has_turn: false,
            changes: 0,
            listed: BTreeMap::new(),
            count: 0,
            listed_from: None,
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.observe("setting")?;
            em.observe("screen")?;
            em.observe(native::TYPE)?;
            em.handle("setting?set")?;
            em.handle("setting?unset")?;
            for (_, kind, _) in OBJECTS {
                em.handle(&format!("{kind}?set"))?;
            }
            // As on a Mac
            em.upsert("shortcut", "navigation", &[val("keys", "Ctrl+F7")])?;
            // Those who ask for whole domains ask this.
            em.upsert("settings", "all", &[])
        });
    }

    /// A phone in a window on another desktop, which nobody can turn with their hands
    fn simulated_phone(&self) -> Option<&Screen> {
        let mut all = self.screens.iter();
        all.find(|s| s.is_window && s.is_phone())
    }

    fn show_turn(&mut self) {
        let has_turn = self.simulated_phone().is_some();
        if has_turn != std::mem::replace(&mut self.has_turn, has_turn) {
            self.out.batch(|em| match has_turn {
                true => em.upsert("shortcut", "turn", &[val("keys", "Ctrl+Shift+F7")]),
                false => em.destroy("shortcut", "turn"),
            });
        }
    }

    /// Turn a screen, or have it follow how it is held: `.turn settings:screen-dsi-1 to=landscape-left`, `to=auto` or
    /// `by=left`. `key` is what the screen is called.
    fn turn(&mut self, key: &str, props: &[Prop]) {
        let screen = self.screens.iter().find(|s| s.key() == key);
        let new = match (get(props, "to"), get(props, "by"), screen) {
            (Some("auto"), ..) => None,
            (Some(to), ..) => match screens::orientation(to) {
                Some(to) => Some(to),
                None => return,
            },
            (None, Some(by @ ("left" | "right")), Some(screen)) => {
                let now = screen.orientation.as_deref();
                Some(screens::turned(now, screen.is_wide(), by == "left"))
            }
            _ => return,
        };
        let lines = self.store.get("display", SCREENS).map(|s| s.value);
        let mut all = Wanted::parse_all(&lines.unwrap_or_default());
        let at = all.iter().rposition(|w| w.name == key);
        let at = at.unwrap_or_else(|| {
            all.push(Wanted {
                name: key.to_owned(),
                ..Wanted::default()
            });
            all.len() - 1
        });
        all[at].orientation = new.map(str::to_owned);
        let is_empty = |w: &Wanted| {
            let nothing = Wanted {
                name: w.name.clone(),
                ..Wanted::default()
            };
            *w == nothing
        };
        if is_empty(&all[at]) {
            all.remove(at);
        }
        let lines: Vec<String> = all.iter().map(Wanted::to_string).collect();
        let new = (!lines.is_empty()).then(|| Setting::new("list", lines.join("\n")));
        if let Err(e) = self.store.set("display", SCREENS, new) {
            tracing::warn!("{e}");
        }
    }

    /// Tell everyone what is different.
    fn show(&mut self) {
        self.show_turn();
        for (i, (domain, kind, id)) in OBJECTS.into_iter().enumerate() {
            let mut all = self.store.all(domain);
            if domain == "appearance" {
                all.retain(|(key, setting)| !themes::is_up_to_theme(key, &setting.value));
            }
            // What is only built in counts less than what a theme says about icons.
            let is_own = |key: &str| {
                !matches!(key, "icon-theme" | "symbol-theme") || self.store.is_written(domain, key)
            };
            let own = all.iter().map(|(key, _)| key).filter(|key| is_own(key));
            let own: Vec<String> = own.cloned().collect();
            let mut props: Vec<_> = all
                .into_iter()
                .filter_map(|(key, setting)| {
                    let is_prop = key.starts_with(|c: char| c.is_ascii_alphabetic());
                    match (setting.kind, setting.value.as_str()) {
                        _ if !is_prop || key.contains('.') => None,
                        ("bool", "true") => Some(Prop::flag(key)),
                        ("bool", _) => None,
                        (_, value) => Some(val(&key, value)),
                    }
                })
                .collect();
            let mut page = Page::new(());
            match domain {
                "appearance" => {
                    self.take_scheme(&mut props);
                    self.show_theme(&mut props, &own, &mut page);
                    self.take_accent(&mut props);
                    self.show_device(&mut props);
                    self.show_direction(&mut props);
                }
                "keys" => {
                    // Unless it is a flag, it would only be there if it is a mistake.
                    props.retain(|p| p.key() != NAVIGATION && p.key() != STYLE);
                    props.extend(self.key_style().map(|style| val(STYLE, style)));
                    props.extend(self.navigates_controls().then(|| flag(NAVIGATION)));
                }
                "display" => {
                    let screens = get(&props, SCREENS).unwrap_or_default().to_owned();
                    props.retain(|p| p.key() != SCREENS);
                    self.show_screens(&screens, &mut page);
                }
                // What is usual there is already in it, so that nobody else has to know that.
                "region" => {
                    let (country, chosen) = Formats::choose(&props, formats::system());
                    let languages = language::wanted(get(&props, "language").unwrap_or_default());
                    // What a language that isn't complete doesn't have depends on the country.
                    let languages = language::with_instead(languages, &country);
                    // What we say ourselves. Tests run at the same time, and see English.
                    if !cfg!(test) {
                        byo_kit::localized::set(&languages);
                    }
                    // How numbers look depends on the language, too, so whoever shows them finds out.
                    let own = ["numbers", "digits", "short-date"].map(|key| {
                        let chosen = get(&props, key).filter(|v| !matches!(*v, "" | "auto"))?;
                        Some(val(key, chosen))
                    });
                    props = chosen.props(&country);
                    props.extend(own.into_iter().flatten());
                    props.push(val("language", languages.join(" ")));
                    // At which side windows begin, for those who compute places
                    let writing = self.writing(languages.first().map_or("", |l| l));
                    props.extend(writing.map(|w| val("writing", w)));
                }
                _ => {}
            }
            if props != self.shown[i] {
                page.put(kind, id, &props);
                self.shown[i] = props;
            }
            // Everything that is about the look at once, so nobody sees only half of it
            page.send(&self.out);
        }
        for (id, wish) in &mut self.wishes {
            let (domain, key) = (wish.domain(id), wish.of("key"));
            let found = (
                self.store.get(domain, key),
                self.store.is_written(domain, key),
            );
            if wish.told.as_ref() == Some(&found) {
                continue;
            }
            let mut props = Vec::new();
            match &found.0 {
                Some(setting) => {
                    props.push(val("value", &*setting.value));
                    props.push(val("type", setting.kind));
                }
                None => props.extend(get(&wish.props, "default").map(|d| val("value", d))),
            }
            // Nobody has chosen what is only built in, either.
            props.extend((!found.1).then(|| flag("unset")));
            let seq = self.changes;
            self.changes += 1;
            self.out.batch(|em| em.event("change", seq, id, &props));
            wish.told = Some(found);
        }
        self.show_domains();
    }

    /// If nobody has chosen, it is as in other systems with such keys.
    fn navigates_controls(&self) -> bool {
        let chosen = self.store.get("keys", NAVIGATION);
        match chosen.filter(|c| c.kind == "bool") {
            Some(chosen) => chosen.value == "true",
            None => self.key_style().is_none_or(|style| style != "mac"),
        }
    }

    /// In another system, keys are what people are used to there, too.
    fn key_style(&self) -> Option<String> {
        let around = get(&self.around, "keys").filter(|_| !self.store.is_written("keys", STYLE));
        around
            .map(str::to_owned)
            .or_else(|| self.store.get("keys", STYLE).map(|s| s.value))
    }

    fn switch_navigation(&mut self) {
        let is_on = !self.navigates_controls();
        let new = Setting::new("bool", if is_on { "true" } else { "false" });
        if let Err(e) = self.store.set("keys", NAVIGATION, Some(new)) {
            tracing::warn!("{e}");
        }
    }

    /// What a screen is used as, or nothing for a desktop. This is the only place that decides it. `wanted` is what someone
    /// has chosen for it.
    fn device_of(&self, screen: &Screen, wanted: Option<&Wanted>) -> Option<&'static str> {
        // Those who only know of one device change this one, so it counts more.
        let is_main = self.screens.main().is_some_and(|m| m.id == screen.id);
        let of_main = self.store.get("appearance", DEVICE).filter(|_| is_main);
        let of_main = of_main.map(|setting| setting.value);
        let own = wanted.and_then(|w| w.device.clone());
        for chosen in of_main.into_iter().chain(own) {
            match screens::device(&chosen) {
                None if chosen == "desktop" => return None,
                None => {}
                device => return device,
            }
        }
        usual_device(screen)
    }

    /// Nobody else has to know that there is something else than a desktop.
    fn show_device(&self, props: &mut Vec<Prop>) {
        let chosen = self.store.get("display", SCREENS).map(|s| s.value);
        let chosen = Wanted::parse_all(&chosen.unwrap_or_default());
        let device = match self.screens.main() {
            Some(main) => {
                let own = chosen.iter().rfind(|w| w.name == main.key());
                self.device_of(main, own)
            }
            None => get(props, DEVICE).and_then(screens::device),
        };
        props.retain(|p| p.key() != DEVICE);
        props.extend(device.map(|d| val(DEVICE, d)));
    }

    /// The language, and whether it is written from right to left or from top to bottom, so that rows are, too.
    fn show_direction(&self, props: &mut Vec<Prop>) {
        let chosen = self.store.get("region", "language").map(|s| s.value);
        let chosen = chosen.filter(|c| !matches!(c.trim(), "" | "auto"));
        let is_chosen = chosen.is_some();
        let languages = language::wanted(&chosen.unwrap_or_default());
        props.retain(|p| !matches!(p.key(), "direction" | "writing"));
        let is_rtl = languages.first().is_some_and(|l| language::is_rtl(l));
        // The last one is still a beta, so people can try it with any language, or go without it.
        let first = languages.first().map_or("", |l| l);
        let writing = self.writing(first);
        let direction = match (writing.is_some(), is_rtl) {
            (true, _) => Some("vertical"),
            (_, true) => Some("rtl"),
            _ => None,
        };
        props.extend(direction.map(|d| val("direction", d)));
        props.extend(writing.map(|w| val("writing", w)));
        props.retain(|p| p.key() != "language");
        // Otherwise, it is that of the system, which everyone knows.
        let first = languages.into_iter().next().filter(|_| is_chosen);
        props.extend(first.map(|l| val("language", l)));
    }

    /// Where the next line is if interfaces in this language go from top to bottom, unless they don't
    fn writing(&self, language: &str) -> Option<&'static str> {
        let of_language = match language::is_from_right_in_columns(language) {
            true => "vertical-rl",
            false => "vertical-lr",
        };
        match self.store.get("region", "vertical").map(|s| s.value) {
            Some(chosen) if chosen == "always" => Some(of_language),
            Some(chosen) if chosen == "vertical-rl" => Some("vertical-rl"),
            Some(chosen) if chosen == "vertical-lr" => Some("vertical-lr"),
            Some(chosen) if chosen == "never" => None,
            _ => language::is_vertical(language).then_some(of_language),
        }
    }

    /// In another system, everything is as dark as there, and on e-ink it is light, unless someone has chosen something else.
    fn take_scheme(&self, props: &mut Vec<Prop>) {
        let key = "color-scheme";
        let is_paper = self.screens.main().is_some_and(|s| s.is_paper);
        let around = get(&self.around, key).or(is_paper.then_some("light"));
        let around = around.filter(|_| !self.store.is_written("appearance", key));
        if let Some(scheme) = around {
            props.retain(|p| p.key() != key);
            props.push(val(key, scheme));
        }
    }

    /// The same for the accent color, which fits what the system draws. A theme has its own.
    fn take_accent(&self, props: &mut Vec<Prop>) {
        let is_free = |key: &str| !self.store.is_written("appearance", key);
        let around = get(&self.around, "accent").filter(|_| is_free("accent"));
        if let Some(accent) = around.filter(|_| get(props, "theme").is_none()) {
            props.retain(|p| {
                p.key() != "accent" && (p.key() != APP_ACCENTS || !is_free(APP_ACCENTS))
            });
            props.push(val("accent", accent));
        }
    }

    /// What the theme has to say about the appearance, and its other objects. `own` are the keys that are chosen.
    fn show_theme(&mut self, props: &mut Vec<Prop>, own: &[String], page: &mut Page) {
        if let Some(new) = get(props, "theme").and_then(themes::renamed) {
            props.retain(|p| p.key() != "theme");
            props.push(Prop::val("theme", new));
        }
        // What someone has chosen for each theme is in its own object.
        let (chosen, rest): (Vec<Prop>, Vec<Prop>) = std::mem::take(props)
            .into_iter()
            .partition(|p| p.key().starts_with("colors-") || p.key().starts_with("saved-colors-"));
        *props = rest;
        let of = |kind: &str, id: &str| get(&chosen, &format!("{kind}-{id}")).unwrap_or_default();
        let id = get(props, "theme").unwrap_or_default().to_owned();
        let accent = get(props, "theme-accent").unwrap_or_default().to_owned();
        let theme = self.themes.get(&id).map(|theme| {
            let colored = theme.with_colors(of("colors", &id));
            let mut theme = colored.unwrap_or_else(|| theme.clone());
            theme.choose(of("colors", &id), &accent);
            theme
        });
        // Without one, an app looks like others on its platform, unless people want our look.
        let is_ours = theme.is_some() || get(props, "look") == Some("byo");
        let has_platform = !is_ours && get(&self.around, "theme").is_some();
        let platform = || self.themes.platform(&self.around);
        let theme = theme.or_else(|| has_platform.then(platform)?);
        let listed = self.themes.iter().map(|(id, theme)| {
            let (colors, saved) = (of("colors", id), of("saved-colors", id));
            theme.listed_with(id, &accent, colors, saved)
        });
        let mut new: BTreeMap<_, _> = listed.chain(self.themes.standard()).collect();
        let named = theme.as_ref().filter(|_| !has_platform);
        let is_chosen = named.and_then(|t| t.has_chosen_accent(&accent));
        let has_one = named.is_none_or(|t| t.has_one_accent());
        settle_accents(props, is_chosen, has_one);
        if let Some(theme) = theme {
            let has_contrast = get(props, "contrast") == Some("high");
            new.extend(theme.objects(&accent, has_contrast));
            if byo_kit::props::has(props, APP_ACCENTS) {
                let base = self.themes.get(&id).unwrap_or(&theme);
                new.extend(base.accent_objects(&theme, has_contrast));
            }
            theme.apply(props, own);
        }
        // Ours has no name. It also counts if the file isn't there any more.
        if self.themes.get(&id).is_none() {
            props.retain(|p| p.key() != "theme");
        }
        // A title bar already says what a dialog is about. Themes only know what they recommend.
        let title = ("skin", "skin-sheet-title".to_owned());
        if get(props, "sheet-look") == Some("window") {
            let hidden = || vec![val("name", "sheet-title"), val("class", "hidden")];
            new.entry(title).or_insert_with(hidden);
        }
        for (kind, id) in self.shown_themes.keys() {
            if !new.contains_key(&(*kind, id.clone())) {
                page.remove(kind, id);
            }
        }
        for (object, props) in &new {
            if self.shown_themes.get(object) != Some(props) {
                page.put(object.0, &object.1, props);
            }
        }
        self.shown_themes = new;
    }

    fn show_screens(&mut self, text: &str, page: &mut Page) {
        let mut new = BTreeMap::new();
        let mut all = Wanted::parse_all(text);
        for screen in &self.screens {
            let own = all.iter().rposition(|w| w.name == screen.key());
            let device = self.device_of(screen, own.map(|i| &all[i]));
            let device = device.map(str::to_owned);
            match own {
                Some(i) => all[i].device = device,
                // The compositor has to know it, too.
                None if device.is_some() => all.push(Wanted {
                    name: screen.key().to_owned(),
                    device,
                    ..Wanted::default()
                }),
                None => {}
            }
        }
        for screen in all {
            let mut props = vec![val("name", &*screen.name)];
            if let Some((x, y)) = screen.at {
                props.extend([val("x", x.to_string()), val("y", y.to_string())]);
            }
            props.extend(screen.scale.map(|s| val("scale", s.to_string())));
            props.extend(screen.is_main.then(|| flag("main")));
            props.extend(screen.device.map(|d| val(DEVICE, d)));
            props.extend(screen.cutout.map(|c| val("cutout", c.to_prop())));
            props.extend(screen.orientation.map(|o| val("orientation", o)));
            props.extend(screen.hdr.map(|h| val("hdr", h)));
            props.extend(screen.mode.map(|m| val("mode", m)));
            props.extend(screen.depth.map(|d| val("depth", d.to_string())));
            new.insert(format!("screen-{}", screen.name), props);
        }
        for id in self
            .shown_screens
            .keys()
            .filter(|id| !new.contains_key(*id))
        {
            page.remove("screen-settings", id);
        }
        for (id, props) in &new {
            if self.shown_screens.get(id) != Some(props) {
                page.put("screen-settings", id, props);
            }
        }
        self.shown_screens = new;
    }

    /// There is an object for each domain, which has another version if anything in it changes.
    fn show_domains(&mut self) {
        if self.listed_from == Some(self.store.version()) {
            return;
        }
        self.listed_from = Some(self.store.version());
        let names: BTreeSet<String> = self.store.domains().into_iter().collect();
        self.listed.retain(|name, listed| {
            let is_there = names.contains(name);
            if !is_there {
                self.out
                    .batch(|em| em.destroy("settings-domain", &listed.id));
            }
            is_there
        });
        for name in names {
            let domain = self.store.domain(&name);
            let version = match self.listed.get(&name) {
                Some(old) if old.domain == domain => continue,
                Some(old) => old.version + 1,
                None => 0,
            };
            let id = self.listed.get(&name).map(|l| l.id.clone());
            let id = id.unwrap_or_else(|| {
                self.count += 1;
                format!("domain-{}", self.count)
            });
            let file = self.store.file(&name).unwrap_or_default();
            let mut props = vec![
                val("name", &*name),
                val("version", version.to_string()),
                val("path", file.to_string_lossy()),
            ];
            props.extend(domain.own.is_some().then(|| flag("own")));
            props.extend(domain.mistake.as_ref().map(|m| val("mistake", &**m)));
            self.out
                .batch(|em| em.upsert("settings-domain", &id, &props));
            let listed = Listed {
                id,
                version,
                domain,
            };
            self.listed.insert(name, listed);
        }
    }

    /// `?read` and `?edit` for whole domains, see `SETTINGS.md`
    fn answer(&mut self, kind: &str, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let domain = get(props, "domain").ok_or("there is no domain")?;
        if kind == "read" {
            let found = self.store.domain(domain);
            let mut answer = vec![
                val("base", found.base),
                val("global", found.global.join("\n")),
            ];
            answer.extend(found.own.map(|o| val("own", o)));
            answer.extend(found.mistake.map(|m| val("mistake", m)));
            return Ok(answer);
        }
        let (before, after) = match get(props, "key") {
            None => {
                let text = get(props, "text").ok_or("there is neither a key nor a text")?;
                self.store.replace(domain, text, get(props, "was"))?
            }
            Some(key) => {
                let path = toml_edit::Key::parse(key).map_err(|e| e.to_string())?;
                let path: Vec<String> = path.iter().map(|k| k.get().to_owned()).collect();
                let edit = match (get(props, "to"), get(props, "value")) {
                    (Some(to), _) => Edit::Rename(to.to_owned()),
                    (None, Some(value)) => {
                        let value = value.parse::<toml_edit::Value>();
                        Edit::Put(value.map_err(|e| e.to_string())?)
                    }
                    (None, None) => Edit::Remove,
                };
                self.store.edit(domain, &path, edit)?
            }
        };
        Ok(vec![val("before", before), val("after", after)])
    }

    /// `.set theme value=light` for a `setting`
    fn set_wish(&mut self, id: &str, is_set: bool, props: &[Prop]) {
        let Some(wish) = self.wishes.get_mut(id) else {
            return;
        };
        let (domain, key) = (wish.domain(id).to_owned(), wish.of("key").to_owned());
        let old = self.store.get(&domain, &key);
        let before = old.as_ref().map_or(String::new(), |o| o.value.clone());
        let new = is_set.then(|| {
            let value = get(props, "value").unwrap_or_default();
            let kind = get(props, "type").and_then(kind_of);
            let default = get(&wish.props, "default").map(Setting::guess);
            // A text that looks like a number stays a text, also if someone has written it as a number elsewhere.
            let kind = kind.or(default.filter(|kind| *kind == "string"));
            let kind = kind.or(old.map(|o| o.kind)).or(default);
            Setting::new(kind.unwrap_or_else(|| Setting::guess(value)), value)
        });
        let is_more = new.as_ref().is_some_and(|n| has_more(&n.value, &before));
        if key == ALLOWED && is_more && !is_of(id, &domain) {
            tracing::warn!("{id} may not allow anything in {domain}");
            wish.told = None;
            return;
        }
        // They have shown it already.
        if new.is_some() {
            wish.told = Some((new.clone(), true));
        }
        if let Err(e) = self.store.set(&domain, &key, new) {
            tracing::warn!("{id}: {e}");
            wish.told = None;
        }
    }

    /// `.set settings:look color-scheme=light ~contrast` for one of our objects
    fn set_props(&mut self, id: &str, props: &[Prop]) {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some((domain, ..)) = OBJECTS.into_iter().find(|(.., i)| *i == id) else {
            return;
        };
        for prop in props {
            let (key, new) = match prop {
                // Of the message
                Prop::Value { key, .. } if key == "seat" => continue,
                Prop::Value { key, value } => {
                    (key, Some(Setting::new(Setting::guess(value), &**value)))
                }
                Prop::Boolean { key } => (key, Some(Setting::new("bool", "true"))),
                Prop::Remove { key } | Prop::Refer { key, .. } => (key, None),
            };
            if let Err(e) = self.store.set(domain, key, new) {
                tracing::warn!("{e}");
            }
        }
    }

    fn update(&mut self, input: Input) {
        let commands = match input {
            Input::Commands(commands) => commands,
            Input::End => return,
            Input::Changed => {
                self.themes.read();
                return self.store.read();
            }
        };
        for command in commands {
            if self.screens.apply(&command) {
                continue;
            }
            match command {
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } => match kind.as_str() {
                    "set" if self.wishes.contains_key(&*target) => {
                        self.set_wish(&target, true, &props);
                    }
                    "unset" => self.set_wish(&target, false, &props),
                    "set" => self.set_props(&target, &props),
                    "turn" => {
                        let id = target.rsplit(':').next().unwrap_or(&target);
                        if let Some(key) = id.strip_prefix("screen-") {
                            self.turn(key, &props);
                        }
                    }
                    _ => {}
                },
                Command::Upsert { kind, id, props } if kind == "setting" => {
                    let old = self.wishes.remove(&*id);
                    let is_same = old.as_ref().is_some_and(|o| o.props == props);
                    let told = old.filter(|_| is_same).and_then(|o| o.told);
                    self.wishes.insert(id.to_string(), Wish { props, told });
                }
                Command::Patch { kind, id, props } if kind == "setting" => {
                    if let Some(wish) = self.wishes.get_mut(&*id) {
                        byo_kit::props::patch(&mut wish.props, props);
                        wish.told = None;
                    }
                }
                Command::Upsert { kind, props, .. } if kind == native::TYPE => self.around = props,
                Command::Patch { kind, props, .. } if kind == native::TYPE => {
                    byo_kit::props::patch(&mut self.around, props);
                }
                Command::Destroy { kind, .. } if kind == native::TYPE => self.around.clear(),
                Command::Destroy { kind, id } if kind == "setting" => {
                    self.wishes.remove(&*id);
                }
                Command::Request {
                    kind, seq, props, ..
                } => {
                    let answer = match kind.as_str() {
                        "read" | "edit" => self.answer(kind.as_str(), &props),
                        _ => Err("unhandled".into()),
                    };
                    let answer = answer.unwrap_or_else(|e| vec![val("error", e)]);
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
                Command::Event { kind, seq, id, .. } => {
                    if kind.as_str() == "activate" && &*id == "navigation" {
                        self.switch_navigation();
                    }
                    if kind.as_str() == "activate" && &*id == "turn" {
                        let phone = self.simulated_phone().map(|s| s.key().to_owned());
                        if let Some(phone) = phone {
                            self.turn(&phone, &[val("by", "left")]);
                        }
                    }
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &[]));
                }
                _ => {}
            }
        }
    }
}

fn watch(folders: [&[PathBuf]; 2], sender: Sender<Input>) -> Option<Watch> {
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    // Those of the person are the first ones. Something can be put there later.
    for folder in folders.iter().filter_map(|f| f.first()) {
        let _ = std::fs::create_dir_all(folder);
    }
    folders.into_iter().flatten().for_each(|f| watch.folder(f));
    Some(watch)
}

fn serve(io: Io, mut store: Store) {
    if let Err(e) = store.renew() {
        tracing::warn!("{e}");
    }
    let (sender, inputs) = mpsc::channel();
    let themes = Themes::new(Themes::usual_folders());
    let _watcher = watch([store.folders(), themes.folders()], sender.clone());
    let mut settings = Settings::new(SharedOut::new(io.output), store, themes);
    settings.start();
    settings.show();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        drop(sender.send(Input::End));
    });
    while let Ok(input) = inputs.recv() {
        if matches!(input, Input::Changed) {
            // Writing a file takes several steps.
            std::thread::sleep(Duration::from_millis(30));
        }
        for input in std::iter::once(input).chain(inputs.try_iter()) {
            if matches!(input, Input::End) {
                return;
            }
            settings.update(input);
        }
        settings.show();
    }
}

/// The daemon, or what someone has typed in a terminal
pub fn run(mut io: Io, args: Vec<String>) -> i32 {
    let store = Store::new(Store::usual_folders());
    if args.is_empty() {
        serve(io, store);
        return 0;
    }
    // The daemon notices when a file changes, so there is no need to talk to it.
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match command::run(store, &args) {
        Ok(text) => {
            let written = io.output.write_all(text.as_bytes());
            i32::from(written.and_then(|()| io.output.flush()).is_err())
        }
        Err(e) => {
            eprintln!("byo-settings: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    #[test]
    fn whose_accent_color_counts() {
        let settled_with = |props: &[Prop], is_chosen, has_one| {
            let mut props = props.to_vec();
            settle_accents(&mut props, is_chosen, has_one);
            let has_app_accents = props.contains(&flag(APP_ACCENTS));
            let icons = get(&props, ICON_COLORS).unwrap().to_owned();
            assert!(props.iter().filter(|p| p.key() == APP_ACCENTS).count() < 2);
            (has_app_accents, icons)
        };
        let settled = |props: &[Prop], is_chosen| settled_with(props, is_chosen, false);
        let (none, green) = (val("accent", "multicolor"), val("accent", "#22c55e"));
        let is = |has_app_accents, icons: &str| (has_app_accents, icons.to_owned());
        assert_eq!(settled(&[none.clone()], None), is(true, "own"));
        assert_eq!(settled(&[green.clone()], None), is(false, "accent"));
        // A theme knows it better.
        assert_eq!(settled(&[green.clone()], Some(false)), is(true, "own"));
        assert_eq!(settled(&[none.clone()], Some(true)), is(false, "accent"));
        // It can recommend one color for all apps, but that isn't what counts most.
        assert_eq!(settled_with(&[none.clone()], None, true), is(false, "own"));
        let kept = val(APP_ACCENTS, "multicolor");
        assert_eq!(
            settled_with(&[none.clone(), kept.clone()], None, true),
            is(true, "own")
        );
        // Someone who has kept that can still choose one color for everything.
        assert_eq!(settled(&[green.clone(), kept], None), is(false, "accent"));
        // All else can be wanted, too.
        let own = [green, val(APP_ACCENTS, "on"), val(ICON_COLORS, "own")];
        assert_eq!(settled(&own, None), is(true, "own"));
        let other = [none, val(APP_ACCENTS, "off"), val(ICON_COLORS, "accent")];
        assert_eq!(settled(&other, None), is(false, "accent"));
    }

    #[test]
    fn what_the_system_around_says_counts_unless_someone_chooses() {
        let folder = std::env::temp_dir().join(format!("byo-around-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let out = send("");
        assert!(out.contains("accent=multicolor color-scheme=dark"), "{out}");
        // Icons in toolbars keep their colors, as nobody has chosen anything here.
        let out = send("+native-widgets c:w types=button color-scheme=light accent=\"#3584e4\"");
        assert!(out.contains("color-scheme=light"), "{out}");
        assert!(
            out.contains("accent=\"#3584e4\"") && out.contains("icon-colors=own"),
            "{out}"
        );
        assert!(!out.contains(APP_ACCENTS), "{out}");
        // Keys are as people know them there, and so is what goes with that.
        let out = send("@native-widgets c:w keys=pc");
        assert!(
            out.contains("style=pc") && out.contains(NAVIGATION),
            "{out}"
        );
        assert!(send(".set settings:keys style=mac").contains("style=mac"));
        send(".set settings:keys ~style");
        send("@native-widgets c:w ~keys");
        assert!(send("@native-widgets c:w color-scheme=dark").contains("color-scheme=dark"));
        let out = send(".set settings:look color-scheme=light accent=\"#ff0000\"");
        assert!(
            out.contains("accent=\"#ff0000\" color-scheme=light"),
            "{out}"
        );
        assert!(send("-native-widgets c:w").is_empty());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn vertical_layout_is_up_to_people() {
        let folder = std::env::temp_dir().join(format!("byo-vertical-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        assert!(!send("").contains("direction="));
        let out = send(".set settings:region language=mn-Mong");
        assert!(out.contains("direction=vertical"), "{out}");
        assert!(out.contains("language=\"mn-Mong zh-Hans\""), "{out}");
        let out = send(".set settings:region locale=mn-MN");
        assert!(out.contains("language=\"mn-Mong mn\""), "{out}");
        let out = send(".set settings:region language=\"mn-Mong ja\"");
        assert!(out.contains("language=\"mn-Mong ja\""), "{out}");
        let out = send(".set settings:region vertical=never");
        assert!(
            out.contains("+appearance look") && !out.contains("direction="),
            "{out}"
        );
        send(".set settings:region language=en vertical=auto");
        let out = send(".set settings:region vertical=always");
        assert!(out.contains("direction=vertical"), "{out}");
        assert!(out.contains("writing=vertical-lr"), "{out}");
        let out = send(".set settings:region vertical=vertical-rl");
        assert_eq!(out.matches("writing=vertical-rl").count(), 2, "{out}");
        assert!(out.contains("writing=vertical-rl"), "{out}");
        // Nobody gets it because of Japanese alone, but it is in its order if someone wants it.
        let out = send(".set settings:region language=ja vertical=auto");
        assert!(!out.contains("direction=vertical"), "{out}");
        let out = send(".set settings:region vertical=always");
        assert!(out.contains("writing=vertical-rl"), "{out}");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn everyone_hears_about_what_they_asked_for() {
        let folder = std::env::temp_dir().join(format!("byo-settings-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let out = send("");
        assert!(out.contains("+appearance look accent="), "{out}");
        assert!(out.contains("+key-bindings keys style=mac"), "{out}");
        // There is nothing in it.
        assert!(!out.contains("display-settings"), "{out}");
        let out = send(".set settings:display scale=1.5 rendering=composited");
        let wanted = "+display-settings display rendering=composited scale=1.5";
        assert!(out.contains(wanted), "{out}");
        assert!(
            send(".set settings:region clock=12 temperature=f").contains("+region region country=")
        );
        let out = send(".set settings:region language=\"he pt_BR\"");
        assert!(out.contains("language=\"he pt-BR\""), "{out}");
        assert!(out.contains("direction=rtl"), "{out}");
        let out = send(".set settings:region language=mn-Mong");
        assert!(out.contains("direction=vertical"), "{out}");
        let out = send(".set settings:region ~clock clock=24");
        assert!(
            out.contains("clock=24") && out.contains("temperature=f"),
            "{out}"
        );
        let out = send(".set settings:display ~scale ~rendering");
        assert!(out.contains("+display-settings display"), "{out}");
        assert!(!out.contains("scale="), "{out}");
        send("+setting p:screens domain=display key=screens");
        let out =
            send(".set p:screens type=list value=\"dp-1 x=0 y=0 main\ndp-2 x=9 y=0 scale=2\"");
        assert!(
            out.contains("+screen-settings screen-dp-1 name=dp-1 x=0 y=0 main"),
            "{out}"
        );
        assert!(
            out.contains("+screen-settings screen-dp-2 name=dp-2 x=9 y=0 scale=2"),
            "{out}"
        );
        assert!(!out.contains("screens="), "{out}");
        let out = send(".set p:screens type=list value=\"dp-1 x=0 y=0 main\"");
        assert!(
            out.contains("-screen-settings screen-dp-2") && !out.contains("dp-1"),
            "{out}"
        );
        send(".unset p:screens -setting p:screens");
        let out = send(".set settings:look color-scheme=light reduced-motion seat=c:s");
        assert!(out.contains("color-scheme=light"), "{out}");
        assert!(
            out.contains(" reduced-motion ") && !out.contains("seat"),
            "{out}"
        );

        let out = send(
            "+setting dock:s key=size default=48 +setting a:x domain=dock key=size
             +setting a:look domain=appearance key=color-scheme",
        );
        assert!(out.contains("dock:s value=48 unset"), "{out}");
        assert!(out.contains("a:look value=light type=string"), "{out}");
        // Whoever changes it knows it.
        let out = send(".set dock:s value=64");
        assert!(out.contains("a:x value=64 type=number"), "{out}");
        assert!(!out.contains("dock:s"), "{out}");
        assert_eq!(send(".set dock:s value=64"), "");
        let out = send(".set look ~color-scheme");
        // That is only built in.
        assert!(out.contains("a:look value=dark type=string unset"), "{out}");
        assert!(!out.contains("dock"), "{out}");
        let out = send(".set dock:s value=many");
        assert!(
            out.contains("dock:s value=64"),
            "that isn't a number: {out}"
        );
        send("+setting p:colors domain=display key=colors default=auto");
        let out = send(".set settings:display colors=256 .set p:colors value=mono");
        assert!(out.contains("colors=mono"), "{out}");
        send(".unset p:colors -setting p:colors");
        let out = send("-setting a:x .unset dock:s");
        assert!(!out.contains("a:x"), "{out}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_who_asks_people_can_add_what_they_allowed() {
        let folder = std::env::temp_dir().join(format!("byo-allowed-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        send(
            "+setting dictation:a domain=dictation key=allowed default=\"\"
             +setting app:a domain=dictation key=allowed default=\"\"",
        );
        let out = send(".set app:a type=list value=evil");
        assert!(out.contains("app:a value=\"\""), "{out}");
        assert!(!out.contains("dictation:a"), "{out}");
        let out = send(".set dictation:a type=list value=\"one\\ntwo\"");
        assert!(out.contains("app:a value=\"one\\ntwo\""), "{out}");
        // Everyone can take something away.
        let out = send(".set app:a type=list value=two");
        assert!(out.contains("dictation:a value=two"), "{out}");
        let out = send(".set app:a type=list value=\"two\\nevil\"");
        assert!(!out.contains("dictation:a"), "{out}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_device_for_each_screen() {
        let folder = std::env::temp_dir().join(format!("byo-each-screen-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let has = |out: &str, part: &str| assert!(out.contains(part), "no {part} in {out}");
        // A desktop alone says nothing.
        let out = send("+screen c:dp-1 width=1000 height=600 main");
        assert!(
            !out.contains(" device=") && !out.contains("screen-settings"),
            "{out}"
        );
        // An old monitor is none, either.
        let out = send("+screen c:vga-1 width=640 height=480 mode=640x480@60");
        assert!(!out.contains("screen-settings"), "{out}");
        send("-screen c:vga-1");
        let out = send("+screen c:dsi-1 width=390 height=844 mode=390x844@60");
        has(
            &out,
            "+screen-settings screen-dsi-1 name=dsi-1 device=phone",
        );
        assert!(!out.contains("+appearance"), "{out}");
        // The other one is the main one now.
        let out = send("@screen c:dp-1 ~main @screen c:dsi-1 main");
        has(&out, "device=phone");
        assert!(!out.contains("screen-settings"), "{out}");

        send("+setting p:screens domain=display key=screens");
        let set = |lines: &str| format!(".set p:screens type=list value=\"{lines}\"");
        let out = send(&set(
            "dp-1 device=phone\\ndsi-1 device=desktop cutout=130,0,130,40",
        ));
        has(&out, "+screen-settings screen-dp-1 name=dp-1 device=phone");
        has(
            &out,
            "+screen-settings screen-dsi-1 name=dsi-1 cutout=\"130 0 130 40\"",
        );
        let looks = |out: &str| {
            let line = out.lines().find(|l| l.starts_with("+appearance look"));
            line.expect("the main one has changed").to_owned()
        };
        assert!(!looks(&out).contains(" device="), "{out}");
        // What there was before counts for the main one.
        let out = send(".set settings:look device=phone");
        has(&out, "name=dsi-1 device=phone cutout=");
        let out = send(".set settings:look device=auto");
        assert!(!looks(&out).contains(" device="), "{out}");
        let out = send(&set("dp-1 device=watch"));
        has(&out, "+screen-settings screen-dp-1 name=dp-1 device=watch");
        has(
            &out,
            "+screen-settings screen-dsi-1 name=dsi-1 device=phone",
        );
        let out = send("-screen c:dsi-1");
        has(&out, "-screen-settings screen-dsi-1");
        has(&out, "device=watch");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn small_windows_of_other_platforms_are_no_phones() {
        let device = |props: &str| {
            let mut screens = Screens::default();
            let line = format!("+screen c:s width=244 height=415 {props}");
            assert!(screens.apply(&parse(&line).unwrap()[0]));
            screens.iter().map(usual_device).next().unwrap()
        };
        assert_eq!(device("main window of=windows:w"), None);
        // One for all, as with `--phone`, and one that someone sees far away
        assert_eq!(device("main window"), Some("phone"));
        assert_eq!(device("of=remote:s"), Some("phone"));
    }

    /// A large screen stays a desktop if its pixels are made so large that only little fits.
    #[test]
    fn screens_with_large_pixels_are_no_phones() {
        let device = |props: &str| {
            let mut screens = Screens::default();
            assert!(screens.apply(&parse(&format!("+screen c:s main {props}")).unwrap()[0]));
            screens.iter().map(usual_device).next().unwrap()
        };
        assert_eq!(device("width=853 height=480 pixel-size=4"), None);
        assert_eq!(device("width=853 height=480"), Some("phone"));
        assert_eq!(device("width=390 height=844 pixel-size=2"), Some("phone"));
    }

    #[test]
    fn paper_is_light() {
        let folder = std::env::temp_dir().join(format!("byo-paper-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let out = send("+screen c:s width=800 height=600 main paper");
        assert!(out.contains("color-scheme=light"), "{out}");
        // Someone may still want it dark.
        let out = send(".set settings:look color-scheme=dark");
        assert!(out.contains("color-scheme=dark"), "{out}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_phone_is_turned() {
        let folder = std::env::temp_dir().join(format!("byo-turned-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let has = |out: &str, part: &str| assert!(out.contains(part), "no {part} in {out}");
        let out = send("+screen c:dsi-1 width=390 height=844 device=phone main");
        assert!(!out.contains("+shortcut turn"), "{out}");
        let out = send(".turn settings:screen-dsi-1 to=landscape");
        has(&out, "name=dsi-1 device=phone orientation=landscape");
        // On its side, the other way round, and as it is held
        send("@screen c:dsi-1 width=844 height=390 orientation=landscape-left");
        let out = send(".turn settings:screen-dsi-1 by=left");
        has(&out, "orientation=upside-down");
        assert_eq!(send(".turn settings:screen-dsi-1 to=sideways"), "");
        let out = send(".turn settings:screen-dsi-1 to=auto");
        assert!(!out.contains("orientation="), "{out}");
        // Nobody can take this one into their hands.
        let out = send("@screen c:dsi-1 window width=390 height=844 ~orientation");
        has(&out, "+shortcut turn keys=Ctrl+Shift+F7");
        has(
            &send("!activate 0 turn seat=c:s"),
            "orientation=landscape-left",
        );
        has(&send("-screen c:dsi-1"), "-shortcut turn");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keyboard_navigation() {
        let folder = std::env::temp_dir().join(format!("byo-navigation-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        settings.start();
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let is_on = |out: &str| {
            assert!(out.contains("+key-bindings keys "), "{out}");
            out.contains(" keyboard-navigation")
        };
        let out = send("");
        assert!(out.contains("+shortcut navigation keys=Ctrl+F7"), "{out}");
        assert!(!is_on(&out), "{out}");
        assert!(is_on(&send(".set settings:keys style=pc")));
        assert!(!is_on(&send("!activate 0 navigation seat=c:s")));
        // What was chosen counts more than the style.
        assert!(!is_on(&send(
            ".set settings:keys style=mac text-editing=vim"
        )));
        assert!(is_on(&send("!activate 1 navigation seat=c:s")));
        assert!(!is_on(&send(
            ".set settings:keys keyboard-navigation=false"
        )));
        assert!(is_on(&send(
            ".set settings:keys ~keyboard-navigation style=pc"
        )));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn themes() {
        let folder = std::env::temp_dir().join(format!("byo-themes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("old.toml");
        let text = "name = \"Old\"\n[appearance]\ntitlebars = \"always\"\n[palette.light]\naccent = \"#000080\"\n\
                    [skins]\nbutton = \"edge-raised\"\n";
        std::fs::write(&file, text).unwrap();
        let (out, take) = byo_kit::out::test_out();
        let store = Store::new(vec![folder.join("settings")]);
        let mut settings = Settings::new(out, store, Themes::new(vec![folder.clone()]));
        let mut send = |input: Input| {
            settings.update(input);
            settings.show();
            take()
        };
        let set = |text: &str| Input::Commands(parse(text).unwrap());
        let has = |out: &str, part: &str| assert!(out.contains(part), "no {part} in {out}");

        // Nothing is different without one.
        let out = send(set(""));
        has(
            &out,
            "+desktop-theme theme-old theme=old name=Old schemes=light",
        );
        assert!(!out.contains("+skin") && !out.contains("+palette"), "{out}");
        assert!(
            out.contains("+appearance look accent=multicolor color-scheme=dark"),
            "{out}"
        );

        let out = send(set(".set settings:look theme=old"));
        has(&out, "+skin skin-button name=button class=edge-raised");
        has(
            &out,
            "+palette palette-light color-scheme=light accent=\"#000080\"",
        );
        has(
            &out,
            "+appearance look accent=\"#000080\" color-scheme=light",
        );
        has(&out, "theme=old icon-colors=accent titlebars=always");
        let out = send(set(".set settings:look titlebars=auto"));
        has(&out, "titlebars=auto");
        // In these, nobody has chosen anything.
        let out = send(set(".set settings:look titlebars=usual"));
        has(&out, "titlebars=always");
        let out = send(set(".set settings:look titlebars=''"));
        assert!(!out.contains("+appearance"), "{out}");
        // The title of a dialog is only once there.
        let out = send(set(".set settings:look sheet-look=window"));
        has(&out, "+skin skin-sheet-title name=sheet-title class=hidden");
        let out = send(set(".set settings:look ~sheet-look"));
        has(&out, "-skin skin-sheet-title");
        // Nobody sees what a theme says about something that is chosen at the same time.
        send(set(".set settings:look ~theme ~titlebars"));
        let out = send(set(".set settings:look theme=old titlebars=auto"));
        has(&out, "titlebars=auto");
        assert!(!out.contains("titlebars=always"), "{out}");

        std::fs::write(&file, text.replace("edge-raised", "edge-field")).unwrap();
        let out = send(Input::Changed);
        has(&out, "class=edge-field");
        assert!(!out.contains("+palette"), "{out}");

        // Colors of a theme are only for that one, and nobody else has to know them.
        let more = "surface = \"#c0c0c0\"\n[skins]\n";
        let more = text.replace("[skins]\n", more)
            + "[colors]\nusual = {}\nsand = { face = \"#d5ccbb\" }\n";
        std::fs::write(&file, more).unwrap();
        send(Input::Changed);
        let out = send(set(".set settings:look colors-old=sand"));
        has(&out, "surface=\"#d5ccbb\"");
        has(&out, "colors-now=sand");
        assert!(
            !out.contains("+appearance") && !out.contains("+skin"),
            "{out}"
        );
        send(set(".set settings:look colors-other=sand ~colors-old"));

        // It is also gone if there is no such file.
        std::fs::remove_file(&file).unwrap();
        let out = send(Input::Changed);
        has(&out, "-skin skin-button");
        has(&out, "-palette palette-light");
        has(&out, "-desktop-theme theme-old");
        has(&out, "accent=multicolor color-scheme=dark");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn whole_domains() {
        let folder = std::env::temp_dir().join(format!("byo-whole-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]), Themes::default());
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let out = send("+setting a:x domain=dock key=size");
        assert!(
            out.contains("+settings-domain domain-2 name=keys version=0"),
            "{out}"
        );
        let out = send("?edit 0 settings:all domain=dock key=size value=\"64\"");
        assert!(out.contains(".edit 0 before=\"\" after="), "{out}");
        assert!(out.contains("a:x value=64 type=number"), "{out}");
        assert!(out.contains("domain-3 name=dock version=0"), "{out}");
        let out = send("?read 1 settings:all domain=dock");
        assert!(out.contains("own=\"size = 64"), "{out}");
        let out = send("?edit 2 settings:all domain=dock key='edge.\"a b\"' value='[1, 2]'");
        assert!(out.contains("name=dock version=1"), "{out}");
        let text = std::fs::read_to_string(folder.join("dock.toml")).unwrap();
        assert_eq!(text, "size = 64\nedge = { \"a b\" = [1, 2] }\n");
        let out = send("?edit 3 settings:all domain=dock key=size to=width");
        assert!(out.contains("a:x unset"), "{out}");
        let out = send("?edit 4 settings:all domain=dock text='a = 1' was=b");
        assert!(out.contains(".edit 4 error=changed"), "{out}");
        assert!(send("?edit 5 settings:all domain=dock key=a value='{'").contains("error="));
        assert!(send("?other 6 settings:all").contains("error=unhandled"));
        let out = send("?edit 7 settings:all domain=dock text=''");
        assert!(out.contains("-settings-domain domain-3"), "{out}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
