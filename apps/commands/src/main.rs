//! A field that finds everything that the active app can do: what is in its menus, and what it
//! has in `commands` objects. See `COMMANDS.md`.

mod draw;

use std::collections::HashMap;
use std::io;

use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo::{Prop, byo_write};
use byo_kit::found::{self, Hit};
use byo_kit::keys::KeyStyle;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has};
use byo_kit::{bar, find, mirror};

const OBSERVED: [&str; 8] = [
    "menu",
    "menu-item",
    "window-info",
    "commands",
    "command",
    "key-bindings",
    "search-all",
    "application",
];

/// What the IDs of entries begin with that aren't commands. No object has such an ID.
const THING: &str = "thing ";

/// What opens it, if people haven't chosen something else
const KEYS: &str = "Meta+Shift+P";

/// How many are shown at once
const ROWS: usize = 10;

/// How many of those that were used last come first
const RECENT: usize = 30;

/// How many things that aren't commands come after them
const THINGS: usize = 5;

/// Something that one can choose
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    id: String,
    label: String,
    /// Where it is, such as `View › Sort by`
    path: String,
    /// More words to find it by
    keywords: String,
    shortcut: String,
    icon: String,
    is_checked: bool,
    /// The owner has found it, so it fits.
    was_asked: bool,
}

struct Commands {
    out: SharedOut,
    tree: ObjectTree,
    is_open: bool,
    query: String,
    current: usize,
    /// The first that is shown
    first: usize,
    /// The last one is the newest. By where it is and what it is called, as IDs change.
    recent: Vec<String>,
    keys: KeyStyle,
    seqs: HashMap<&'static str, u64>,
    rows: Parts,
    /// Who is asked for more
    asked: Vec<String>,
    /// What apps have, and the last request for it. Files are for the launcher.
    things: Vec<Hit>,
    asked_things: Option<u64>,
}

impl Commands {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            let setting = [
                val("domain", "commands"),
                val("key", "shortcut"),
                val("default", KEYS),
            ];
            em.upsert("setting", "shortcut", &setting)?;
            em.upsert("shortcut", "key", &[val("keys", KEYS)])
        });
        byo_kit::formats::observe(&out);
        Self {
            out,
            tree: ObjectTree::new(),
            is_open: false,
            query: String::new(),
            current: 0,
            first: 0,
            recent: Vec::new(),
            keys: KeyStyle::default(),
            seqs: HashMap::new(),
            rows: Parts::default(),
            asked: Vec::new(),
            things: Vec::new(),
            asked_things: None,
        }
    }

    fn tell(&mut self, kind: &'static str, target: &str, props: &[Prop]) {
        let next = self.seqs.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, target, props));
    }

    /// The `commands` for the active window, and those for everywhere.
    fn sources(&self) -> Vec<&Object> {
        let window = bar::window(&self.tree);
        let is_for = |source: &Object, name: &str, prop: &str| {
            let wanted = match name {
                "window" => bar::whole(text(source, name), source),
                _ => text(source, name).to_owned(),
            };
            let there = window.map_or("", |w| text(w, prop));
            !is(source, name) || !there.is_empty() && wanted.eq_ignore_ascii_case(there)
        };
        let mut sources = self.tree.objects_of_type("commands");
        sources.retain(|s| is_for(s, "window", "window") && is_for(s, "app-id", "app-id"));
        // What belongs to the window is closer than what is for everywhere.
        let distance = |s: &&Object| match (is(s, "window"), is(s, "app-id")) {
            (true, _) => 0,
            (_, true) => 1,
            _ => 2,
        };
        sources.sort_by_key(|s| (distance(s), s.id.clone()));
        sources
    }

    fn add_items(&self, menu: &Object, path: &str, depth: usize, all: &mut Vec<Entry>) {
        // Someone could make a circle, but nobody has menus as deep as that.
        if depth > 8 {
            return;
        }
        for item in bar::items_beside_app(&self.tree, menu) {
            let label = text(item, "label");
            if text(item, "type") == "separator" || is(item, "disabled") || label.is_empty() {
                continue;
            }
            if !item.children.is_empty() {
                let path = join(path, label);
                self.add_items(item, &path, depth + 1, all);
            } else if !is(item, "submenu") {
                all.push(entry(item, path, false));
            }
        }
    }

    fn entries(&self) -> Vec<Entry> {
        let mut all = Vec::new();
        for source in self.sources() {
            let items = source.children.iter().filter_map(|c| self.tree.get(c));
            for item in items.filter(|i| i.kind.as_type() == Some("command")) {
                all.push(entry(item, text(source, "title"), is(source, "asks")));
            }
        }
        for title in bar::titles(&self.tree) {
            self.add_items(title.object, title.label, 0, &mut all);
        }
        all
    }

    /// What fits, the best first.
    fn found(&self) -> Vec<Entry> {
        let recent = |e: &Entry| {
            let at = self.recent.iter().position(|r| *r == e.name());
            at.map_or(0, |i| i as u32 + 1)
        };
        let ranked = self.entries().into_iter().filter_map(|e| {
            if self.query.trim().is_empty() {
                return Some((recent(&e), e));
            }
            let rank = find::rank(&[&e.label, &e.path, &e.keywords], &self.query);
            // What someone uses often is probably meant.
            let bonus = if recent(&e) > 0 { 12 } else { 0 };
            Some((rank.or(e.was_asked.then_some(90))? + bonus, e))
        });
        let mut found: Vec<_> = ranked.collect();
        found.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        let commands = found.into_iter().map(|(_, e)| e);
        let things = self.things.iter().enumerate().map(|(i, thing)| Entry {
            id: format!("{THING}{i}"),
            label: thing.title.clone(),
            path: join(thing.heading(), &thing.detail),
            keywords: String::new(),
            shortcut: String::new(),
            icon: thing.icon().into(),
            is_checked: false,
            was_asked: true,
        });
        commands.chain(things).collect()
    }

    fn next(&mut self, kind: &'static str) -> u64 {
        let next = self.seqs.entry(kind).or_default();
        *next += 1;
        *next - 1
    }

    /// Ask for what apps have. It comes later.
    fn find_things(&mut self) {
        self.things.clear();
        self.asked_things = None;
        let text = self.query.trim().to_owned();
        let search = self
            .tree
            .objects_of_type("search-all")
            .pop()
            .map(|s| s.id.clone());
        let Some(search) = search.filter(|_| text.chars().count() >= 2) else {
            return;
        };
        let seq = self.next("search");
        self.asked_things = Some(seq);
        let props = [
            val("text", text),
            val("limit", "40"),
            val("for", "commands"),
        ];
        self.out
            .batch(|em| em.request("search", seq, &search, &props));
    }

    fn open_thing(&mut self, thing: &Hit, typed: &str, seat: Option<&str>) {
        let app = self.tree.objects_of_type("application").into_iter();
        let mut app = app.filter(|a| a.id.rsplit(':').next() == Some(thing.app.as_str()));
        let app = app.next().map(|a| a.id.clone());
        let search = self
            .tree
            .objects_of_type("search-all")
            .pop()
            .map(|s| s.id.clone());
        let (Some(app), Some(search)) = (app, search) else {
            return;
        };
        let seq = self.next("launch");
        let mut props = vec![val("url", thing.uri.as_str())];
        props.extend(seat.map(|s| val("seat", s)));
        self.out.batch(|em| {
            em.request("launch", seq, &app, &props)?;
            em.message("used", &search, &thing.used(typed))
        });
    }

    fn open(&mut self, seat: Option<&str>) {
        if self.is_open {
            return self.close();
        }
        self.is_open = true;
        self.query.clear();
        (self.current, self.first) = (0, 0);
        self.rows.clear();
        // Menus that are only filled when someone looks at them
        let titles = bar::titles(&self.tree).into_iter();
        let empty = titles.filter(|t| is(t.object, "submenu") && t.object.children.is_empty());
        let empty: Vec<String> = empty.map(|t| t.id).collect();
        for id in empty {
            self.tell("open-menu", &id, &[]);
        }
        let mut page = Page::new(());
        draw::frame(&mut page);
        page.focus("query", seat.unwrap_or_default());
        page.send(&self.out);
        self.ask(seat);
    }

    fn close(&mut self) {
        self.is_open = false;
        self.asked.clear();
        self.things.clear();
        self.asked_things = None;
        let mut page = Page::new(());
        page.remove("view", "screen");
        page.send(&self.out);
    }

    /// Those that find something themselves are told what was typed.
    fn ask(&mut self, seat: Option<&str>) {
        let asks = self.sources().into_iter().filter(|s| is(s, "asks"));
        let sources: Vec<String> = asks.map(|s| s.id.clone()).collect();
        let mut props = vec![val("text", self.query.clone())];
        props.extend(seat.map(|s| val("seat", s)));
        for source in &sources {
            self.tell("query", source, &props);
        }
        self.asked = sources;
        self.find_things();
    }

    fn choose(&mut self, index: usize, seat: Option<&str>) {
        let Some(entry) = self.found().into_iter().nth(index) else {
            return;
        };
        let at = entry
            .id
            .strip_prefix(THING)
            .and_then(|i| i.parse::<usize>().ok());
        if let Some(thing) = at.and_then(|i| self.things.get(i)).cloned() {
            let typed = self.query.trim().to_owned();
            self.close();
            return self.open_thing(&thing, &typed, seat);
        }
        self.recent.retain(|r| *r != entry.name());
        self.recent.push(entry.name());
        if self.recent.len() > RECENT {
            self.recent.remove(0);
        }
        // The window has the focus again before it is told what to do.
        self.close();
        let seat: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
        self.tell("activate", &entry.id, &seat);
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat");
        match (kind, id) {
            ("activate", "key") => self.open(seat),
            ("change", "shortcut") => {
                let keys = val("keys", get(props, "value").unwrap_or(KEYS));
                self.out.batch(|em| em.upsert("shortcut", "key", &[keys]));
            }
            ("pointerdown", "screen") => self.close(),
            ("pointerdown", "box") => {}
            ("input", "query") => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut self.query);
                (self.current, self.first) = (0, 0);
                self.ask(seat);
            }
            ("keydown", "screen") => return self.key(props, seat),
            ("click", row) => {
                if let Some(index) = row.strip_prefix("row").and_then(|r| r.parse().ok()) {
                    self.choose(index, seat);
                }
            }
            ("scroll", "box") => {
                let count = self.found().len();
                let step = byo_kit::props::number(props, "delta-y").unwrap_or(0.0);
                let last = count.saturating_sub(ROWS);
                self.first = match step > 0.0 {
                    true => (self.first + 2).min(last),
                    false => self.first.saturating_sub(2),
                };
                self.current = self.current.clamp(self.first, self.first + ROWS - 1);
            }
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: Option<&str>) -> bool {
        let count = self.found().len();
        let last = count.saturating_sub(1);
        // As in lists of terminals and on a Mac
        let ctrl = has(props, "mod-ctrl");
        // The next row is at the side if all goes from top to bottom.
        let keys = mirror::event(props);
        self.current = match get(&keys, "key").unwrap_or_default() {
            "Escape" => {
                self.close();
                return true;
            }
            "Enter" => {
                self.choose(self.current, seat);
                return true;
            }
            "ArrowDown" if self.current == last => 0,
            "ArrowDown" => self.current + 1,
            "n" if ctrl => (self.current + 1).min(last),
            "ArrowUp" if self.current == 0 => last,
            "ArrowUp" => self.current - 1,
            "p" if ctrl => self.current.saturating_sub(1),
            "PageDown" => (self.current + ROWS).min(last),
            "PageUp" => self.current.saturating_sub(ROWS),
            _ => return false,
        };
        self.first = self
            .first
            .clamp((self.current + 1).saturating_sub(ROWS), self.current);
        true
    }

    fn update(&mut self, commands: Vec<Command>) {
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    let handled = self.event(kind, &id, &props).to_string();
                    self.out
                        .batch(|em| byo_write!(em, !ack {kind} {seq} handled={handled}));
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "search" && self.asked_things == Some(seq) => {
                    let mut things = found::read(&props);
                    things.retain(|t| t.path.is_empty() && t.place.is_empty() && !t.app.is_empty());
                    things.truncate(THINGS);
                    self.things = things;
                }
                _ => {}
            }
        }
        if !objects.is_empty() {
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            let style = self.tree.objects_of_type("key-bindings").pop();
            self.keys = KeyStyle::from_name(style.map(|s| text(s, "style")));
        }
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let found = self.found();
        self.current = self.current.min(found.len().saturating_sub(1));
        self.first = self.first.min(found.len().saturating_sub(ROWS));
        let mut page = Page::new(());
        let rows = draw::rows(self, &found);
        self.rows.update("rows", rows, &mut page);
        page.send(&self.out);
    }
}

impl Entry {
    fn name(&self) -> String {
        join(&self.path, &self.label)
    }
}

fn join(path: &str, label: &str) -> String {
    match path {
        "" => label.to_owned(),
        path => format!("{path} › {label}"),
    }
}

/// `menu-item` and `command` have the same props.
fn entry(item: &Object, path: &str, was_asked: bool) -> Entry {
    let of = |name| text(item, name).to_owned();
    let detail = of("detail");
    Entry {
        id: item.id.clone(),
        label: of("label"),
        path: if detail.is_empty() {
            path.to_owned()
        } else {
            join(path, &detail)
        },
        keywords: of("keywords"),
        shortcut: of("shortcut"),
        icon: of("icon"),
        is_checked: is(item, "checked"),
        was_asked,
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut commands = Commands::new(SharedOut::new(io::stdout()));
    byo_kit::input::read(|new| {
        commands.update(new);
        commands.draw();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    const MENUS: &str = "
        +window-info w:i window=a:w app-id=org.a active
        +menu a:bar window=w {
            +menu-item a:file label=File {
                +menu-item a:new label='New window' shortcut=Ctrl+N
                +menu-item a:line type=separator
                +menu-item a:off label='Not now' disabled
            }
            +menu-item a:view label=View {
                +menu-item a:sort label='Sort by' { +menu-item a:size label=Size type=radio checked }
            }
            +menu-item a:lazy label=Lazy submenu
        }
        +commands a:go window=w title='Go to' asks
        +commands b:other window=x { +command b:no label='Never shown' }
        +commands c:all { +command c:lock label='Lock the screen' keywords=away }";

    #[test]
    fn finds_what_the_app_can_do() {
        let (out, take) = test_out();
        let mut commands = Commands::new(out);
        assert!(take().contains("+shortcut key keys=Meta+Shift+P"));
        let mut send = |text: &str| {
            commands.update(parse(text).unwrap());
            commands.draw();
            take()
        };
        send(MENUS);
        let out = send("!activate 0 key seat=c:s");
        assert!(out.contains(".focus query seat=c:s"), "{out}");
        assert!(out.contains("!open-menu 0 a:lazy"), "{out}");
        assert!(out.contains("!query 0 a:go text=\"\" seat=c:s"), "{out}");
        for part in ["New window", "Size", "Lock the screen", "View › Sort by"] {
            assert!(out.contains(part), "no {part} in {out}");
        }
        assert!(!out.contains("Not now") && !out.contains("Never"), "{out}");

        let out = send("!input 0 query value='sort size'");
        assert!(out.contains("!query 1 a:go text=\"sort size\""), "{out}");
        let out = send("!keydown 0 screen key=Enter seat=c:s");
        assert!(out.contains("!activate 0 a:size seat=c:s"), "{out}");
        assert!(out.contains("-view screen"), "{out}");
        // What was used last comes first.
        let out = send("!activate 1 key");
        let at = |part: &str| out.find(part).unwrap();
        assert!(at("✓ Size") < at("New window"), "{out}");
        // Whoever was asked knows best.
        send("!input 1 query value=xyz");
        let out = send("@commands a:go { +command a:p label=/xyz/abc detail=Folder }");
        assert!(out.contains("Go to › Folder"), "{out}");
        assert!(send("!click 0 row0").contains("!activate 1 a:p"));
        send("!activate 2 key !input 2 query value=away");
        assert!(send("!keydown 1 screen key=Enter").contains("!activate 2 c:lock"));
        let out = send("!change 0 shortcut value=F1");
        assert!(out.contains("+shortcut key keys=F1"), "{out}");
    }

    #[test]
    fn finds_what_is_in_standard_menus() {
        let (out, take) = test_out();
        let mut commands = Commands::new(out);
        let mut send = |text: &str| {
            commands.update(parse(text).unwrap());
            commands.draw();
            take()
        };
        send(
            "+window-info w:i window=a:w active
            +menu a:bar window=w {
                +menu-item a:edit label=Edit standard=edit {
                    +menu-item a:copy label='Copy it' standard=copy
                    +menu-item a:mix label='Mix colors'
                }
            }
            +menu menus:edit window=a:w standard=edit label=Edit {
                +menu-item menus:edit-copy label='Copy it'
                +menu-item menus:edit-cut label=Cut disabled
                +menu-item menus:edit-more type=items from=a:edit
            }",
        );
        let out = send("!activate 0 key seat=c:s");
        assert_eq!(out.matches("Copy it").count(), 1, "{out}");
        assert!(out.contains("Mix colors") && !out.contains("Cut"), "{out}");
        let out = send("!keydown 0 screen key=ArrowRight writing=vertical-lr turned");
        assert!(out.contains("!ack keydown 0 handled=true"), "{out}");
        send("!input 0 query value=copy");
        let out = send("!keydown 0 screen key=Enter seat=c:s");
        assert!(
            out.contains("!activate 0 menus:edit-copy seat=c:s"),
            "{out}"
        );
    }

    #[test]
    fn settings_are_found_once() {
        let (out, _) = test_out();
        let mut commands = Commands::new(out);
        let menus = "+window-info w:i window=a:w active
            +menu a:bar window=w {
                +menu-item a:file label=File {
                    +menu-item a:s label=Settings… shortcut='Ctrl+,'
                }
            }
            +menu m:app window=a:w standard=app label=Notes {
                +menu-item m:app-start-0 label=Settings… standard=settings
            }";
        commands.update(parse(menus).unwrap());
        let ids: Vec<_> = commands.entries().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["m:app-start-0"]);
    }
}
