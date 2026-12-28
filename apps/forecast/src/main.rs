//! What the weather will be like at the places that someone has added.
//!
//! `byo-weather` knows the places and the forecasts, and is the only one that asks others, see
//! `WEATHER.md`. This shows them, and asks people before anything is sent for the first time (`consent.rs`).

mod consent;
mod draw;
mod settings;
mod words;

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::drags::Drags;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::weather::{SERVICE, Weather};
use jiff::Zoned;
use jiff::civil::{Date, DateTime};

use consent::{About, Consent};

const APP: &str = "org.byo.Weather";

/// What a place is while it is dragged to somewhere else
const TEXT: &str = "text/plain;charset=utf-8";

/// Where found places are from
const MAP: &str = "https://www.openstreetmap.org/copyright";

/// One at the left
#[derive(Debug, Clone, PartialEq)]
struct Spot {
    /// The object, and its name in what the service says
    object: String,
    id: String,
    label: String,
    detail: String,
    order: f64,
    /// It is in the menu bar.
    is_chosen: bool,
    temperature: Option<i32>,
    icon: String,
}

/// A place that isn't added yet
#[derive(Debug, Clone, PartialEq)]
struct Found {
    label: String,
    detail: String,
    lat: String,
    lon: String,
    country: String,
}

/// What was asked for
enum Asked {
    /// The forecast for the place that is shown
    Forecast,
    /// The same for the one with this ID, because someone wants to have a newer one
    Newer(String),
    Places,
    Added,
    Other,
}

struct App {
    out: SharedOut,
    client: String,
    now: DateTime,
    is_open: bool,
    is_full: bool,
    width: f64,
    tree: ObjectTree,
    /// The `weather` object of the service, once it is there
    service: Vec<(String, String)>,
    places: Vec<Spot>,
    /// The ID of the one that is shown
    shown: Option<String>,
    /// The service knows that someone looks at it.
    is_looking: bool,
    /// The last forecast that came, which can still be that of another place
    weather: Option<Weather>,
    /// The page for adding places is shown.
    is_adding: bool,
    /// The places are shown, if there isn't space for both.
    is_choosing: bool,
    /// Someone has pulled the page down, and there is no answer yet.
    is_refreshing: bool,
    /// What is typed to look for, and what was looked for last
    typed: String,
    looked_for: String,
    is_searching: bool,
    found: Vec<Found>,
    /// Counts the fields, as another one is empty
    field: u64,
    note: String,
    consent: Option<Consent>,
    renaming: Option<String>,
    /// The places that are dragged
    drags: Drags<String>,
    /// The place that another one would be dropped at, and whether that is after it
    over: Option<(usize, bool)>,
    action: Option<&'static str>,
    /// What opens websites
    opener: Option<String>,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The question whose answer is shown. Older ones don't matter any more.
    latest: u64,
    drawn: draw::Drawn,
    settings: Settings,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = id.rsplit(':').next()?.strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

/// What an error means to people
fn in_words(error: &str) -> &str {
    match error {
        "unhandled" => "The weather service isn’t running, or Weather isn’t allowed to use it.",
        "not-allowed" => "This is no longer allowed in Settings.",
        error => error,
    }
}

impl App {
    fn new(out: SharedOut, client: String, now: DateTime) -> Self {
        out.batch(|em| {
            em.observe_many(&["weather", "weather-place", "opener"])?;
            em.observe(byo_kit::formats::OBSERVED)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Weather", &settings::CARDS);
        settings.start(&out);
        Self {
            out,
            client,
            now,
            is_open: false,
            is_full: false,
            width: 0.0,
            tree: ObjectTree::new(),
            service: Vec::new(),
            places: Vec::new(),
            shown: None,
            is_looking: false,
            weather: None,
            is_adding: false,
            is_choosing: false,
            is_refreshing: false,
            typed: String::new(),
            looked_for: String::new(),
            is_searching: false,
            found: Vec::new(),
            field: 0,
            note: String::new(),
            consent: None,
            renaming: None,
            drags: Drags::default(),
            over: None,
            action: None,
            opener: None,
            asked: HashMap::new(),
            next: 0,
            latest: 0,
            drawn: draw::Drawn::default(),
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.look();
        self.draw();
    }

    fn close(&mut self) {
        self.close_consent();
        self.settings.close(&self.out);
        self.is_open = false;
        self.look();
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    fn tell(&self, body: &str) {
        let note = [
            val("app", "Weather"),
            val("app-id", APP),
            val("summary", "The action couldn’t be completed"),
            val("body", in_words(body)),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    // -- What there is ----------------------------------------------------------

    fn is_there(&self) -> bool {
        !self.service.is_empty()
    }

    /// Something that the service says about itself
    fn about(&self, name: &str) -> &str {
        let found = self.service.iter().find(|(key, _)| key == name);
        found.map_or("", |(_, value)| value)
    }

    fn is_allowed(&self, what: &str) -> bool {
        let name = format!("{what}-allowed");
        self.service.iter().any(|(key, _)| *key == name)
    }

    /// The place that is shown
    fn at(&self) -> Option<usize> {
        let id = self.shown.as_ref()?;
        self.places.iter().position(|p| p.id == *id)
    }

    fn weather(&self) -> Option<&Weather> {
        let weather = self.weather.as_ref()?;
        (Some(&weather.place) == self.shown.as_ref()).then_some(weather)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Which day it is there
    fn today(&self, weather: &Weather) -> Date {
        let first = weather.hours.first().map(|h| h.time.date());
        first.unwrap_or(self.now.date())
    }

    /// When the server can be asked again
    fn next_try(&self, weather: &Weather) -> String {
        match weather.next {
            Some(next) if next > self.now => {
                format!(
                    "Next update at {}.",
                    next.strftime(&byo_kit::formats::shown("%H:%M"))
                )
            }
            _ => String::new(),
        }
    }

    // -- The service ------------------------------------------------------------

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.ask_of(SERVICE, kind, props, asked)
    }

    fn ask_of(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
        seq
    }

    /// Say which place someone looks at, and ask how it is there.
    fn look(&mut self) {
        let Some(id) = self.shown.clone().filter(|_| self.is_open) else {
            // Nobody is asked for more then.
            if std::mem::take(&mut self.is_looking) {
                self.page(|page| page.remove("weather-viewer", "viewer"));
            }
            return;
        };
        self.is_looking = true;
        let place = [val("place", &*id)];
        self.page(|page| page.put("weather-viewer", "viewer", &place));
        self.load();
    }

    fn load(&mut self) {
        if let Some(id) = self.shown.clone().filter(|_| self.is_there()) {
            let place = [val("place", &*id)];
            self.latest = self.ask("forecast", &place, Asked::Forecast);
        }
    }

    /// Look at what the service says.
    fn learn(&mut self) {
        let service = self.tree.objects_of_type("weather").pop();
        let service = service.map(|s| {
            let props = s.props.iter();
            let one = |name: &str| (name.to_owned(), text(s, name).to_owned());
            props.map(|(name, _)| one(name)).collect()
        });
        let service: Vec<_> = service.unwrap_or_default();
        let places = self.tree.objects_of_type("weather-place").into_iter();
        let places = places.map(|p| Spot {
            object: p.id.clone(),
            id: p.id.rsplit(':').next().unwrap_or_default().to_owned(),
            label: text(p, "label").to_owned(),
            detail: text(p, "detail").to_owned(),
            order: text(p, "order").parse().unwrap_or(0.0),
            is_chosen: is(p, "chosen"),
            temperature: text(p, "temperature").parse().ok(),
            icon: text(p, "icon").to_owned(),
        });
        let old = self.at();
        self.places = places.collect();
        self.places.sort_by(|a, b| a.order.total_cmp(&b.order));
        let is_new = self.service != service;
        self.service = service;
        for (key, host) in [
            ("forecast-allowed", "forecast-host"),
            ("search-allowed", "search-host"),
        ] {
            let host = self.about(host).to_owned();
            let host = (!host.is_empty()).then_some((&*host, "Allowed"));
            self.settings.offer(key, host, &self.out);
        }
        if self.at().is_none() {
            // The next one, if it was removed, or else that of the menu bar
            let next = old.map(|at| at.min(self.places.len().saturating_sub(1)));
            let next = next.and_then(|at| self.places.get(at));
            let next = next.or(self.places.iter().find(|p| p.is_chosen));
            self.shown = next.or(self.places.first()).map(|p| p.id.clone());
            self.look();
        } else if is_new {
            self.load();
        }
        self.draw();
    }

    fn answer(&mut self, seq: u64, asked: Asked, props: &[Prop]) {
        if matches!(asked, Asked::Newer(_)) {
            self.is_refreshing = false;
        }
        if let Some(error) = get(props, "error") {
            match asked {
                // There will be another version if the place is gone.
                Asked::Forecast => {}
                Asked::Places => {
                    self.is_searching = false;
                    self.note = in_words(error).to_owned();
                }
                _ => self.tell(error),
            }
            return self.draw();
        }
        match asked {
            Asked::Forecast if seq == self.latest => {
                if !self.is_adding && !self.places.is_empty() {
                    self.note.clear();
                }
                self.weather = Some(Weather::read(props));
            }
            Asked::Newer(id) if self.shown.as_ref() == Some(&id) => {
                let weather = Weather::read(props);
                self.note = match self.next_try(&weather) {
                    next if next.is_empty() => String::new(),
                    next => format!("The forecast is up to date. {next}"),
                };
                self.weather = Some(weather);
            }
            Asked::Places => {
                self.is_searching = false;
                self.found = read_found(props);
                self.note = match self.found.is_empty() {
                    true => format!("No results for “{}”", self.looked_for),
                    false => String::new(),
                };
            }
            Asked::Added => {
                self.leave_adding();
                if let Some(id) = get(props, "id") {
                    self.go(id.to_owned());
                }
                if !self.is_allowed("forecast") {
                    self.want_forecast();
                }
            }
            _ => {}
        }
        self.draw();
    }

    // -- Asking people ----------------------------------------------------------

    fn close_consent(&mut self) {
        if self.consent.take().is_some() {
            self.page(|page| page.remove("app-window", consent::SHEET));
        }
    }

    fn wants(&mut self, about: About) {
        self.close_consent();
        let mut consent = Consent {
            host: String::new(),
            about,
            shows_more: false,
        };
        self.about(&format!("{}-host", consent.what()))
            .clone_into(&mut consent.host);
        if consent.host.is_empty() {
            self.note = "No server is configured for this.".into();
            return self.draw();
        }
        if self.is_allowed(consent.what()) {
            return self.send(consent.about);
        }
        self.page(|page| {
            consent.draw(page);
            page.focus(consent::BODY, "");
        });
        self.consent = Some(consent);
    }

    fn want_forecast(&mut self) {
        if let Some(label) = self.at().map(|at| self.places[at].label.clone()) {
            self.wants(About::Forecast(label));
        }
    }

    /// It is allowed now.
    fn send(&mut self, about: About) {
        match about {
            About::Search(text) => {
                self.note = "Searching…".into();
                self.found.clear();
                let props = [val("text", &*text)];
                self.looked_for = text;
                self.is_searching = true;
                self.ask("find-place", &props, Asked::Places);
            }
            About::Forecast(_) => self.load(),
        }
        self.draw();
    }

    fn agree(&mut self) {
        let Some(consent) = self.consent.clone() else {
            return;
        };
        self.close_consent();
        // The service also has to know, and checks whether this is about the right server.
        let props = [val("what", consent.what()), val("host", &*consent.host)];
        self.ask("allow", &props, Asked::Other);
        self.send(consent.about);
    }

    fn refuse(&mut self) {
        if let Some(About::Search(text)) = self.consent.as_ref().map(|c| &c.about) {
            self.looked_for.clone_from(text);
        }
        self.close_consent();
        if self.is_adding || self.places.is_empty() {
            self.note = "Nothing was sent.".into();
        }
        self.draw();
    }

    fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            (consent::YES, "press") => self.agree(),
            (consent::NO, "press") | (consent::SHEET, "close") => self.refuse(),
            (consent::MORE, "press") => {
                if let Some(consent) = &mut self.consent {
                    consent.shows_more = !consent.shows_more;
                    let consent = consent.clone();
                    self.page(|page| consent.draw(page));
                }
            }
            (consent::SHEET, "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", consent::SHEET, &size));
                }
            }
            // Enter does nothing here, as it was just pressed for the search.
            (consent::BODY, "keydown") => match get(props, "key") {
                Some("Escape") => self.refuse(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    // -- Places -----------------------------------------------------------------

    fn go(&mut self, id: String) {
        self.leave_adding();
        self.is_choosing = false;
        if self.shown.as_ref() != Some(&id) {
            self.shown = Some(id);
            self.look();
        }
        self.draw();
    }

    fn leave_adding(&mut self) {
        self.is_adding = false;
        self.found.clear();
        self.note.clear();
        self.typed.clear();
        self.looked_for.clear();
        self.field += 1;
    }

    fn start_adding(&mut self, seat: &str) {
        self.leave_adding();
        self.is_adding = true;
        self.is_choosing = false;
        self.draw();
        let field = format!("find-{}", self.field);
        self.page(|page| page.focus(&field, seat));
    }

    fn find(&mut self) {
        let text = self.typed.trim().to_owned();
        if !text.is_empty() && self.consent.is_none() && !self.is_searching {
            self.wants(About::Search(text));
        }
    }

    fn add(&mut self, at: usize) -> bool {
        let Some(found) = self.found.get(at).cloned() else {
            return false;
        };
        let props = [
            val("label", found.label),
            val("detail", found.detail),
            val("lat", found.lat),
            val("lon", found.lon),
            val("country", found.country),
        ];
        self.ask("add-place", &props, Asked::Added);
        true
    }

    fn arrange(&mut self, from: usize, to: usize) {
        let mut ids: Vec<_> = self.places.iter().map(|p| &*p.id).collect();
        if from == to || from.max(to) >= ids.len() {
            return;
        }
        let id = ids.remove(from);
        ids.insert(to, id);
        let ids = [val("ids", ids.join("\n"))];
        self.ask("arrange", &ids, Asked::Other);
    }

    fn set_place(&self, id: &str, prop: Prop) {
        if let Some(place) = self.places.iter().find(|p| p.id == id) {
            self.page(|page| page.message("set", &place.object, &[prop]));
        }
    }

    /// Say again what is selected, as the list has something else now.
    fn reselect(&self) {
        let at = self.at().filter(|_| !self.is_adding);
        let selected = [val("selected", at.map_or(String::new(), |i| i.to_string()))];
        self.page(|page| page.message("select", "places", &selected));
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, at: usize, seat: &str) {
        let Some(place) = self.places.get(at).cloned() else {
            return;
        };
        self.next += 1;
        let id = format!("drag{}", self.next);
        self.page(|page| draw::dragged(&id, &place, seat, page));
        self.drags.add(id, place.id);
    }

    /// Where the place that is dragged is, if it is one of ours
    fn own_drag(&self, props: &[Prop]) -> Option<usize> {
        let place = self.drags.get(get(props, "drag")?, &self.client)?;
        self.places.iter().position(|p| p.id == *place)
    }

    fn over(&self, id: &str, props: &[Prop]) -> Option<(usize, bool)> {
        self.own_drag(props)?;
        let at = index_of(id, "place-").filter(|at| *at < self.places.len())?;
        let side = |name| number(props, name).unwrap_or(0.0);
        Some((at, side("y") > side("height") / 2.0))
    }

    fn dragged_over(&mut self, id: &str, props: &[Prop]) -> bool {
        let over = self.over(id, props);
        self.action = over.map(|_| "move");
        if self.over != over {
            self.over = over;
            self.draw();
        }
        over.is_some()
    }

    fn drop(&mut self, id: &str, props: &[Prop]) {
        let (over, from) = (self.over(id, props), self.own_drag(props));
        self.over = None;
        self.end_drag(get(props, "drag").unwrap_or_default());
        if let (Some((at, is_after)), Some(from)) = (over, from) {
            // Without the one that is dragged, those after it are one further up.
            let to = at + usize::from(is_after);
            self.arrange(from, if to > from { to - 1 } else { to });
        }
        self.draw();
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, _)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
        }
    }

    /// The name, for other programs
    fn give(&self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let own = self.drags.get(target, &self.client);
        let place = own.and_then(|id| self.places.iter().find(|p| p.id == *id));
        let Some(place) = place else {
            return vec![val("error", "failed")];
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        match byo::mime::choose(&[TEXT], wanted) {
            Some(kind) => vec![val("type", kind), val("text", &*place.label)],
            None => vec![val("error", "no-such-type")],
        }
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        if let Some(at) = index_of(name, "go-") {
            let Some(id) = self.places.get(at).map(|p| p.id.clone()) else {
                return false;
            };
            self.go(id);
            return true;
        }
        let shown = self.shown.clone().unwrap_or_default();
        match name {
            "add" => self.start_adding(seat),
            "find" => self.find(),
            "allow" => self.want_forecast(),
            "share" => return self.share(seat),
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "undo" | "redo" => {
                self.ask(name, &[], Asked::Other);
            }
            "delete" => {
                self.ask("remove-place", &[val("id", shown)], Asked::Other);
            }
            "refresh" | "refresh-now" => {
                self.note.clear();
                let place = [val("place", &*shown)];
                self.ask("refresh", &place, Asked::Newer(shown));
            }
            "panel" => self.set_place(&shown, flag("chosen")),
            "rename" => {
                self.renaming = Some(shown);
                self.is_choosing = true;
                self.draw();
                self.page(|page| {
                    page.focus("place-name", seat);
                    page.message("select", "place-name", &[val("by", "all")]);
                });
            }
            "up" | "down" => {
                let Some(at) = self.at() else { return false };
                self.arrange(at, if name == "up" { at - 1 } else { at + 1 });
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let message = match self.is_full {
                    true => "unfullscreen",
                    false => "fullscreen",
                };
                self.page(|page| page.message(message, "w", &[]));
            }
            _ => return false,
        }
        true
    }

    fn share(&self, seat: &str) -> bool {
        let credit = format!("{}, {}", self.about("credit"), self.about("license"));
        let shared = self.weather().and_then(|w| words::shared(w, &credit));
        let (Some(text), Some(at)) = (shared, self.at()) else {
            return false;
        };
        let title = format!("Weather in {}", self.places[at].label);
        let what = vec![val("title", title), val("text", text)];
        self.page(|page| byo_kit::share::ask("share", "w", what, seat, page));
        true
    }

    fn open_website(&mut self, name: &str) -> bool {
        let address = match name {
            "credit" => self.about("credit-url").to_owned(),
            "license" => self.about("license-url").to_owned(),
            "osm" => MAP.to_owned(),
            _ => return false,
        };
        let Some(opener) = self.opener.clone() else {
            return false;
        };
        if address.starts_with("https://") {
            self.ask_of(&opener, "open", &[val("url", address)], Asked::Other);
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window | Heard::Changed { .. } => return true,
        }
        if id.starts_with(consent::SHEET) {
            return self.consent_event(kind, id, props);
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "open") => {
                self.show();
                if let Some(id) = get(props, "url").and_then(id_of) {
                    self.reveal(id);
                }
            }
            ("main", "quit") => self.close(),
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") => self.focus(seat),
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("sheet-scroll", "refresh") => {
                self.is_refreshing = self.act("refresh", seat);
                self.draw();
            }
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                let place = at.and_then(|at: usize| self.places.get(at));
                match place.map(|p| p.id.clone()) {
                    Some(id) => self.go(id),
                    None => self.reselect(),
                }
            }
            ("places", "dragstart") => {
                let at = get(props, "index").and_then(|i| i.parse().ok());
                self.start_drag(at.unwrap_or(usize::MAX), seat);
            }
            ("place-name", "change") => {
                if let Some(id) = self.renaming.take()
                    && !value.trim().is_empty()
                {
                    self.set_place(&id, val("label", value.trim()));
                }
                self.draw();
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            (_, "dragover") => return self.dragged_over(id, props),
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id.starts_with("find-") => {
                if index_of(id, "find-") != usize::try_from(self.field).ok() {
                    return false;
                }
                value.clone_into(&mut self.typed);
                if kind == "change" && has(props, "entered") {
                    self.find();
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("link", name)), "press") => return self.open_website(name),
                (Some(("found", at)), "press") => {
                    return at.parse().is_ok_and(|at| self.add(at));
                }
                _ => return false,
            },
        }
        true
    }

    fn focus(&self, seat: &str) {
        let field = format!("find-{}", self.field);
        let is_adding = self.is_adding || self.places.is_empty();
        let target = match is_adding {
            // On a phone, that would bring up the keyboard before someone has read what this is.
            true if byo_kit::device::is_phone("w") && !self.is_adding => "body",
            true => &*field,
            false => "places",
        };
        self.page(|page| page.focus(target, seat));
    }

    /// Show one that someone has clicked on elsewhere.
    fn reveal(&mut self, id: String) {
        if self.places.iter().any(|p| p.id == id) {
            self.go(id);
        }
    }

    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let place = index_of(id, "place-").and_then(|at| self.places.get(at));
        let Some(id) = place.map(|p| p.id.clone()) else {
            return false;
        };
        // The menu is about the one that is shown.
        let was_choosing = self.is_choosing;
        self.go(id);
        self.is_choosing = was_choosing;
        self.draw();
        let mut page = Page::new(());
        draw::place_menu(self, props, &mut page);
        page.send(&self.out);
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or_default();
        let is_finding = target.starts_with("find-");
        let is_in_field = is_finding || target == "place-name";
        let key = get(props, "key").unwrap_or_default();
        if self.renaming.is_some() && matches!(key, "Escape" | "Enter") {
            self.renaming = None;
            self.draw();
            return true;
        }
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            // In a field, these are about its text.
            let is_about_text = is_in_field && matches!(*name, "delete" | "undo" | "redo");
            return !is_about_text && self.act(name, seat);
        }
        let is_pressed = |n: &usize| byo_kit::keys::is_shortcut(&format!("Ctrl+{n}"), props);
        if let Some(n) = (1..=draw::KEYS).find(is_pressed) {
            return self.act(&format!("go-{}", n - 1), seat);
        }
        match key {
            "Delete" | "Backspace" if !is_in_field => return self.act("delete", seat),
            "F2" if !is_in_field => return self.act("rename", seat),
            // Fields only say that something was entered if it is another text than before.
            "Enter" if is_finding && self.typed.trim() == self.looked_for => self.find(),
            "Escape" if self.is_adding && !self.places.is_empty() => {
                self.leave_adding();
                self.draw();
                self.focus(seat);
            }
            "Escape" if self.is_narrow() && !self.is_choosing => {
                self.is_choosing = true;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(seq, asked, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(target, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message { kind, target, .. } if kind.as_str() == "dropped" => {
                self.end_drag(&target);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "weather" || kind == "weather-place",
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let ours: Vec<_> = commands.iter().filter(|c| is_ours(c)).cloned().collect();
            self.tree.apply(&ours, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }
}

fn read_found(props: &[Prop]) -> Vec<Found> {
    let count = number(props, "count").unwrap_or(0.0).clamp(0.0, 50.0) as usize;
    let names = ["labels", "details", "lats", "lons", "countries"];
    let columns = names.map(|name| {
        let all = get(props, name).unwrap_or_default();
        all.split('\n').collect::<Vec<_>>()
    });
    let one = |i: usize| {
        let of = |n: usize| columns[n].get(i).copied().unwrap_or_default().to_owned();
        Found {
            label: of(0),
            detail: of(1),
            lat: of(2),
            lon: of(3),
            country: of(4),
        }
    };
    (0..count).map(one).collect()
}

/// `byo-weather:<id>`. Without one, it is only about the app.
fn id_of(url: &str) -> Option<String> {
    let id = url.strip_prefix("byo-weather:")?;
    (!id.is_empty()).then(|| byo_kit::uri::decode(id))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "forecast".into());
    let now = Zoned::now().datetime();
    let mut app = App::new(SharedOut::new(io::stdout()), client, now);
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    let mut wanted = std::env::args().skip(1).find_map(|a| id_of(&a));
    app.show();
    if std::env::args().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    loop {
        let input = inputs.recv_timeout(Duration::from_secs(60));
        app.now = Zoned::now().datetime();
        match input {
            Ok(commands) => {
                if !app.commands(commands) {
                    break;
                }
                // The places are only known now.
                if !app.places.is_empty()
                    && let Some(id) = wanted.take()
                {
                    app.reveal(id);
                }
            }
            Err(RecvTimeoutError::Timeout) => app.draw(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
