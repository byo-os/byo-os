//! What someone sees while they choose who gets something: a sheet of the window, or a panel next to a button.

use std::time::Instant;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut};

use crate::choices::{Choices, Person};
use crate::content::Content;
use crate::target::Target;

pub const WIDTH: f64 = 360.0;

/// It scrolls if there is more.
const HIGHEST: f64 = 640.0;

/// How much of the screen a sheet can have before the window daemon has said how much space there is
const SHARE_OF_SCREEN: f64 = 0.75;

/// Between it and the edges of the screen, and what it is next to
const EDGE: f64 = 8.0;
const GAP: f64 = 4.0;

/// Between the upper edge and what there is to choose
const TOP: f64 = 12.0;
/// The title of the other pages, with and without a note
const TITLE: f64 = 48.0;
const NOTED: f64 = 66.0;
/// With what is shared, next to two buttons, or with only one
const FOOT: f64 = 80.0;
const LOW_FOOT: f64 = 52.0;
const CELLS: f64 = 72.0;
/// Five and a half of these are as wide as the sheet, so one sees that there are more.
const CELL: f64 = 64.0;
const LINE: f64 = 32.0;
const LABEL: f64 = 26.0;
const FIELD: f64 = 40.0;
/// The same for fingers, on a phone. The controls in them are larger there, too.
const PHONE_FOOT: f64 = 100.0;
const PHONE_LOW_FOOT: f64 = 60.0;
const PHONE_LINE: f64 = 44.0;
const PHONE_FIELD: f64 = 48.0;
const SPACE: f64 = 10.0;

/// With fewer people than these, they are in one row with the apps.
const OWN_ROW: usize = 3;

/// How many people are shown before they scroll
const ROWS: usize = 6;

/// In front of windows and panels, but not of menus
const ORDER: &str = "899000";

/// How many apps are there that only open it, until someone wants to see all
const OPENERS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Stage {
    #[default]
    Choose,
    /// Which targets there are, and in which order
    Edit,
    /// Looking for someone to send it to
    People,
}

/// Something that can be chosen
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Target(Target),
    Person(Person),
    /// Look for someone else.
    Someone,
    /// Show all apps that can open it.
    More,
}

/// All that is there to choose from now. What someone clicks on is looked up here, so it is what they saw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offer {
    pub people: Vec<Person>,
    /// There is a program for mail, and someone who knows people.
    pub has_people: bool,
    pub apps: Vec<Target>,
    pub actions: Vec<Target>,
    pub openers: Vec<Target>,
    /// All that there are, for the page where they are chosen
    pub every: Vec<Target>,
}

pub struct Sheet {
    pub number: u64,
    /// What the app has made
    pub object: String,
    pub props: Vec<Prop>,
    pub content: Content,
    /// The window that it is a sheet of
    pub parent: Option<String>,
    /// What the panel is next to, if it is one, once that is known
    pub anchor: Option<[f64; 4]>,
    pub screen: (f64, f64),
    /// It comes from below, as wide as the screen.
    pub is_phone: bool,
    /// The screen that a panel is on, if there are several
    pub on: Option<String>,
    pub seat: String,
    pub stage: Stage,
    pub offer: Offer,
    /// What Enter would choose
    pub current: Option<String>,
    pub shows_all: bool,
    pub query: String,
    pub found: Vec<Person>,
    /// The most people that there were while someone looked for them, up to `ROWS`
    rows: usize,
    /// How high it can be
    pub limit: f64,
    pub since: Instant,
    /// Someone has chosen something, or closed it. The app destroys it.
    pub is_over: bool,
    pub choices: Choices,
    drawn: (Vec<Prop>, Parts),
}

/// What is in the ID of an object for one of a setting, which can have anything in it
pub fn key_of(id: &str) -> String {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let fine = id.chars().map(|c| match c {
        c if is_fine(c) => c.to_string(),
        // Two different ones must never look the same.
        c => format!("_{:x}_", u32::from(c)),
    });
    fine.collect()
}

/// Below something, or above it if there is more space. All of it is on the screen.
pub fn place([x, y, w, h]: [f64; 4], size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let inside = |at: f64, size: f64, all: f64| at.min(all - EDGE - size).max(EDGE);
    let below = y + h + GAP;
    let is_above = screen.1 - EDGE - below < size.1 && y - EDGE > screen.1 - below;
    let top = if is_above { y - GAP - size.1 } else { below };
    (
        inside(x + w / 2.0 - size.0 / 2.0, size.0, screen.0),
        inside(top, size.1, screen.1),
    )
}

/// Where an arrow key goes from something, if these are in lines and only the short ones are next to each other
pub fn step(lines: &[Vec<String>], current: Option<&str>, key: &str) -> Option<String> {
    const KEYS: [&str; 6] = [
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
        "Home",
        "End",
    ];
    if !KEYS.contains(&key) {
        return None;
    }
    let at = current.and_then(|current| {
        let mut lines = lines.iter().enumerate();
        lines.find_map(|(i, line)| Some((i, line.iter().position(|k| k == current)?)))
    });
    let last = lines.len().checked_sub(1)?;
    let Some((line, column)) = at else {
        let line = if key == "ArrowUp" { last } else { 0 };
        return lines[line].first().cloned();
    };
    let in_line = |line: usize, column: usize| {
        let line = &lines[line];
        line.get(column.min(line.len().saturating_sub(1))).cloned()
    };
    match key {
        "ArrowLeft" => in_line(line, column.saturating_sub(1)),
        "ArrowRight" => in_line(line, column + 1),
        "ArrowUp" => in_line(line.saturating_sub(1), column),
        "ArrowDown" => in_line((line + 1).min(last), column),
        "Home" => lines[0].first().cloned(),
        "End" => lines[last].last().cloned(),
        _ => None,
    }
}

impl Sheet {
    pub fn new(number: u64, object: &str, now: Instant) -> Self {
        Self {
            number,
            object: object.to_owned(),
            props: Vec::new(),
            content: Content::default(),
            parent: None,
            anchor: None,
            screen: (1280.0, 800.0),
            is_phone: false,
            on: None,
            seat: String::new(),
            stage: Stage::default(),
            offer: Offer::default(),
            current: None,
            shows_all: false,
            query: String::new(),
            found: Vec::new(),
            rows: 0,
            limit: HIGHEST,
            since: now,
            is_over: false,
            choices: Choices::default(),
            drawn: (Vec::new(), Parts::default()),
        }
    }

    pub fn id(&self, part: &str) -> String {
        format!("s{}-{part}", self.number)
    }

    fn openers(&self) -> &[Target] {
        let all = &self.offer.openers;
        let is_cut = !self.shows_all && all.len() > OPENERS + 1;
        if is_cut { &all[..OPENERS] } else { all }
    }

    /// Whether there are enough people for a row of their own
    fn has_own_row(&self) -> bool {
        self.offer.has_people && self.offer.people.len() >= OWN_ROW
    }

    /// Whether there is a row with the apps, and maybe with people in front of them
    fn has_apps_row(&self) -> bool {
        !self.offer.apps.is_empty() || (self.offer.has_people && !self.has_own_row())
    }

    /// What can be chosen, in lines, with a key for each
    pub fn lines(&self) -> Vec<Vec<(String, Item)>> {
        let person = |p: &Person| {
            let key = key_of(&format!("who:{}", p.address));
            (key, Item::Person(p.clone()))
        };
        let target = |t: &Target| (key_of(&t.id), Item::Target(t.clone()));
        let mut lines = Vec::new();
        match self.stage {
            Stage::Choose => {
                let mut people: Vec<_> = self.offer.people.iter().map(person).collect();
                let mut apps: Vec<_> = self.offer.apps.iter().map(target).collect();
                let someone = ("someone".to_owned(), Item::Someone);
                match (self.offer.has_people, people.len()) {
                    (false, _) => people.clear(),
                    // Next to nobody, it isn't what most look for first.
                    (true, 0) => apps.push(someone),
                    (true, _) => people.push(someone),
                }
                if self.has_own_row() {
                    lines.push(people);
                } else {
                    apps.splice(0..0, people);
                }
                lines.push(apps);
                lines.extend(self.offer.actions.iter().map(|t| vec![target(t)]));
                let openers = self.openers();
                lines.extend(openers.iter().map(|t| vec![target(t)]));
                if openers.len() < self.offer.openers.len() {
                    lines.push(vec![("more".to_owned(), Item::More)]);
                }
            }
            Stage::Edit => lines.extend(self.offer.every.iter().map(|t| vec![target(t)])),
            Stage::People => lines.extend(self.found.iter().map(|p| vec![person(p)])),
        }
        lines.retain(|l| !l.is_empty());
        lines
    }

    /// Show another page.
    pub fn go(&mut self, stage: Stage, found: Vec<Person>) {
        self.stage = stage;
        self.current = None;
        self.query.clear();
        self.rows = found.len().min(ROWS);
        self.found = found;
    }

    /// Show who was found for what someone writes. An address that nobody has yet can be used as it is.
    pub fn find(&mut self, mut found: Vec<Person>) {
        let query = self.query.trim();
        if crate::is_address(query) && !found.iter().any(|p| p.address == query) {
            let person = Person {
                name: query.to_owned(),
                address: query.to_owned(),
            };
            found.insert(0, person);
        }
        self.rows = self.rows.max(found.len().min(ROWS));
        self.found = found;
        self.current = self
            .lines()
            .first()
            .and_then(|l| Some(l.first()?.0.clone()));
    }

    pub fn item(&self, key: &str) -> Option<Item> {
        let mut all = self.lines().into_iter().flatten();
        all.find(|(k, _)| k == key).map(|(_, item)| item)
    }

    /// How high all of it is. Everything has a fixed height, so that it is right from the start.
    fn content_height(&self) -> f64 {
        let list = |count: usize| match count {
            0 => 0.0,
            count => count as f64 * self.line() + 10.0 + SPACE,
        };
        let field = if self.is_phone { PHONE_FIELD } else { FIELD };
        let offer = &self.offer;
        let rest = match self.stage {
            Stage::Choose => {
                let cells = |is_there: bool| if is_there { CELLS + SPACE } else { 0.0 };
                let openers = self.openers().len();
                let more = usize::from(openers < offer.openers.len());
                let label = if openers > 0 { LABEL } else { 0.0 };
                cells(self.has_own_row())
                    + cells(self.has_apps_row())
                    + list(offer.actions.len())
                    + label
                    + list(openers + more)
            }
            Stage::Edit => {
                let actions = offer.every.iter().filter(|t| t.is_action()).count();
                let apps = offer.every.len() - actions;
                let group = |count: usize| match count {
                    0 => 0.0,
                    count => LABEL + list(count),
                };
                list(1) + group(apps) + group(actions) + LABEL
            }
            // It only grows while someone types. Without anybody, there is space to say so.
            Stage::People if self.rows == 0 => field + LABEL,
            Stage::People => field + list(self.rows),
        };
        let (above, below) = self.around();
        above + rest + below + 2.0
    }

    /// How high something in a list is
    fn line(&self) -> f64 {
        if self.is_phone { PHONE_LINE } else { LINE }
    }

    /// What is above and below that which scrolls
    fn around(&self) -> (f64, f64) {
        let (foot, low) = match self.is_phone {
            true => (PHONE_FOOT, PHONE_LOW_FOOT),
            false => (FOOT, LOW_FOOT),
        };
        match self.stage {
            Stage::Choose => (TOP, foot),
            Stage::Edit => (NOTED, low),
            Stage::People => (TITLE, foot),
        }
    }

    /// Until the window daemon says how much space there is, or it is known where the panel goes
    pub fn guess_limit(&mut self) {
        self.limit = HIGHEST.min(self.screen.1 * SHARE_OF_SCREEN);
    }

    pub fn size(&self) -> (f64, f64) {
        let (above, below) = self.around();
        let most = self.limit.min(HIGHEST).max(above + LINE + below);
        let width = if self.is_phone { self.screen.0 } else { WIDTH };
        (width, self.content_height().min(most).round())
    }

    fn root(&self) -> (&'static str, String) {
        match self.parent {
            Some(_) => ("app-window", self.id("window")),
            None => ("view", self.id("over")),
        }
    }

    fn draw(&self) -> (Vec<Prop>, Vec<Part>) {
        let (width, height) = self.size();
        // Nobody but the person in front of it can choose anything here.
        let mut props = vec![flag("only-people")];
        let Some(parent) = &self.parent else {
            // Nobody sees it before we know where it goes, but clicks don't go anywhere else.
            let class = match self.is_phone {
                true => "absolute left-0 top-0 w-full h-full pointer-events-auto bg-black/40",
                false => "absolute left-0 top-0 w-full h-full pointer-events-auto",
            };
            props.extend([
                val("order", ORDER),
                val("class", class),
                val("events", "pointerdown"),
                flag("focus-over"),
            ]);
            props.extend(self.on.as_ref().map(|screen| val("screen", &**screen)));
            let at = self.anchor.map(|a| place(a, (width, height), self.screen));
            let panel = at.map(|(x, y)| {
                Part::new("view", self.id("panel"), |id, page| {
                    // What is at the edge of the screen is below its content.
                    let class = match self.is_phone {
                        true => format!(
                            "absolute left-0 bottom-0 w-full h-safe-bottom-offset-[{height}px] pb-safe \
                             rounded-t-window bg-surface shadow-xl overflow-clip pointer-events-auto"
                        ),
                        false => format!(
                        "absolute left-[{x:.0}px] top-[{y:.0}px] w-[{width}px] h-[{height}px] rounded-window \
                         border border-line bg-surface shadow-xl overflow-clip pointer-events-auto"
                    ),
                    };
                    // What is below it shouldn't get that.
                    let props = [val("class", class), val("events", "pointerdown")];
                    page.put_with("view", id, &props, |page| self.body(page));
                })
            });
            return (props, panel.into_iter().collect());
        };
        props.extend([
            val("title", "Share"),
            val("parent", &**parent),
            flag("sheet"),
            flag("modal"),
            flag("fixed"),
            val("width", width.to_string()),
            val("height", height.to_string()),
        ]);
        let body = Part::new("view", self.id("frame"), |id, page| {
            let class = "w-full h-full skin-window-content rounded-concentric overflow-clip";
            page.view(id, class, |page| self.body(page));
        });
        (props, vec![body])
    }

    /// All of it, for those who haven't seen anything of it
    pub fn whole(&mut self) -> Vec<u8> {
        let (props, parts) = self.draw();
        let (kind, id) = self.root();
        let mut page = Page::new(());
        page.put_with(kind, &id, &props, |page| {
            parts.iter().cloned().for_each(|part| part.draw(page));
        });
        self.drawn = (props, Parts::default());
        // Remember what was sent.
        let mut same = Page::new(());
        self.drawn.1.update_in(kind, &id, parts, &mut same);
        page.commands
    }

    /// Only what is different
    pub fn update(&mut self, page: &mut Page) {
        let (props, parts) = self.draw();
        let (kind, id) = self.root();
        if props != self.drawn.0 {
            page.put(kind, &id, &props);
            self.drawn.0 = props;
        }
        self.drawn.1.update_in(kind, &id, parts, page);
    }

    fn body(&self, page: &mut Page) {
        let props = [
            val("class", "w-full h-full flex-col"),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", &self.id("body"), &props, |page| {
            self.head(page);
            // Each has its own, so that they don't begin where another one was scrolled to.
            let (name, draw): (_, fn(&Self, &mut Page)) = match self.stage {
                Stage::Choose => ("choose", Self::choose),
                Stage::Edit => ("edit", Self::edit),
                Stage::People => ("people", Self::people),
            };
            let class = "w-full flex-1 min-h-0";
            page.scroll(&self.id(name), class, "flex-col gap-[10px]", |page| {
                draw(self, page);
            });
            self.foot(page);
        });
    }

    fn button(&self, name: &str, label: &str, class: &str, page: &mut Page) {
        let props = [val("label", label), val("class", class)];
        page.put("button", &self.id(name), &props);
    }

    /// What is shared, next to what is for all of the sheet
    fn foot(&self, page: &mut Page) {
        let height = self.around().1;
        let class = format!(
            "w-full h-[{height}px] shrink-0 flex-row items-center gap-3 px-4 border-t border-line-faint"
        );
        page.view(&self.id("foot"), &class, |page| {
            let other = match self.stage {
                Stage::Choose => ("change", "Edit Actions…"),
                Stage::People => ("back", "Back"),
                Stage::Edit => {
                    page.view(&self.id("foot-space"), "flex-1", |_| ());
                    return self.button("back", "Done", "shrink-0", page);
                }
            };
            self.picture(page);
            self.lines_of("about", &self.content.name(), &self.content.note(), page);
            page.view(&self.id("buttons"), "shrink-0 flex-col gap-2", |page| {
                self.button(other.0, other.1, "w-full", page);
                self.button("close", "Cancel", "w-full", page);
            });
        });
    }

    /// The title of a page. The first one needs none.
    fn head(&self, page: &mut Page) {
        let height = self.around().0;
        let class = format!("w-full h-[{height}px] shrink-0 flex-row items-center px-4");
        page.view(&self.id("head"), &class, |page| match self.stage {
            Stage::Choose => {}
            Stage::Edit => {
                let note = "Drag items to rearrange them";
                self.lines_of("page", "Edit Actions", note, page);
            }
            Stage::People => self.lines_of("page", "Send To", "", page),
        });
    }

    fn lines_of(&self, name: &str, title: &str, note: &str, page: &mut Page) {
        let class = "flex-1 min-w-0 flex-col gap-0.5";
        page.view(&self.id(name), class, |page| {
            let class = "w-full text-sm font-semibold text-fg truncate";
            page.text(&self.id(&format!("{name}-title")), title, class);
            if !note.is_empty() {
                let class = "w-full text-xs text-fg-muted truncate";
                page.text(&self.id(&format!("{name}-note")), note, class);
            }
        });
    }

    fn picture(&self, page: &mut Page) {
        let id = self.id("picture");
        let path = |path: &std::path::Path| val("path", path.to_string_lossy());
        page.view(
            &self.id("picture-box"),
            "w-12 h-12 shrink-0 items-center justify-center",
            |page| match &self.content.files[..] {
                [file] if !file.is_folder() => {
                    let props = [
                        path(&file.path),
                        val("type", file.kind()),
                        val("size", "48"),
                    ];
                    page.put_with("thumbnail", &id, &props, |page| {
                        page.put("file-icon", &format!("{id}-icon"), &props);
                    });
                }
                [file, ..] => {
                    page.put("file-icon", &id, &[path(&file.path), val("size", "48")]);
                }
                [] => {
                    let name = match self.content.url.is_some() {
                        true => "sf:link fd:insert-link",
                        false => "sf:text.alignleft fd:text-x-generic",
                    };
                    page.put("icon", &id, &[val("name", name), val("size", "32")]);
                }
            },
        );
    }

    fn icon(&self, id: &str, name: &str, size: u32, page: &mut Page) {
        if name.starts_with('$') {
            let class = format!("w-[{size}px] h-[{size}px] shrink-0");
            let props = [val("class", class), val("background-image", name)];
            return page.put("view", id, &props);
        }
        let props = [val("name", name), val("size", size.to_string())];
        page.put("icon", id, &props);
    }

    fn look(&self, key: &str) -> &'static str {
        match self.current.as_deref() == Some(key) {
            true => "bg-highlight",
            false => "hover:bg-hover",
        }
    }

    /// People or apps next to each other
    fn cells(&self, name: &str, all: &[(String, Item)], page: &mut Page) {
        let class = format!("w-full h-[{CELLS}px] shrink-0 flex-row px-3 overflow-x-scroll");
        page.view(&self.id(name), &class, |page| {
            for (key, item) in all {
                let id = self.id(&format!("i-{key}"));
                let (label, picture) = match item {
                    Item::Target(target) => (target.name.as_str(), target.icon.as_str()),
                    Item::Person(person) => (person.name.as_str(), "sf:person.crop.circle"),
                    _ => ("Contacts…", "sf:person.badge.plus fd:contact-new"),
                };
                let class = format!(
                    "w-[{CELL}px] h-[{CELLS}px] shrink-0 flex-col items-center justify-center gap-1 px-0.5 rounded-xl {}",
                    self.look(key)
                );
                let props = [
                    val("class", class),
                    val("events", "click"),
                    val("label", label),
                ];
                page.put_with("view", &id, &props, |page| {
                    // Symbols are smaller than icons of apps, which fill all of it.
                    let size = match item {
                        Item::Person(_) => 36,
                        _ if picture.starts_with("sf:") => 28,
                        _ => 40,
                    };
                    let class = "w-10 h-10 shrink-0 items-center justify-center";
                    page.view(&format!("{id}-box"), class, |page| {
                        self.icon(&format!("{id}-icon"), picture, size, page);
                    });
                    let class = "w-full text-[11px] text-fg text-center truncate";
                    page.text(&format!("{id}-name"), label, class);
                });
            }
        });
    }

    /// Things below each other, each with what `more` puts at its end
    fn list(
        &self,
        name: &str,
        all: &[(String, Item)],
        page: &mut Page,
        more: impl Fn(&str, &Item, &mut Page),
    ) {
        if all.is_empty() {
            return;
        }
        page.view(&self.id(&format!("{name}-box")), "w-full shrink-0 px-3", |page| {
            let class = "w-full flex-col p-1 rounded-card border border-line-faint bg-raised";
            page.view(&self.id(name), class, |page| {
                for (key, item) in all {
                    let id = self.id(&format!("i-{key}"));
                    let height = self.line();
                    let class = format!(
                        "w-full h-[{height}px] shrink-0 flex-row items-center gap-2.5 px-2 rounded-concentric {}",
                        self.look(key)
                    );
                    let (label, icon) = match item {
                        Item::Target(target) => (target.name.clone(), target.icon.as_str()),
                        Item::Person(person) => (person.name.clone(), "sf:person.crop.circle"),
                        _ => ("All Apps…".to_owned(), "sf:ellipsis.circle fd:view-more"),
                    };
                    let props = [
                        val("class", class),
                        val("events", "click"),
                        val("label", label.as_str()),
                    ];
                    page.put_with("view", &id, &props, |page| {
                        self.icon(&format!("{id}-icon"), icon, 18, page);
                        let class = "flex-1 min-w-0 text-sm text-fg truncate";
                        page.text(&format!("{id}-name"), &label, class);
                        more(key, item, page);
                    });
                }
            });
        });
    }

    fn label(&self, name: &str, text: &str, page: &mut Page) {
        let class = "w-full h-4 shrink-0 px-5";
        page.view(&self.id(&format!("{name}-label")), class, |page| {
            let class = "text-xs font-semibold text-fg-muted";
            page.text(&self.id(&format!("{name}-text")), text, class);
        });
    }

    fn choose(&self, page: &mut Page) {
        let mut lines = self.lines().into_iter();
        if self.has_own_row()
            && let Some(people) = lines.next()
        {
            self.cells("who", &people, page);
        }
        if self.has_apps_row()
            && let Some(apps) = lines.next()
        {
            self.cells("apps", &apps, page);
        }
        let rest: Vec<_> = lines.flatten().collect();
        let (actions, openers) = rest.split_at(self.offer.actions.len().min(rest.len()));
        self.list("actions", actions, page, |_, _, _| ());
        if !openers.is_empty() {
            self.label("openers", "Open with", page);
            self.list("openers", openers, page, |_, _, _| ());
        }
    }

    fn edit(&self, page: &mut Page) {
        let class = "w-full h-[42px] shrink-0 flex-row items-center justify-between px-5";
        page.view(&self.id("recent"), class, |page| {
            let text = "Show recently used first";
            page.text(&self.id("recent-text"), text, "text-sm text-fg");
            self.switch("recent-switch", !self.choices.keeps_order, page);
        });
        let all: Vec<_> = self.lines().into_iter().flatten().collect();
        let (actions, apps): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|(_, item)| matches!(item, Item::Target(t) if t.is_action()));
        for (name, label, all) in [
            ("all-apps", "Apps", apps),
            ("all-actions", "Actions", actions),
        ] {
            if !all.is_empty() {
                self.label(name, label, page);
                self.targets(name, &all, page);
            }
        }
        let class = "w-full h-4 shrink-0 px-5";
        page.view(&self.id("hint-box"), class, |page| {
            let text = "To add more, put files in ~/.config/byo-os/share";
            page.text(&self.id("hint"), text, "text-xs text-fg-faint");
        });
    }

    /// All that there are of a kind, to put them into another order and turn them on or off
    fn targets(&self, name: &str, all: &[(String, Item)], page: &mut Page) {
        page.view(
            &self.id(&format!("{name}-box")),
            "w-full shrink-0 px-3",
            |page| {
                let row = |key: &String| self.id(&format!("i-{key}"));
                let order: Vec<_> = all.iter().map(|(key, _)| row(key)).collect();
                let class = "w-full p-1 rounded-card border border-line-faint bg-raised";
                let props = [
                    flag("plain"),
                    val("order", order.join("\n")),
                    val("class", class),
                ];
                page.put_with("form-group", &self.id(name), &props, |page| {
                    for (key, item) in all {
                        let Item::Target(target) = item else {
                            continue;
                        };
                        let class = format!("px-2 rounded-concentric {}", self.look(key));
                        let props = [
                            val("label", target.name.as_str()),
                            val("icon", target.icon.as_str()),
                            flag("movable"),
                            val("class", class),
                        ];
                        page.put_with("form-row", &row(key), &props, |page| {
                            self.switch(&format!("on-{key}"), self.choices.is_on(target), page);
                        });
                    }
                });
            },
        );
    }

    fn switch(&self, name: &str, is_on: bool, page: &mut Page) {
        let props = [val("checked", is_on.to_string()), val("events", "change")];
        page.put("switch", &self.id(name), &props);
    }

    fn people(&self, page: &mut Page) {
        page.view(&self.id("field-box"), "w-full shrink-0 px-3", |page| {
            let props = [
                val("placeholder", "Name or email address"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", &self.id("field"), &props);
        });
        let all: Vec<_> = self.lines().into_iter().flatten().collect();
        self.list("found", &all, page, |key, item, page| {
            if let Item::Person(person) = item
                && person.name != person.address
            {
                let id = self.id(&format!("i-{key}-address"));
                let class = "shrink-0 text-xs text-fg-muted";
                page.text(&id, &cut(&person.address, 26), class);
            }
        });
        if all.is_empty() && !self.query.trim().is_empty() {
            self.label("nobody", "No results", page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys() {
        let line = |keys: &str| keys.chars().map(String::from).collect::<Vec<_>>();
        let lines = [line("abc"), line("d"), line("ef")];
        let go = |from, key| step(&lines, from, key).unwrap_or_default();
        assert_eq!(go(None, "ArrowDown"), "a");
        assert_eq!(go(None, "ArrowUp"), "e");
        assert_eq!(go(Some("b"), "ArrowRight"), "c");
        assert_eq!(go(Some("c"), "ArrowRight"), "c");
        assert_eq!(go(Some("c"), "ArrowDown"), "d");
        assert_eq!(go(Some("d"), "ArrowDown"), "e");
        assert_eq!(go(Some("f"), "ArrowDown"), "f");
        assert_eq!(go(Some("gone"), "ArrowLeft"), "a");
        assert_eq!(go(Some("a"), "End"), "f");
        assert_eq!(step(&[], None, "ArrowDown"), None);
        assert_eq!(step(&lines, None, "Shift"), None);
    }

    #[test]
    fn keys_are_different() {
        assert_eq!(key_of("app:byo-notes"), "app_3a_byo-notes");
        assert_ne!(key_of("a.b"), key_of("a_b"));
        assert_ne!(key_of("a_2e_b"), key_of("a.b"));
    }

    #[test]
    fn for_fingers() {
        let mut sheet = Sheet::new(1, "app:s", Instant::now());
        sheet.offer.actions = crate::target::actions();
        let (_, high) = sheet.size();
        (sheet.is_phone, sheet.screen) = (true, (390.0, 844.0));
        assert_eq!(sheet.size().0, 390.0);
        let more = sheet.offer.actions.len() as f64 * (PHONE_LINE - LINE);
        assert_eq!(sheet.size().1, high + more + PHONE_FOOT - FOOT);
        // Without a window, it is at the lower edge, too.
        sheet.anchor = Some([10.0, 10.0, 20.0, 20.0]);
        let commands = String::from_utf8(sheet.whole()).unwrap();
        assert!(commands.contains("left-0 bottom-0 w-full"), "{commands}");
    }

    #[test]
    fn next_to_a_button() {
        let screen = (1000.0, 800.0);
        let size = (360.0, 400.0);
        assert_eq!(
            place([500.0, 40.0, 40.0, 24.0], size, screen),
            (340.0, 68.0)
        );
        assert_eq!(
            place([980.0, 700.0, 20.0, 24.0], size, screen),
            (632.0, 296.0)
        );
    }

    #[test]
    fn few_people_are_next_to_the_apps() {
        let person = |i: usize| Person {
            name: format!("P{i}"),
            address: format!("p{i}@x.org"),
        };
        let mut sheet = Sheet::new(1, "app:s", Instant::now());
        sheet.offer.apps = crate::target::actions()[..2].to_vec();
        let rows = |sheet: &Sheet| {
            let name = |(_, item): (String, Item)| match item {
                Item::Person(person) => person.name,
                Item::Target(_) => "app".to_owned(),
                _ => "+".to_owned(),
            };
            let line = |line: Vec<_>| line.into_iter().map(name).collect::<Vec<_>>().join(" ");
            sheet.lines().into_iter().map(line).collect::<Vec<_>>()
        };
        assert_eq!(rows(&sheet), ["app app"]);
        sheet.offer.has_people = true;
        let low = sheet.size().1;
        assert_eq!(rows(&sheet), ["app app +"]);
        sheet.offer.people = (0..2).map(person).collect();
        assert_eq!(rows(&sheet), ["P0 P1 + app app"]);
        assert_eq!(sheet.size().1, low);
        sheet.offer.people = (0..3).map(person).collect();
        assert_eq!(rows(&sheet), ["P0 P1 P2 +", "app app"]);
        assert_eq!(sheet.size().1, low + CELLS + SPACE);
        // Nobody can be written to without a program for mail.
        sheet.offer.has_people = false;
        assert_eq!(rows(&sheet), ["app app"]);
        sheet.offer.has_people = true;
        sheet.offer.apps.clear();
        assert_eq!(rows(&sheet), ["P0 P1 P2 +"]);
    }

    #[test]
    fn as_high_as_what_is_in_it() {
        let people = |count: usize| {
            let all = (0..count).map(|i| Person {
                name: format!("P{i}"),
                address: format!("p{i}@x.org"),
            });
            all.collect::<Vec<_>>()
        };
        let mut sheet = Sheet::new(1, "app:s", Instant::now());
        let empty = sheet.size().1;
        sheet.offer.actions = crate::target::actions();
        let few = sheet.size().1;
        assert!(few > empty && few < HIGHEST);
        // The buttons stay where one sees them, however many targets there are.
        sheet.offer.openers = vec![sheet.offer.actions[0].clone(); 40];
        sheet.shows_all = true;
        assert_eq!(sheet.size().1, HIGHEST);
        sheet.limit = 300.0;
        assert_eq!(sheet.size().1, 300.0);
        sheet.limit = HIGHEST;
        sheet.go(Stage::People, people(1));
        let one = sheet.size().1;
        assert!(one < few);
        sheet.find(people(40));
        let many = sheet.size().1;
        assert_eq!(many - one, 5.0 * LINE);
        // It doesn't jump with every letter.
        sheet.find(Vec::new());
        assert_eq!(sheet.size().1, many);
        sheet.go(Stage::People, Vec::new());
        assert!(sheet.size().1 < one);
        // The buttons are on a low screen, too, before anyone has said how much space there is.
        sheet.go(Stage::Choose, Vec::new());
        sheet.screen = (1280.0, 720.0);
        sheet.guess_limit();
        assert_eq!(sheet.size().1, 540.0);
    }
}
