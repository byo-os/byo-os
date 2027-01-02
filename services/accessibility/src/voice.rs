//! Voice Control: what someone says is a command, the name of something on the screen, a command of an app, or text for the
//! field that has the focus. Also the numbers, names and grid that it needs for everything else.

use byo_access::commands::{Found, Grid, Phrase, choose, find, number, words};
use byo_access::rotor::Element;
use byo_kit::bar;
use byo_kit::objects::{is, text};
use byo_kit::out::val;
use byo_kit::{tr, tr_later, tr_now};
use std::time::{Duration, Instant};

use crate::draw::{Made, Mark, Overlay};
use crate::hub::{Ask, Hub, Place, middle};
use crate::outline;

const SEAT: &str = "compositor:seat";
/// How long it says what was heard
const SHOWN: Duration = Duration::from_secs(4);
/// What has just been pressed has changed by then.
const SETTLES: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Do {
    Click(&'static str, u8),
    Labels(&'static str),
    Hide,
    Scroll(f64, f64),
    Open,
    SwitchTo,
    Window(&'static str),
    Key(&'static str),
    Shortcut(&'static str),
    Type,
    Press,
    Dictate(bool),
    Sleep(bool),
    Help,
}

/// `…` is what someone says there. Each can be said in several ways, with `|` between them.
const PHRASES: [(Do, &str); 41] = [
    (
        Do::Click("left", 1),
        tr_later!("click …|press …|tap …|choose …"),
    ),
    (
        Do::Click("left", 2),
        tr_later!("double click …|double tap …"),
    ),
    (
        Do::Click("right", 1),
        tr_later!("right click …|open menu of …"),
    ),
    (Do::Labels("numbers"), tr_later!("show numbers")),
    (Do::Labels("names"), tr_later!("show names")),
    (Do::Labels("grid"), tr_later!("show grid|mouse grid")),
    (
        Do::Hide,
        tr_later!("hide numbers|hide names|hide grid|cancel"),
    ),
    (Do::Scroll(0.0, 1.0), tr_later!("scroll down|page down")),
    (Do::Scroll(0.0, -1.0), tr_later!("scroll up|page up")),
    (Do::Scroll(-1.0, 0.0), tr_later!("scroll left")),
    (Do::Scroll(1.0, 0.0), tr_later!("scroll right")),
    (Do::Scroll(0.0, 1000.0), tr_later!("scroll to bottom")),
    (Do::Scroll(0.0, -1000.0), tr_later!("scroll to top")),
    (Do::Open, tr_later!("open …|start …")),
    (Do::SwitchTo, tr_later!("switch to …|go to …")),
    (Do::Window("close"), tr_later!("close window")),
    (Do::Window("minimize"), tr_later!("minimize window")),
    (Do::Window("toggle-maximize"), tr_later!("maximize window")),
    (Do::Window("fullscreen"), tr_later!("full screen")),
    (Do::Key("Escape"), tr_later!("go back|escape")),
    (
        Do::Key("Enter"),
        tr_later!("new line|press enter|press return"),
    ),
    (Do::Key("Tab"), tr_later!("next field|press tab")),
    (Do::Key("Shift+Tab"), tr_later!("previous field")),
    (Do::Key("ArrowUp"), tr_later!("move up")),
    (Do::Key("ArrowDown"), tr_later!("move down")),
    (Do::Key("ArrowLeft"), tr_later!("move left")),
    (Do::Key("ArrowRight"), tr_later!("move right")),
    (Do::Key("Backspace"), tr_later!("delete that|delete")),
    (Do::Shortcut("a"), tr_later!("select all")),
    (Do::Shortcut("c"), tr_later!("copy that|copy")),
    (Do::Shortcut("x"), tr_later!("cut that|cut")),
    (Do::Shortcut("v"), tr_later!("paste that|paste")),
    (Do::Shortcut("z"), tr_later!("undo that|undo")),
    (Do::Shortcut("Shift+z"), tr_later!("redo that|redo")),
    (Do::Type, tr_later!("type …|write …")),
    (Do::Press, tr_later!("press key …")),
    (Do::Dictate(true), tr_later!("dictation mode")),
    (Do::Dictate(false), tr_later!("command mode")),
    (Do::Sleep(true), tr_later!("go to sleep|stop listening")),
    (Do::Sleep(false), tr_later!("wake up|start listening")),
    (Do::Help, tr_later!("what can I say|show commands")),
];

/// A command of an app, from its menus or the palette
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub label: String,
}

#[derive(Default)]
pub struct Voice {
    is_on: bool,
    is_asleep: bool,
    /// Everything else is a command, even if a field has the focus.
    only_commands: bool,
    phrases: Vec<Phrase<Do>>,
    /// What has a number or a name, the nth of which is number n + 1
    labeled: Vec<(Element, Place)>,
    labels: &'static str,
    grid: Option<Grid>,
    /// What to do with the one that someone chooses by number
    button: (&'static str, u8),
    /// The name that someone has said, until it is known where everything is
    wanted: Option<String>,
    heard: Option<(String, Instant)>,
    again_at: Option<Instant>,
}

impl Voice {
    pub fn objects(&mut self, hub: &mut Hub, made: &mut Made) {
        let is_on = hub.is("voice-control");
        if is_on != self.is_on {
            *self = Self {
                is_on,
                button: ("left", 1),
                ..Self::default()
            };
            if is_on {
                // The language can change in between.
                let phrase = |(what, forms): &(Do, &'static str)| {
                    Phrase::new(*what, &tr_now!(forms).replace('…', "{}"))
                };
                self.phrases = PHRASES.iter().map(phrase).collect();
                self.say(tr!("Voice Control is listening."));
            }
        }
        made.have("voice-listener", "voice", is_on.then(Vec::new), &hub.out);
        let always = match hub.get("voice-labels") {
            "numbers" => "numbers",
            "names" => "names",
            _ => "",
        };
        if is_on && self.labels.is_empty() && !always.is_empty() && self.grid.is_none() {
            self.labels = always;
            self.again_at = Some(Instant::now());
        }
    }

    fn say(&mut self, text: &str) {
        self.heard = Some((text.to_owned(), Instant::now() + SHOWN));
    }

    pub fn next(&self) -> Option<Instant> {
        let heard = self.heard.as_ref().map(|(_, until)| *until);
        heard.into_iter().chain(self.again_at).min()
    }

    pub fn wait(&mut self, hub: &mut Hub, now: Instant) {
        if self.heard.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.heard = None;
        }
        if self.again_at.is_some_and(|at| at <= now) {
            self.again_at = None;
            look(hub);
        }
    }

    /// Something has changed, so what has numbers has to be found again.
    pub fn changed(&mut self) {
        if self.is_on && !self.labels.is_empty() {
            self.again_at.get_or_insert(Instant::now() + SETTLES);
        }
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let mut marks = Vec::new();
        if let Some(grid) = &self.grid {
            for (i, cell) in grid.cells().enumerate() {
                let mut mark = Mark::frame(cell, "border border-accent");
                mark.place = cell;
                mark.class = "border border-accent".to_owned();
                marks.push(mark);
                let (x, y) = middle(cell);
                marks.push(Mark::label(x - 8.0, y - 10.0, &(i + 1).to_string()));
            }
        } else if !self.labels.is_empty() {
            for (i, (e, place)) in self.labeled.iter().enumerate() {
                let text = match self.labels {
                    "names" if !e.name.is_empty() => byo_kit::page::cut(&e.name, 24),
                    _ => (i + 1).to_string(),
                };
                marks.push(Mark::label(place[0] - 4.0, place[1] - 8.0, &text));
            }
        }
        overlay.set("voice", marks);
        let heard = self.heard.as_ref().zip(hub.screens.main());
        let heard = heard.map(|((text, _), screen)| {
            let place = screen.place;
            let width = (place.width - 32.0).min(560.0);
            Mark {
                place: [
                    place.x + (place.width - width) / 2.0,
                    place.y + place.height - 140.0,
                    width,
                    44.0,
                ],
                class: "flex-row items-center justify-center rounded-xl bg-surface border border-line shadow-lg px-4"
                    .to_owned(),
                text: text.clone(),
                text_class: "text-base text-fg truncate",
            }
        });
        overlay.set("heard", heard.into_iter().collect());
    }

    /// What is where is known now.
    pub fn places_came(&mut self, hub: &mut Hub, places: &[(String, Place)]) {
        let ours = format!("{}:", crate::say::own());
        let places: Vec<_> = places
            .iter()
            .filter(|(id, _)| !id.starts_with(&ours))
            .cloned()
            .collect();
        self.labeled = outline::controls(&hub.tree, &places);
        for (view, place) in &places {
            let is_page = hub.tree.get(view).is_some_and(|o| is(o, "page-contents"));
            if is_page {
                // Nobody says where each thing on a website is, so those are reached by name only.
                hub.ask_page(view, true);
                let page = hub.pages.get(view).into_iter().flatten();
                let links = page.filter(|e| e.role.is_control() && !e.name.is_empty());
                let of = |e: &Element| (e.clone(), [place[0], place[1], 0.0, 0.0]);
                self.labeled.extend(links.map(of));
            }
        }
        if let Some(wanted) = self.wanted.take() {
            self.by_name(hub, &wanted);
        }
    }

    fn by_name(&mut self, hub: &mut Hub, wanted: &str) {
        let names = self.labeled.iter().map(|(e, _)| e.name.as_str());
        match choose(names, wanted) {
            Found::One(i) => self.press(hub, i),
            Found::Several(all) => {
                let labeled = std::mem::take(&mut self.labeled);
                let mut labeled: Vec<_> = labeled.into_iter().map(Some).collect();
                let some = all.into_iter().filter_map(|i| labeled[i].take());
                self.labeled = some.filter(|(_, p)| p[2] > 0.0).collect();
                self.labels = "numbers";
                self.say(tr!("Which one? Say its number."));
            }
            Found::None => self.command_of_app(hub, wanted),
        }
    }

    fn press(&mut self, hub: &mut Hub, i: usize) {
        let Some((e, place)) = self.labeled.get(i).cloned() else {
            return;
        };
        let (button, times) = std::mem::replace(&mut self.button, ("left", 1));
        match e.id.contains('#') {
            true => hub.press(&e.id, button, times),
            false => hub.click(middle(place), button, times),
        }
        self.hide();
        self.changed();
    }

    fn hide(&mut self) {
        (self.labels, self.grid) = ("", None);
        self.labeled.clear();
    }

    fn command_of_app(&mut self, hub: &mut Hub, said: &str) {
        let all = entries(hub);
        let found = match choose(all.iter().map(|e| e.label.as_str()), said) {
            Found::One(i) => Some(i),
            // The same command is often in several menus.
            Found::Several(some) => some.first().copied(),
            Found::None => None,
        };
        match found {
            Some(i) => {
                hub.event("activate", &all[i].id, &[val("seat", SEAT)]);
                self.say(&all[i].label);
            }
            None => self.say(&tr!("“{text}” wasn’t found.", text = said)),
        }
    }

    pub fn heard(&mut self, hub: &mut Hub, said: &str, is_partial: bool) {
        if !self.is_on || said.trim().is_empty() {
            return;
        }
        // Anyone can say something to a screen that is locked.
        if hub.is_locked {
            return self.hide();
        }
        let said = byo_kit::plain::line(said, 500);
        let found = find(&self.phrases, &said).map(|(what, rest)| (*what, rest));
        if self.is_asleep && !matches!(found, Some((Do::Sleep(false), _))) {
            return;
        }
        self.say(&said);
        if is_partial {
            return;
        }
        if let Some(number) = number(&said)
            && self.by_number(hub, number)
        {
            return;
        }
        let Some((what, rest)) = found else {
            return self.otherwise(hub, &said);
        };
        self.run(hub, what, &rest);
    }

    /// Returns whether there is something with that number.
    fn by_number(&mut self, hub: &mut Hub, number: usize) -> bool {
        if let Some(grid) = &self.grid {
            let Some(cell) = grid.cell(number) else {
                return false;
            };
            match grid.within(number) {
                Some(smaller) => self.grid = Some(smaller),
                None => {
                    let (button, times) = std::mem::replace(&mut self.button, ("left", 1));
                    hub.click(middle(cell), button, times);
                    self.hide();
                }
            }
            return true;
        }
        let is_there = self.labels == "numbers" && (1..=self.labeled.len()).contains(&number);
        if is_there {
            self.press(hub, number - 1);
        }
        is_there
    }

    /// It was no command: text for a field, or a name.
    fn otherwise(&mut self, hub: &mut Hub, said: &str) {
        let focus = hub.focus.as_ref().and_then(|f| hub.tree.get(f));
        let is_field = focus
            .and_then(outline::role_of)
            .is_some_and(|r| r.is_field());
        if is_field && !self.only_commands && hub.is("voice-dictation") {
            return write(hub, &format!("{said} "));
        }
        self.wanted = Some(said.to_owned());
        look(hub);
    }

    fn run(&mut self, hub: &mut Hub, what: Do, rest: &str) {
        match what {
            Do::Click(button, times) => {
                self.button = (button, times);
                let is_done = number(rest).is_some_and(|n| self.by_number(hub, n));
                if !is_done {
                    self.wanted = Some(rest.to_owned());
                    look(hub);
                }
            }
            Do::Labels("grid") => {
                self.hide();
                let around = hub.screens.main().map(|s| s.whole());
                self.grid = around.map(|s| Grid::first([s.x, s.y, s.width, s.height]));
            }
            Do::Labels(labels) => {
                self.grid = None;
                self.labels = labels;
                look(hub);
            }
            Do::Hide => self.hide(),
            Do::Scroll(x, y) => {
                if let Some(window) = hub.active() {
                    hub.message("reveal", &window.view, &[]);
                }
                hub.scroll(x * 400.0, y * 400.0);
                self.changed();
            }
            Do::Open => self.open(hub, rest),
            Do::SwitchTo => {
                let windows = hub.windows();
                let name = |w: &crate::hub::Window| format!("{} {}", w.app_name, w.title);
                let names: Vec<String> = windows.iter().map(name).collect();
                match choose(names.iter().map(String::as_str), rest) {
                    // The one in front of several
                    Found::One(i) => hub.message("activate", &windows[i].id, &[]),
                    Found::Several(all) => hub.message("activate", &windows[all[0]].id, &[]),
                    Found::None => self.open(hub, rest),
                }
            }
            Do::Window(what) => {
                if let Some(window) = hub.active() {
                    hub.message(what, &window.id, &[]);
                }
            }
            Do::Key(key) => hub.key(key),
            Do::Shortcut(key) => hub.shortcut(key),
            Do::Type => write(hub, rest),
            Do::Press => match keys(rest) {
                Some(keys) => hub.key(&keys),
                None => self.say(&tr!("“{text}” wasn’t found.", text = rest)),
            },
            Do::Dictate(is_on) => self.only_commands = !is_on,
            Do::Sleep(is_asleep) => {
                self.is_asleep = is_asleep;
                if is_asleep {
                    self.hide();
                    self.say(tr!("Voice Control sleeps until you say “wake up”."));
                }
            }
            Do::Help => hub.ask(
                "open",
                "apps:opener",
                &[val("url", "help:accessibility#voice-control")],
                Ask::Nothing,
            ),
        }
    }

    fn open(&mut self, hub: &mut Hub, name: &str) {
        let apps = hub.tree.objects_of_type("application");
        let apps: Vec<_> = apps
            .iter()
            .filter(|a| !is(a, "hidden"))
            .map(|a| (a.id.clone(), text(a, "name").to_owned()))
            .collect();
        match choose(apps.iter().map(|(_, name)| name.as_str()), name) {
            Found::One(i) => hub.ask("launch", &apps[i].0, &[], Ask::Nothing),
            Found::Several(all) => hub.ask("launch", &apps[all[0]].0, &[], Ask::Nothing),
            Found::None => {
                self.wanted = Some(name.to_owned());
                look(hub);
            }
        }
    }
}

/// Keys as people say them, such as “control shift F5”
fn keys(said: &str) -> Option<String> {
    let all = words(said).join(" ");
    let all = [
        ("page up", "pageup"),
        ("page down", "pagedown"),
        ("caps lock", "capslock"),
    ]
    .iter()
    .fold(all, |all, (from, to)| all.replace(from, to));
    let mut modifiers = Vec::new();
    let mut key = None;
    for word in all.split(' ') {
        let name = match word {
            "control" | "ctrl" | "strg" => "Ctrl",
            "option" | "alt" => "Alt",
            "shift" => "Shift",
            "command" | "cmd" | "super" | "windows" | "meta" => "Meta",
            "arrow" | "key" => continue,
            _ if key.is_some() => return None,
            "escape" | "esc" => "Escape",
            "return" | "enter" => "Enter",
            "delete" | "backspace" => "Backspace",
            "tab" => "Tab",
            "space" => "Space",
            "up" => "ArrowUp",
            "down" => "ArrowDown",
            "left" => "ArrowLeft",
            "right" => "ArrowRight",
            "home" => "Home",
            "end" => "End",
            "pageup" => "PageUp",
            "pagedown" => "PageDown",
            other => {
                let function = other.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
                key = Some(match (function, number(other)) {
                    (Some(n @ 1..=24), _) => format!("F{n}"),
                    (_, Some(n @ 0..=9)) => n.to_string(),
                    _ if other.chars().count() == 1 => other.to_owned(),
                    _ => return None,
                });
                continue;
            }
        };
        match name {
            "Ctrl" | "Alt" | "Shift" | "Meta" => modifiers.push(name.to_owned()),
            name => key = Some(name.to_owned()),
        }
    }
    modifiers.push(key?);
    Some(modifiers.join("+"))
}

fn look(hub: &mut Hub) {
    if !hub.is_asking(&Ask::Numbers) {
        hub.ask("places", crate::hub::POINTER, &[], Ask::Numbers);
    }
}

/// Text for whatever has the focus
fn write(hub: &Hub, text: &str) {
    let props = [val("text", text), val("seat", SEAT)];
    if let Some(focus) = &hub.focus {
        hub.message("text", focus, &props);
    }
}

/// The commands of the window in front: what is in its menus, and what it has for the palette
pub fn entries(hub: &Hub) -> Vec<Entry> {
    let tree = &hub.tree;
    let mut all = Vec::new();
    let window = bar::window(tree);
    for source in tree.objects_of_type("commands") {
        let is_for = |prop: &str, wanted: &str| {
            let there = window.map_or("", |w| text(w, prop));
            !is(source, prop) || !there.is_empty() && wanted.eq_ignore_ascii_case(there)
        };
        let whole = bar::whole(text(source, "window"), source);
        if is_for("window", &whole) && is_for("app-id", text(source, "app-id")) {
            let items = source.children.iter().filter_map(|c| tree.get(c));
            all.extend(items.map(entry));
        }
    }
    let mut menus: Vec<_> = bar::titles(tree).iter().map(|t| (t.object, 0)).collect();
    while let Some((menu, depth)) = menus.pop() {
        for item in bar::items_beside_app(tree, menu) {
            if !item.children.is_empty() && depth < 8 {
                menus.push((item, depth + 1));
            } else if text(item, "type") != "separator" && !is(item, "disabled") {
                all.push(entry(item));
            }
        }
    }
    all.retain(|e| !e.label.is_empty());
    all
}

fn entry(item: &byo_kit::objects::Object) -> Entry {
    Entry {
        id: item.id.clone(),
        label: byo_kit::plain::line(text(item, "label"), 100),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn what_someone_says() {
        let (out, take) = test_out();
        let mut hub = Hub::new(out);
        for (key, value) in crate::settings::ALL {
            hub.settings.insert(key.to_owned(), value.to_owned());
        }
        hub.settings.insert("voice-control".into(), "true".into());
        hub.observe(true, true, &[]);
        let desk = "+screen c:s width=1000 height=800 main
            +window-info windows:i window=a:win view=root title=Mail active app-id=mail order=1
            +application apps:notes name=Notes app-id=notes
            +menu a:bar window=a:win { +menu-item a:msg label=Message { +menu-item a:arch label='Archive Message' } }
            +view windows:root { +view a:s role=button aria-label='Save Draft' +view a:x role=button aria-label='Send' }";
        hub.apply(&parse(desk).unwrap());
        let mut voice = Voice::default();
        voice.objects(&mut hub, &mut Made::default());
        assert!(take().contains("+voice-listener voice"));
        let places = [
            ("a:s".to_owned(), [10.0, 10.0, 100.0, 20.0]),
            ("a:x".to_owned(), [10.0, 50.0, 100.0, 20.0]),
        ];
        voice.heard(&mut hub, "Click save", false);
        assert!(take().contains("?places 0 compositor:pointer"));
        hub.answered("places", 0);
        voice.places_came(&mut hub, &places);
        let out = take();
        assert!(
            out.contains(".point compositor:pointer x=60.0 y=20.0"),
            "{out}"
        );
        voice.heard(&mut hub, "Show numbers.", false);
        hub.answered("places", 1);
        voice.places_came(&mut hub, &places);
        take();
        voice.heard(&mut hub, "two", false);
        assert!(take().contains("y=60.0"));
        voice.heard(&mut hub, "archive message", false);
        hub.answered("places", 2);
        voice.places_came(&mut hub, &places);
        let out = take();
        assert!(out.contains("!activate 0 a:arch"), "{out}");
        voice.heard(&mut hub, "open notes", false);
        assert!(take().contains("?launch 0 apps:notes"));
        voice.heard(&mut hub, "show grid", false);
        voice.heard(&mut hub, "1", false);
        assert!(voice.grid.as_ref().is_some_and(|g| g.columns == 3));
        voice.heard(&mut hub, "go to sleep", false);
        voice.heard(&mut hub, "open notes", false);
        assert!(!take().contains("?launch"));
    }

    #[test]
    fn names_of_keys() {
        for (said, wanted) in [
            ("F5.", Some("F5")),
            ("control shift T", Some("Ctrl+Shift+t")),
            ("Page Down", Some("PageDown")),
            ("down arrow", Some("ArrowDown")),
            ("seven", Some("7")),
            ("something else", None),
            ("control", None),
        ] {
            assert_eq!(keys(said).as_deref(), wanted, "{said}");
        }
    }
}
