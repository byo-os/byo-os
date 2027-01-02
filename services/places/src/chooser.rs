//! What is in the panel and the sheet: a field to search, places, a map with a pin, and what was chosen.

use byo::Prop;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};
use byo_map::geo::{self, Place, Wanted};
use byo_map::saved::Saved;
use byo_map::search::Spot;

use crate::choice::{Choice, STEPS};

pub const WIDTH: f64 = 340.0;
const ROW: f64 = 40.0;
/// How many places one sees at once
const ROWS: f64 = 3.0;
const MAP: f64 = 220.0;
/// All else, without a radius
const REST: f64 = 120.0;

/// One of the places in the list
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    /// Wherever the computer is. Nobody finds out before someone chooses it.
    Here,
    Favorite(Spot),
    Recent(Spot),
    Found(Spot),
}

impl Entry {
    fn icon(&self) -> &'static str {
        match self {
            Self::Here => "sf:location fd:mark-location",
            Self::Favorite(_) => "sf:star fd:starred",
            Self::Recent(_) => "sf:clock fd:document-open-recent",
            Self::Found(_) => "sf:mappin fd:mark-location",
        }
    }

    fn texts(&self) -> (&str, &str) {
        match self {
            Self::Here => (tr!("Current Location"), ""),
            Self::Favorite(spot) | Self::Recent(spot) | Self::Found(spot) => {
                (&spot.name, &spot.detail)
            }
        }
    }
}

/// What someone wants with something in it
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    Nothing,
    /// Something was chosen. It goes on while `Input`.
    Input,
    Change,
    /// Come closer to what was just chosen, and remember it.
    Chosen(Spot),
    /// Find it on a server.
    Search(String),
    /// What the address of the place is
    Address(Place),
    /// Choose where the computer is.
    Here,
    /// That was it, for a sheet.
    Done,
}

pub struct Chooser {
    number: u64,
    pub choice: Choice,
    /// What was found, if someone has searched
    results: Option<Vec<Spot>>,
    /// How that goes, or what went wrong
    pub note: String,
    /// An answer will be there soon.
    pub is_waiting: bool,
    favorites: Vec<Spot>,
    recent: Vec<Spot>,
    selected: Option<usize>,
}

impl Chooser {
    pub fn new(number: u64) -> Self {
        Self {
            number,
            choice: Choice::default(),
            results: None,
            note: String::new(),
            is_waiting: false,
            favorites: Vec::new(),
            recent: Vec::new(),
            selected: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("l{}-{part}", self.number)
    }

    /// What gets the focus at first
    pub fn first(&self) -> String {
        self.id("find")
    }

    /// The view that the map is in
    pub fn map(&self) -> String {
        self.id("map")
    }

    pub fn height(&self) -> f64 {
        let radius = if self.choice.radius.is_some() {
            36.0
        } else {
            0.0
        };
        REST + ROWS * ROW + MAP + radius
    }

    /// Places that there are without asking anyone. Those of `maps` are from the app Maps.
    pub fn learn(&mut self, own: &Saved, maps: &Saved) {
        self.favorites.clone_from(&maps.favorites);
        self.recent.clear();
        for spot in own.recent.iter().chain(&maps.recent) {
            let is_there = |s: &Spot| s.place == spot.place;
            if !self.favorites.iter().any(is_there) && !self.recent.iter().any(is_there) {
                self.recent.push(spot.clone());
            }
        }
    }

    fn entries(&self) -> Vec<Entry> {
        match &self.results {
            Some(results) => results.iter().cloned().map(Entry::Found).collect(),
            None => {
                let favorites = self.favorites.iter().cloned().map(Entry::Favorite);
                let recent = self.recent.iter().cloned().map(Entry::Recent);
                [Entry::Here]
                    .into_iter()
                    .chain(favorites)
                    .chain(recent)
                    .collect()
            }
        }
    }

    /// These were found.
    pub fn found(&mut self, spots: Vec<Spot>) {
        self.note.clear();
        self.selected = None;
        self.results = Some(spots);
    }

    /// Somewhere else, which nobody has chosen in the list
    pub fn set(&mut self, choice: Choice) {
        if choice.place != self.choice.place {
            self.selected = None;
        }
        self.choice = choice;
    }

    /// The pin was put somewhere else. What was there doesn't count any more.
    pub fn put(&mut self, place: Place, name: Option<String>) {
        self.set(Choice {
            name: name.unwrap_or_default(),
            ..Choice::at(place, self.choice.radius)
        });
    }

    pub fn can_choose(&self) -> bool {
        self.choice.place.is_some()
    }

    // -- what it looks like -----------------------------------------------------------------------

    pub fn draw(&self, is_imperial: bool) -> Vec<Part> {
        let mut all = vec![
            Part::new("text-field", self.id("find"), |id, page| {
                let props = [
                    val("placeholder", tr!("Search for a place or address")),
                    val("purpose", "search"),
                    val("spelling", "off"),
                    val("events", "input,change"),
                    val("class", "w-full shrink-0"),
                ];
                page.put("text-field", id, &props);
            }),
            self.draw_list(),
        ];
        if !self.note.is_empty() {
            let class = "w-full shrink-0 text-xs text-fg-muted";
            all.push(Part::note(
                self.id("note"),
                &self.note,
                class,
                self.is_waiting,
            ));
        }
        // What is in it isn't drawn here.
        all.push(Part::new("view", self.map(), |id, page| {
            let class = format!("w-full h-[{MAP}px] shrink-0 overflow-clip rounded-lg");
            page.view(id, &class, |_| ());
        }));
        all.push(self.draw_chosen());
        all.extend(self.draw_radius(is_imperial));
        all
    }

    fn draw_list(&self) -> Part {
        let entries = self.entries();
        Part::new("view", self.id("box"), |id, page| {
            let class = format!(
                "w-full h-[{}px] shrink-0 flex-col overflow-clip skin-field",
                ROW * ROWS + 2.0
            );
            page.view(id, &class, |page| {
                if entries.is_empty() {
                    let class = "w-full h-full flex-col items-center justify-center";
                    return page.view(&self.id("none"), class, |page| {
                        let id = self.id("none-text");
                        page.text(&id, tr!("No results"), "text-sm text-fg-muted");
                    });
                }
                let selected = self.selected.map_or(String::new(), |i| i.to_string());
                let props = [
                    val("count", entries.len().to_string()),
                    val("item-height", ROW.to_string()),
                    val("selected", selected),
                    val("aria-label", tr!("Places")),
                    val("class", "w-full h-full"),
                ];
                page.put_with("list-view", &self.id("list"), &props, |page| {
                    for (i, entry) in entries.iter().enumerate() {
                        self.draw_entry(i, entry, page);
                    }
                });
            });
        })
    }

    fn draw_entry(&self, index: usize, entry: &Entry, page: &mut Page) {
        let is_selected = self.selected == Some(index);
        let id = self.id(&format!("item-{index}"));
        let class = "w-full h-full flex-row items-center px-2.5 gap-2.5";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", &id, &props, |page| {
            let class = format!("shrink-0 opacity-70 {}", lists::label(is_selected));
            page.any_icon(&format!("{id}-icon"), entry.icon(), 16.0, &class);
            page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                let (name, detail) = entry.texts();
                let class = format!("w-full text-sm truncate {}", lists::label(is_selected));
                page.text(&format!("{id}-name"), name, &class);
                if !detail.is_empty() {
                    let class = format!("w-full text-xs truncate {}", lists::detail(is_selected));
                    page.text(&format!("{id}-detail"), detail, &class);
                }
            });
        });
    }

    fn draw_chosen(&self) -> Part {
        Part::new("view", self.id("chosen"), |id, page| {
            let class = "w-full min-h-9 shrink-0 flex-row items-center gap-2";
            page.view(id, class, |page| {
                page.view(&self.id("about"), "flex-1 min-w-0 flex-col", |page| {
                    let Some(label) = self.choice.label() else {
                        let class = "w-full text-xs text-fg-muted";
                        let hint = tr!("Click the map to drop a pin");
                        return page.text(&self.id("name"), hint, class);
                    };
                    let class = "w-full text-sm font-semibold text-fg truncate";
                    page.text(&self.id("name"), &label, class);
                    let at = self.choice.place.map(Place::label).unwrap_or_default();
                    let detail = match &self.choice.address {
                        address if !address.is_empty() => address,
                        _ => &at,
                    };
                    if *detail != label {
                        let class = "w-full text-xs text-fg-muted truncate";
                        page.text(&self.id("address"), detail, class);
                    }
                });
                if self.choice.place.is_some() && self.choice.address.is_empty() {
                    let props = [val("label", tr!("Find Address")), val("class", "shrink-0")];
                    page.put("button", &self.id("lookup"), &props);
                }
            });
        })
    }

    fn draw_radius(&self, is_imperial: bool) -> Option<Part> {
        let (step, radius) = self.choice.step().zip(self.choice.radius)?;
        Some(Part::new("view", self.id("around"), |id, page| {
            page.view(id, "w-full shrink-0 flex-row items-center gap-3", |page| {
                // Translators: How far around a place something counts
                let label = trc!("map", "Radius");
                page.text(&self.id("radius-label"), label, "shrink-0 text-sm text-fg");
                let props = [
                    val("min", "0"),
                    val("max", STEPS.to_string()),
                    val("value", step.to_string()),
                    val("ticks", "0"),
                    val("aria-label", label),
                    val("class", "flex-1 min-w-0"),
                    flag("plain"),
                ];
                page.put("slider", &self.id("radius"), &props);
                let text = geo::distance(radius, is_imperial);
                let class = "w-16 shrink-0 text-end text-sm text-fg-muted";
                page.text(&self.id("radius-text"), &text, class);
            });
        }))
    }

    // -- what people do ---------------------------------------------------------------------------

    /// `None` if this isn't for us
    pub fn event(&mut self, kind: &str, part: &str, props: &[Prop]) -> Option<Told> {
        let value = get(props, "value").unwrap_or_default();
        let current = || get(props, "current").and_then(|c| c.parse::<usize>().ok());
        Some(match (part, kind) {
            ("find", "input" | "change") if has(props, "entered") => self.search(value),
            ("find", "input" | "change") => {
                if value.is_empty() && self.results.take().is_some() {
                    self.selected = None;
                    self.note.clear();
                }
                Told::Nothing
            }
            ("list", "select") if get(props, "selected") == Some("") => Told::Nothing,
            ("list", "select") => match current() {
                Some(index) => self.pick(index),
                None => Told::Nothing,
            },
            ("list", "open") if self.can_choose() => Told::Done,
            ("list", "open" | "range") => Told::Nothing,
            ("lookup", "press") => Told::Address(self.choice.place?),
            ("radius", "input" | "change") => {
                self.choice.set_step(value.parse().ok()?);
                match kind {
                    "input" => Told::Input,
                    _ => Told::Change,
                }
            }
            _ => return None,
        })
    }

    /// Nobody has to be asked where a pair of numbers is.
    fn search(&mut self, text: &str) -> Told {
        let text = text.trim();
        if text.is_empty() {
            return Told::Nothing;
        }
        let place = match geo::read_link(text) {
            Some(Wanted::Search(text)) => return Told::Search(text),
            Some(Wanted::At(place, _)) => Some(place),
            None => geo::read_place(text),
        };
        match place {
            Some(place) => {
                self.found(vec![Spot::at(place)]);
                self.pick(0)
            }
            None => Told::Search(text.to_owned()),
        }
    }

    fn pick(&mut self, index: usize) -> Told {
        let spot = match self.entries().into_iter().nth(index) {
            Some(Entry::Here) => {
                self.selected = Some(index);
                return Told::Here;
            }
            Some(Entry::Favorite(spot) | Entry::Recent(spot) | Entry::Found(spot)) => spot,
            None => return Told::Nothing,
        };
        self.selected = Some(index);
        let choice = Choice::of(&spot, self.choice.radius);
        // A place without a name has its numbers there, which aren't one.
        self.choice = match spot.name == spot.place.label() {
            true => Choice {
                name: String::new(),
                ..choice
            },
            false => choice,
        };
        Told::Chosen(spot)
    }
}
