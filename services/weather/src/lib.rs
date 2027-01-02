//! Knows what the weather will be like at the places that someone has added, for everyone who shows it.
//! It is the only one that asks others about that. See `WEATHER.md`.

mod cache;
mod forecast;
mod place;
mod provider;
mod search;
mod sun;
mod symbols;
mod units;
mod web;
mod zones;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, lines, val};
use byo_kit::plain;
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::web::Hosts;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use cache::Cache;
use forecast::{Day, Forecast, Moment};
use place::{At, Place, Places};
use provider::Provider;
use sun::Sun;
use units::{Speed, Units};
use web::{About, Answer, Curl, Question, Web};

/// Who gets the requests
const ALL: &str = "all";

const DOMAIN: &str = "weather";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

/// The keys that this reads, and what they are by default. `WEATHER.md` says what they mean.
static SETTINGS: [(&str, &str); 6] = [
    ("temperature", "auto"),
    ("wind", "auto"),
    ("provider", "met-norway"),
    ("search", "https://nominatim.openstreetmap.org"),
    ("forecast-allowed", ASK),
    ("search-allowed", ASK),
];

/// How many changes can be undone
const UNDOS: usize = 20;

/// How many hours are in an answer
const HOURS: i64 = 36;

/// How many answers to searches are kept, so that nobody is asked again
const SEARCHES: usize = 50;

/// How often to look whether there is something to do
const EVERY: Duration = Duration::from_secs(60);

enum Input {
    Commands(Vec<Command>),
    Answer(Answer),
    End,
}

/// Somebody waits for this.
struct Search {
    seq: u64,
    url: String,
}

/// What a `weather-viewer` shows
enum Viewed {
    /// One that someone has added, by its ID, or the one that is chosen if that is empty
    Added(String),
    /// Any other one, such as that of a widget
    Other(Place),
}

/// For how long the forecast of a place is kept that nobody has added and nobody asks for any more
const KEPT: i64 = 2 * 24 * 3600;

struct Weather<W: Web> {
    out: SharedOut,
    web: W,
    /// Up to how many seconds later than necessary something is asked, by chance
    chance: fn() -> i64,
    path: PathBuf,
    places: Places,
    undo: Vec<Places>,
    redo: Vec<Places>,
    cache: Cache,
    /// The list of time zones, once it is needed
    zones: Option<String>,
    settings: BTreeMap<&'static str, String>,
    country: String,
    /// Those who show the weather now, and of which place
    viewers: BTreeMap<String, Viewed>,
    /// Places that aren't among `places`, with their time zone, and when somebody has asked for them
    others: BTreeMap<At, (String, Timestamp)>,
    /// The `lock` objects
    locks: BTreeSet<String>,
    /// The forecast that was asked for, and hasn't come yet
    waits_for: Option<String>,
    searches: BTreeMap<u64, Search>,
    next_search: u64,
    found: BTreeMap<String, Vec<search::Found>>,
    /// What others know, by types and IDs
    told: BTreeMap<(&'static str, String), Vec<Prop>>,
    /// Since 1970, when that was. An answer has the hours from now on, so it is another one after each of them.
    hour: i64,
    /// Something is different that isn't in these objects.
    has_news: bool,
    version: u64,
}

fn clock(time: Timestamp, zone: &TimeZone) -> String {
    let time = time.to_zoned(zone.clone());
    time.strftime("%Y-%m-%dT%H:%M").to_string()
}

/// The time zone of a place, or that of this computer if nobody knows it
fn zone_of(place: &Place) -> (TimeZone, bool) {
    let zone = (!place.zone.is_empty()).then(|| TimeZone::get(&place.zone).ok());
    match zone.flatten() {
        Some(zone) => (zone, true),
        None => (TimeZone::system(), false),
    }
}

impl<W: Web> Weather<W> {
    fn new(out: SharedOut, web: W, path: PathBuf, folder: PathBuf, chance: fn() -> i64) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let places = Places::parse(&text);
        if places.is_none() && !text.trim().is_empty() {
            tracing::warn!("{} makes no sense. There are no places", path.display());
        }
        let default = SETTINGS.map(|(key, value)| (key, value.to_owned()));
        Self {
            out,
            web,
            chance,
            path,
            places: places.unwrap_or_default(),
            undo: Vec::new(),
            redo: Vec::new(),
            cache: Cache::new(folder),
            zones: None,
            settings: BTreeMap::from(default),
            country: units::country(),
            viewers: BTreeMap::new(),
            others: BTreeMap::new(),
            locks: BTreeSet::new(),
            waits_for: None,
            searches: BTreeMap::new(),
            next_search: 0,
            found: BTreeMap::new(),
            told: BTreeMap::new(),
            hour: 0,
            has_news: false,
            version: 0,
        }
    }

    fn start(&mut self, now: Timestamp) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&["weather-viewer", "lock"])?;
            for (key, value) in SETTINGS {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", value),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        self.tidy(now);
        self.tell(now);
    }

    // -- What may be done -------------------------------------------------------

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    fn provider(&self) -> &'static dyn Provider {
        provider::find(self.setting("provider"))
    }

    fn units(&self) -> Units {
        let (mut temperature, mut wind) = (self.setting("temperature"), self.setting("wind"));
        // What people have chosen for everything
        if let Some(region) = byo_kit::formats::heard() {
            if temperature == "auto" {
                temperature = if region.is_fahrenheit { "f" } else { "c" };
            }
            let is_metric = region.units == byo_kit::formats::Units::Metric;
            let miles = Units::of("auto", "auto", &self.country).speed == Speed::Miles;
            wind = match (wind, is_metric) {
                ("auto", false) => "mph",
                ("auto", true) if miles => "kmh",
                (wind, _) => wind,
            };
        }
        Units::of(temperature, wind, &self.country)
    }

    /// The computer that is asked for places
    fn search_host(&self) -> Option<String> {
        byo_kit::web::host(self.setting("search"))
    }

    /// People agree to one computer. If there is another one in the settings later, that isn't for it.
    fn may_forecast(&self) -> bool {
        self.setting("forecast-allowed") == self.provider().host()
    }

    fn may_search(&self) -> bool {
        self.search_host()
            .is_some_and(|host| self.setting("search-allowed") == host)
    }

    /// Someone has answered the question of the app. Returns whether it was about the right computer.
    fn allow(&mut self, what: &str, host: &str) -> Result<(), String> {
        let (key, own) = match what {
            "forecast" => ("forecast-allowed", Some(self.provider().host().to_owned())),
            "search" => ("search-allowed", self.search_host()),
            _ => return Err("The permission must be “forecast” or “search”.".into()),
        };
        if own.as_deref() != Some(host) {
            return Err(tr!("The server has changed. Try again.").into());
        }
        self.settings.insert(key, host.to_owned());
        let props = [val("value", host), val("type", "string")];
        let id = format!("set-{key}");
        self.out.batch(|em| em.message("set", &id, &props));
        Ok(())
    }

    // -- Forecasts --------------------------------------------------------------

    fn key(&self, place: &Place) -> String {
        cache::name(self.provider(), place.at)
    }

    fn forecast(&self, place: &Place) -> Option<&Forecast> {
        self.cache.get(&self.key(place))?.forecast.as_ref()
    }

    /// The places that someone looks at. Nobody does if the screen is locked.
    fn wanted(&self) -> Vec<&Place> {
        if !self.locks.is_empty() {
            return Vec::new();
        }
        let mut wanted: Vec<&Place> = Vec::new();
        for viewed in self.viewers.values() {
            let place = match viewed {
                Viewed::Added(id) if id.is_empty() => self.places.chosen(),
                Viewed::Added(id) => self.places.find(id),
                Viewed::Other(place) => Some(place),
            };
            if let Some(place) = place.filter(|p| !wanted.contains(p)) {
                wanted.push(place);
            }
        }
        wanted
    }

    /// Ask for what someone looks at and is too old, one after the other. This is the only place where a
    /// forecast is asked for.
    fn update(&mut self, now: Timestamp) {
        if !self.may_forecast() || self.waits_for.is_some() {
            return;
        }
        let provider = self.provider();
        let wanted: Vec<_> = self.wanted().iter().map(|p| (self.key(p), p.at)).collect();
        for (key, at) in wanted {
            let kept = self.cache.load(&key, provider, now);
            if !kept.may_ask(now) {
                continue;
            }
            let since = match kept.forecast {
                Some(_) => kept.modified.clone(),
                None => String::new(),
            };
            kept.begin(now);
            self.cache.save(&key);
            self.waits_for = Some(key.clone());
            return self.web.ask(Question {
                about: About::Forecast(key),
                url: provider.url(at),
                since,
                hosts: Hosts::Within(provider.family()),
            });
        }
    }

    /// Somebody has just begun to look.
    fn hurry(&mut self, now: Timestamp) {
        let provider = self.provider();
        let keys: Vec<_> = self.wanted().iter().map(|p| self.key(p)).collect();
        for key in keys {
            self.cache.load(&key, provider, now).hurry(now);
        }
        self.update(now);
    }

    fn tidy(&mut self, now: Timestamp) {
        let provider = self.provider();
        let mut used: BTreeSet<_> = self.places.all.iter().map(|p| self.key(p)).collect();
        used.extend(self.waits_for.clone());
        let viewers = self.viewers.values().filter_map(|v| match v {
            Viewed::Added(_) => None,
            Viewed::Other(place) => Some(place.at),
        });
        let seen: BTreeSet<_> = viewers.collect();
        self.others.retain(|at, (_, asked)| {
            seen.contains(at) || now.duration_since(*asked).as_secs() < KEPT
        });
        used.extend(self.others.keys().map(|at| cache::name(provider, *at)));
        for key in &used {
            self.cache.load(key, provider, now);
        }
        self.cache.tidy(&used, provider, now);
    }

    fn answer(&mut self, (about, reply): Answer, now: Timestamp) {
        match about {
            About::Forecast(key) => {
                self.waits_for = None;
                let provider = self.provider();
                // Someone may have chosen another provider in the meantime.
                if key.starts_with(provider.name()) {
                    let mut all = self
                        .places
                        .all
                        .iter()
                        .map(|p| &p.at)
                        .chain(self.others.keys());
                    let at = all.find(|at| cache::name(provider, **at) == key);
                    // If it was removed, it still counts that it was asked for.
                    let least = at.map_or(3 * 3600, |at| provider.least(*at));
                    let kept = self.cache.load(&key, provider, now);
                    kept.learn(reply, provider, least, (self.chance)(), now);
                    self.cache.save(&key);
                }
                self.has_news = true;
                self.update(now);
                self.tell(now);
            }
            About::Search(number) => {
                let Some(asked) = self.searches.remove(&number) else {
                    return;
                };
                let result = match reply {
                    None => Err(tr!("The server can’t be reached.")),
                    Some(reply) => match reply.status {
                        200 => search::read(&reply.body)
                            .ok_or(tr!("The server sent an invalid response.")),
                        403 => Err(tr!("The server rejected the request.")),
                        429 => Err(tr!("The server is busy. Try again later.")),
                        _ => Err(tr!("The server reported an error.")),
                    },
                };
                let props = match &result {
                    Ok(found) => show_found(found),
                    Err(error) => vec![val("error", *error)],
                };
                self.respond("find-place", asked.seq, &props);
                if let Ok(found) = result {
                    if self.found.len() >= SEARCHES {
                        self.found.clear();
                    }
                    self.found.insert(asked.url, found);
                }
            }
        }
    }

    // -- What others get to know ------------------------------------------------

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// How it is at a place now
    fn now_at(&self, place: &Place, now: Timestamp) -> Vec<Prop> {
        let Some(moment) = self.forecast(place).and_then(|f| f.now(now)) else {
            return Vec::new();
        };
        let symbol = symbols::read(moment.symbol());
        let temperature = self.units().temperature(moment.temperature);
        vec![
            val("temperature", temperature.to_string()),
            val("icon", symbol.icon),
            val("text", symbol.text),
        ]
    }

    fn state(&self, place: &Place, now: Timestamp) -> &'static str {
        let kept = self.cache.get(&self.key(place));
        let has_some = kept
            .and_then(|k| k.forecast.as_ref())
            .is_some_and(|f| f.now(now).is_some());
        let has_trouble = kept.is_some_and(|k| k.trouble.is_some());
        match (self.may_forecast(), has_some, has_trouble) {
            (false, ..) => "not-allowed",
            (_, true, false) => "ok",
            (_, true, true) => "old",
            (_, false, true) => "trouble",
            (_, false, false) => "loading",
        }
    }

    /// The `weather`, without its version
    fn summary(&self, now: Timestamp) -> Vec<Prop> {
        let provider = self.provider();
        let [credit, credit_url, license, license_url] = provider.credit();
        let mut props = vec![
            val("provider", provider.label()),
            val("credit", credit),
            val("credit-url", credit_url),
            val("license", license),
            val("license-url", license_url),
            val("forecast-host", provider.host()),
            val("search-host", self.search_host().unwrap_or_default()),
        ];
        let allowed = [
            ("forecast-allowed", self.may_forecast()),
            ("search-allowed", self.may_search()),
        ];
        props.extend(allowed.iter().filter(|a| a.1).map(|a| flag(a.0)));
        match self.places.chosen() {
            None => props.push(val("state", "empty")),
            Some(place) => {
                props.push(val("state", self.state(place, now)));
                props.push(val("place", &*place.id));
                props.push(val("label", &*place.label));
                props.push(val("temperature-unit", self.units().temperature_unit()));
                props.extend(self.now_at(place, now));
            }
        }
        props
    }

    /// Something may be different. Whoever shows more than these objects asks again if there is another
    /// `version`.
    fn tell(&mut self, now: Timestamp) {
        let mut new: BTreeMap<_, Vec<Prop>> = BTreeMap::new();
        let chosen = self.places.chosen().map(|p| p.id.clone());
        for (i, place) in self.places.all.iter().enumerate() {
            let mut props = vec![
                val("label", &*place.label),
                val("detail", &*place.detail),
                val("order", i.to_string()),
            ];
            if chosen.as_ref() == Some(&place.id) {
                props.push(flag("chosen"));
            }
            props.extend(self.now_at(place, now));
            new.insert(("weather-place", place.id.clone()), props);
        }
        let hour = now.as_second() / 3600;
        let own = ("weather", ALL.to_owned());
        new.insert(own.clone(), self.summary(now));
        if self.told == new && self.hour == hour && !self.has_news {
            return;
        }
        (self.hour, self.has_news) = (hour, false);
        self.version += 1;
        let mut all = new[&own].clone();
        all.push(val("version", self.version.to_string()));
        self.out.batch(|em| {
            for key in self.told.keys().filter(|key| !new.contains_key(*key)) {
                em.destroy(key.0, &key.1)?;
            }
            for (key, props) in new.iter().filter(|(key, _)| **key != own) {
                if self.told.get(key) != Some(props) {
                    em.upsert(key.0, &key.1, props)?;
                }
            }
            // The last one, as others ask again when they see it
            em.upsert(own.0, &own.1, &all)?;
            Ok(())
        });
        self.told = new;
    }

    /// A place that nobody has added, if it is about one: with `lat`, `lon` and a `label`
    fn other(&mut self, props: &[Prop], now: Timestamp) -> Result<Option<Place>, String> {
        if get(props, "lat").is_none() && get(props, "lon").is_none() {
            return Ok(None);
        }
        let at = At::read(props).ok_or(tr!("The coordinates aren’t valid."))?;
        let zone = match self.others.get(&at) {
            Some((zone, _)) => zone.clone(),
            None => {
                let zones = self.zones.get_or_insert_with(zones::list);
                zones::find_anywhere(zones, at, now)
            }
        };
        self.others.insert(at, (zone.clone(), now));
        Ok(Some(Place {
            id: String::new(),
            label: plain::line(get(props, "label").unwrap_or_default(), 200),
            detail: String::new(),
            at,
            zone,
        }))
    }

    /// All about a place, for `?forecast`
    fn describe(&mut self, props: &[Prop], now: Timestamp) -> Result<Vec<Prop>, String> {
        let other = self.other(props, now)?;
        let place = match get(props, "place").map(local) {
            _ if other.is_some() => other.as_ref().expect("it is there"),
            None | Some("") => self.places.chosen().ok_or(tr!("There are no places."))?,
            Some(id) => self
                .places
                .find(id)
                .ok_or(tr!("The place doesn’t exist."))?,
        };
        let units = self.units();
        let (zone, is_known) = zone_of(place);
        let mut all = vec![
            val("place", &*place.id),
            val("label", &*place.label),
            val("detail", &*place.detail),
            val("state", self.state(place, now)),
            val("temperature-unit", units.temperature_unit()),
            val("wind-unit", units.wind_unit()),
            val("rain-unit", units.rain_unit()),
        ];
        if is_known {
            all.push(val("zone", &*place.zone));
            let here = now.to_zoned(TimeZone::system());
            // Whoever is somewhere else has to be told whose times these are.
            if zone.to_offset(now) != here.offset() {
                all.push(flag("other-time"));
            }
        }
        let kept = self.cache.get(&self.key(place));
        if let Some(trouble) = kept.and_then(|k| k.trouble) {
            all.push(val("trouble", trouble.name()));
        }
        if let Some(next) = kept.and_then(|k| k.next).filter(|n| *n > now) {
            all.push(val("next", clock(next, &TimeZone::system())));
        }
        if let Some(checked) = kept.and_then(|k| k.checked) {
            all.push(val("checked", clock(checked, &TimeZone::system())));
        }
        let Some(forecast) = self.forecast(place) else {
            return Ok(all);
        };
        if let Some(moment) = forecast.now(now) {
            all.extend(self.now_at(place, now));
            all.extend(show_moment(moment, units));
        }
        all.extend(show_hours(&forecast.hours(now, HOURS), units, &zone));
        all.extend(show_days(
            &forecast.days(now, &zone),
            place.at,
            units,
            &zone,
        ));
        Ok(all)
    }

    // -- Places -----------------------------------------------------------------

    /// Change the places. The old ones can be brought back.
    fn change(&mut self, change: impl FnOnce(&mut Places), now: Timestamp) {
        let old = self.places.clone();
        change(&mut self.places);
        if self.places != old {
            self.undo.push(old);
            if self.undo.len() > UNDOS {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.have_changed(now);
        }
    }

    fn have_changed(&mut self, now: Timestamp) {
        if let Err(e) = byo_kit::files::store(&self.path, self.places.show()) {
            tracing::warn!("can't write {}: {e}", self.path.display());
        }
        self.has_news = true;
        self.tidy(now);
        self.update(now);
        self.tell(now);
    }

    fn take_back(&mut self, is_redo: bool, now: Timestamp) -> Result<(), String> {
        let (from, to) = match is_redo {
            true => (&mut self.redo, &mut self.undo),
            false => (&mut self.undo, &mut self.redo),
        };
        let old = from.pop().ok_or(tr!("There’s nothing to undo."))?;
        to.push(std::mem::replace(&mut self.places, old));
        self.have_changed(now);
        Ok(())
    }

    fn add(&mut self, props: &[Prop], now: Timestamp) -> Result<Vec<Prop>, String> {
        let at = At::read(props).ok_or(tr!("The coordinates aren’t valid."))?;
        let text = |name| plain::line(get(props, name).unwrap_or_default(), 200);
        let (label, detail) = (text("label"), text("detail"));
        if label.is_empty() {
            return Err(tr!("The name is missing.").into());
        }
        let zones = self.zones.get_or_insert_with(zones::list);
        let zone = zones::find(zones, at, &text("country"), now);
        let mut id = String::new();
        self.change(|places| id = places.add(&label, &detail, at, zone), now);
        Ok(vec![val("id", id)])
    }

    /// `.set weather:place-1 label=…`
    fn set(&mut self, id: &str, props: &[Prop], now: Timestamp) {
        let label = get(props, "label").map(|l| plain::line(l, 200));
        let label = label.filter(|l| !l.is_empty());
        let zone = get(props, "zone").filter(|z| z.is_empty() || TimeZone::get(z).is_ok());
        let is_chosen = has(props, "chosen");
        let change = |places: &mut Places| {
            let Some(place) = places.all.iter_mut().find(|p| p.id == id) else {
                return;
            };
            if let Some(label) = label {
                place.label = label;
            }
            if let Some(zone) = zone {
                zone.clone_into(&mut place.zone);
            }
            if is_chosen {
                places.choose(id);
            }
        };
        self.change(change, now);
    }

    // -- Requests ---------------------------------------------------------------

    /// `None` if the answer comes later
    fn request(
        &mut self,
        kind: &str,
        seq: u64,
        props: &[Prop],
        now: Timestamp,
    ) -> Option<Result<Vec<Prop>, String>> {
        let done = |result: Result<(), String>| Some(result.map(|()| Vec::new()));
        match kind {
            "forecast" => Some(self.describe(props, now)),
            "find-place" => self.find(seq, props),
            "allow" => {
                let of = |name| get(props, name).unwrap_or_default();
                let allowed = self.allow(of("what"), of("host"));
                self.update(now);
                self.tell(now);
                done(allowed)
            }
            "refresh" => {
                // Only if nobody could be reached. Otherwise the server has said when.
                self.hurry(now);
                self.tell(now);
                Some(self.describe(props, now))
            }
            "add-place" => Some(self.add(props, now)),
            "remove-place" => {
                let id = get(props, "id").map(local).unwrap_or_default();
                if self.places.find(id).is_none() {
                    return Some(Err(tr!("The place doesn’t exist.").into()));
                }
                self.change(|places| places.remove(id), now);
                done(Ok(()))
            }
            "arrange" => {
                let ids: Vec<_> = get(props, "ids").unwrap_or_default().lines().collect();
                let ids: Vec<_> = ids.into_iter().map(local).collect();
                self.change(|places| places.arrange(&ids), now);
                done(Ok(()))
            }
            "undo" | "redo" => {
                let taken = self.take_back(kind == "redo", now);
                done(taken)
            }
            _ => Some(Err("unhandled".into())),
        }
    }

    /// Look for places. This is the only place that sends what someone has typed.
    fn find(&mut self, seq: u64, props: &[Prop]) -> Option<Result<Vec<Prop>, String>> {
        let text = get(props, "text").unwrap_or_default().trim();
        if text.is_empty() {
            return Some(Err(tr!("The search text is missing.").into()));
        }
        if !self.may_search() {
            return Some(Err("not-allowed".into()));
        }
        let url = search::url(self.setting("search"), text, &search::languages());
        if let Some(found) = self.found.get(&url) {
            return Some(Ok(show_found(found)));
        }
        self.next_search += 1;
        let number = self.next_search;
        let search = Search {
            seq,
            url: url.clone(),
        };
        self.searches.insert(number, search);
        self.web.ask(Question {
            about: About::Search(number),
            url,
            since: String::new(),
            // It doesn't go anywhere else.
            hosts: Hosts::Same,
        });
        None
    }

    fn command(&mut self, command: Command, now: Timestamp) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let is_ours = targets.iter().any(|t| local(t) == ALL);
                let answer = match is_ours {
                    true => self.request(kind.as_str(), seq, &props, now),
                    false => Some(Err("unhandled".into())),
                };
                if let Some(answer) = answer {
                    let answer = answer.unwrap_or_else(|e| vec![val("error", e)]);
                    self.respond(kind.as_str(), seq, &answer);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "set" => self.set(local(&target), &props, now),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                if kind.as_str() == "change" {
                    self.setting_changed(&id, &props, now);
                }
            }
            Command::Upsert { kind, id, props } if kind == "weather-viewer" => {
                let place = get(&props, "place").map(local).unwrap_or_default();
                // Without coordinates that make sense, there is nothing to see.
                let viewed = match self.other(&props, now) {
                    Ok(Some(place)) => Viewed::Other(place),
                    Ok(None) => Viewed::Added(place.to_owned()),
                    Err(_) => {
                        self.viewers.remove(&id.to_string());
                        return;
                    }
                };
                self.viewers.insert(id.to_string(), viewed);
                self.hurry(now);
                self.tell(now);
            }
            Command::Patch { kind, id, props } if kind == "weather-viewer" => {
                if let Some(place) = get(&props, "place").map(local) {
                    let viewed = Viewed::Added(place.to_owned());
                    self.viewers.insert(id.to_string(), viewed);
                    self.hurry(now);
                    self.tell(now);
                }
            }
            Command::Destroy { kind, id } if kind == "weather-viewer" => {
                self.viewers.remove(&id.to_string());
            }
            // `byo_kit` has read it already.
            Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                if kind == byo_kit::formats::OBSERVED =>
            {
                self.has_news = true;
                self.tell(now);
            }
            Command::Upsert { kind, id, .. } if kind == "lock" => {
                self.locks.insert(id.to_string());
            }
            Command::Destroy { kind, id } if kind == "lock" => {
                self.locks.remove(&id.to_string());
                self.update(now);
            }
            _ => {}
        }
    }

    fn setting_changed(&mut self, id: &str, props: &[Prop], now: Timestamp) {
        let key = local(id).strip_prefix("set-");
        let key = SETTINGS.iter().find(|s| Some(s.0) == key);
        let Some((key, _)) = key else { return };
        let value = get(props, "value").unwrap_or_default().to_owned();
        let old = self.settings.insert(*key, value.clone());
        if old.as_ref() == Some(&value) {
            return;
        }
        self.has_news = true;
        if *key == "provider" {
            self.tidy(now);
        }
        self.update(now);
        self.tell(now);
    }

    /// Time has passed.
    fn tick(&mut self, now: Timestamp) {
        self.update(now);
        self.tell(now);
    }
}

fn show_found(found: &[search::Found]) -> Vec<Prop> {
    vec![
        val("count", found.len().to_string()),
        lines("labels", found, |f| f.label.clone()),
        lines("details", found, |f| f.detail.clone()),
        lines("lats", found, |f| f.at.text().0),
        lines("lons", found, |f| f.at.text().1),
        lines("countries", found, |f| f.country.clone()),
    ]
}

/// What there is about now, besides the temperature
fn show_moment(moment: &Moment, units: Units) -> Vec<Prop> {
    let round = |n: f64| format!("{n:.0}");
    let period = moment.period().map(|(_, p)| p);
    let six = moment.six.as_ref();
    let chance = period.and_then(|p| p.chance).or(six.and_then(|p| p.chance));
    let from = moment.wind_from;
    let all = [
        (
            "feels",
            moment.feels.map(|t| units.temperature(t).to_string()),
        ),
        ("wind", moment.wind.map(|w| units.wind(w).to_string())),
        ("gust", moment.gust.map(|w| units.wind(w).to_string())),
        ("wind-from", from.map(|d| units::direction(d).to_owned())),
        ("humidity", moment.humidity.map(round)),
        ("pressure", moment.pressure.map(round)),
        ("uv", moment.uv.map(round)),
        ("rain", period.and_then(|p| p.rain).map(|r| units.rain(r))),
        ("chance", chance.map(round)),
    ];
    let all = all.into_iter();
    all.filter_map(|(name, value)| Some(val(name, value?)))
        .collect()
}

fn show_hours(hours: &[&Moment], units: Units, zone: &TimeZone) -> Vec<Prop> {
    let rain = |m: &&Moment| m.period().and_then(|(_, p)| p.rain);
    vec![
        lines("hours", hours, |m| clock(m.time, zone)),
        lines("hour-temperatures", hours, |m| {
            units.temperature(m.temperature).to_string()
        }),
        lines("hour-icons", hours, |m| {
            symbols::read(m.symbol()).icon.to_owned()
        }),
        lines("hour-texts", hours, |m| symbols::read(m.symbol()).text),
        lines("hour-rains", hours, |m| {
            rain(m).map(|r| units.rain(r)).unwrap_or_default()
        }),
    ]
}

fn show_days(days: &[Day], at: At, units: Units, zone: &TimeZone) -> Vec<Prop> {
    let symbol = |d: &Day| symbols::read(symbols::by_day(&d.symbol));
    let sun = |d: &Day| match sun::of(d.date, at) {
        Sun::Times(rise, set) => [clock(rise, zone), clock(set, zone)],
        Sun::Up => ["up".to_owned(), "up".to_owned()],
        Sun::Down => ["down".to_owned(), "down".to_owned()],
    };
    vec![
        lines("days", days, |d| d.date.to_string()),
        lines("day-lows", days, |d| units.temperature(d.low).to_string()),
        lines("day-highs", days, |d| units.temperature(d.high).to_string()),
        lines("day-icons", days, |d| symbol(d).icon.to_owned()),
        lines("day-texts", days, |d| symbol(d).text),
        lines("day-rains", days, |d| {
            d.rain.map(|r| units.rain(r)).unwrap_or_default()
        }),
        lines("day-winds", days, |d| {
            let wind = d.wind.map(|w| units.wind(w).to_string());
            wind.unwrap_or_default()
        }),
        lines("sunrises", days, |d| sun(d)[0].clone()),
        lines("sunsets", days, |d| sun(d)[1].clone()),
    ]
}

/// Any number of seconds up to [`cache::SPREAD`]. It only has to be another one on each computer.
fn chance() -> i64 {
    let state = std::collections::hash_map::RandomState::new();
    (state.build_hasher().finish() % cache::SPREAD as u64) as i64
}

/// Until the input ends
pub fn run(io: Io, _: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let answers = sender.clone();
    let web = Curl::new(move |answer| drop(answers.send(Input::Answer(answer))));
    let out = SharedOut::new(io.output);
    let mut weather = Weather::new(out, web, place::path(), cache::folder(), chance);
    weather.start(Timestamp::now());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    loop {
        weather.tick(Timestamp::now());
        match inputs.recv_timeout(EVERY) {
            Ok(Input::Commands(commands)) => {
                let now = Timestamp::now();
                commands.into_iter().for_each(|c| weather.command(c, now));
            }
            Ok(Input::Answer(answer)) => weather.answer(answer, Timestamp::now()),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests;
