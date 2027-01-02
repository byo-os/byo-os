//! Icons for everyone, by name. See `ICONS.md`.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::icons::{self, Picture};
use byo_kit::out::{Image, SharedOut, base64, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has};

mod apps;
mod calendar;
mod list;
mod tiles;
mod tint;

use apps::Apps;
use tiles::{Shape, Tiles};
use tint::Tint;

/// So many pictures stay in memory that nobody shows now.
const SPARE: usize = 200;

/// Names after that aren't looked for.
const MOST_NAMES: usize = 16;

const OBSERVED: [&str; 3] = ["appearance", apps::KIND, LIVE];

/// An app that has an icon which `byo-widgets` draws, see `WIDGETS.md`
const LIVE: &str = "live-icon";

/// The object that others ask about what there is
const ALL: &str = "all";

/// Longer lists are in shared memory.
const INLINE: usize = 64 * 1024;

/// For pictures that someone asks for
const LARGEST: u32 = 1024;

/// How long others have to open what is in shared memory
const OPENING: Duration = Duration::from_secs(5);

/// A name with its prefix, as in `sf:arrow.left`, how large it is on the screen, and whether it
/// has the accent color. If it isn't from the themes that people have chosen, the names of others, and what it is on if it is
/// for an app
type Key = (String, u32, bool, Themes, Option<Tile>);
type Themes = [Option<String>; 2];

/// An icon that looks like those of apps, with the `tile` of people
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Tile {
    /// Another one than that of people
    shape: Option<String>,
    background: Option<[u8; 3]>,
}

struct Known {
    /// `None` if there is no such icon
    image: Option<Image>,
    /// It is only a shape, which gets the color of the text around it.
    is_shape: bool,
    /// When it was last used
    used: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    number: u64,
    names: Vec<String>,
    size: u32,
    has_accent: bool,
    themes: Themes,
    /// Another shape of the tile of an app
    shape: Option<String>,
    tile: Option<Tile>,
    class: String,
    is_hidden: bool,
}

/// What a name stands for
enum Found {
    Picture {
        image: Prop,
        is_shape: bool,
        key: Key,
    },
    Text(String),
    /// It is there, but still has to be drawn.
    Later,
    /// Someone else draws it, and keeps it up to date.
    Live(String),
}

struct Icons {
    out: SharedOut,
    known: HashMap<Key, Known>,
    apps: Apps,
    /// What the accent color changes, if there is one
    accent: Option<Tint>,
    /// It doesn't, as someone wants that.
    has_own_colors: bool,
    /// What counts of these two
    tint: Option<Tint>,
    /// The apps whose icons change by themselves, by the IDs of the objects that say so
    live: HashMap<String, String>,
    /// The numbers of what is shown with one of these
    drawn_live: HashSet<u64>,
    /// What tiles of apps look like
    shape: String,
    /// By the ID of the object of the app
    shown: HashMap<String, Shown>,
    next: u64,
    clock: u64,
    /// Changes with the icons that there are
    version: u64,
    /// The one that others know of
    told: u64,
}

/// The color that a class says, as in `text-white`. Otherwise it is that of the text around it.
fn color_of(class: &str) -> &str {
    let mut colors = class
        .split_whitespace()
        .filter_map(|c| c.strip_prefix("text-"));
    colors.next_back().unwrap_or("fg")
}

/// The names without those that can't be right
fn names_of(text: &str) -> Vec<String> {
    let names: Vec<&str> = text.split_whitespace().take(MOST_NAMES).collect();
    let names = names.join(" ");
    let names = byo_symbols::spelled_out(&names);
    names.split_whitespace().map(str::to_owned).collect()
}

/// Those of apps and files look the same everywhere.
fn is_symbol(name: &str) -> bool {
    !name.starts_with("mime:") && !name.starts_with("app:")
}

impl Icons {
    fn new(out: SharedOut) -> Self {
        Self {
            out,
            known: HashMap::new(),
            apps: Apps::default(),
            accent: None,
            has_own_colors: false,
            tint: None,
            live: HashMap::new(),
            drawn_live: HashSet::new(),
            shape: String::new(),
            shown: HashMap::new(),
            next: 0,
            clock: 0,
            version: 1,
            told: 0,
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, &id, &props);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_ours = targets
                    .first()
                    .is_some_and(|t| t.rsplit(':').next() == Some(ALL));
                self.answer(kind.as_str(), seq, is_ours, props);
            }
            Command::Event { kind, seq, .. } => self
                .out
                .batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "false")])),
            Command::Upsert { kind, id, props } if kind == apps::KIND => {
                let is_new = self.apps.put(&id, &props);
                self.version += u64::from(is_new);
            }
            Command::Destroy { kind, id } if kind == apps::KIND => {
                let gone = self.apps.remove(&id);
                self.version += 1;
                self.draw_apps(&gone.0);
                gone.1.into_iter().for_each(|i| self.out.lock().forget(i));
            }
            Command::Upsert { kind, id, props } if kind == LIVE => {
                let app = get(&props, "for").unwrap_or_default().to_owned();
                let old = self.live.insert(id.to_string(), app.clone());
                if old.as_ref() != Some(&app) {
                    old.iter().for_each(|old| self.draw_apps(old));
                    self.draw_apps(&app);
                }
            }
            Command::Destroy { kind, id } if kind == LIVE => {
                if let Some(app) = self.live.remove(id.as_ref()) {
                    self.draw_apps(&app);
                }
            }
            Command::Upsert {
                ref kind,
                ref props,
                ..
            }
            | Command::Patch {
                ref kind,
                ref props,
                ..
            } if kind == "appearance" => {
                let is_patch = matches!(command, Command::Patch { .. });
                let has_themes = icons::follow(props);
                if has_themes {
                    self.version += 1;
                    self.load_again(|_| true, |_| true);
                }
                let has_tiles = self.apps.follow(props, is_patch);
                if has_tiles || has_themes {
                    self.apps.load_again();
                }
                if has_tiles && !has_themes {
                    self.load_again(|key| key.4.is_some(), |shown| shown.tile.is_some());
                }
                let shape = get(props, "app-icon-shape").map(str::to_owned);
                let shape = shape.or_else(|| (!is_patch).then(String::new));
                if let Some(shape) = shape.filter(|s| *s != self.shape) {
                    self.shape = shape;
                    let live = std::mem::take(&mut self.drawn_live);
                    self.drawn_live.clone_from(&live);
                    self.draw_again(|shown| live.contains(&shown.number));
                }
                if let Some(accent) = get(props, "accent") {
                    self.accent = Tint::new(accent);
                }
                if let Some(colors) = get(props, "icon-colors") {
                    self.has_own_colors = colors == "own";
                }
                let tint = self.accent.filter(|_| !self.has_own_colors);
                if self.tint != tint {
                    self.tint = tint;
                    self.load_again(
                        |(_, _, has_accent, ..)| *has_accent,
                        |shown| shown.has_accent,
                    );
                }
            }
            Command::Destroy { id, .. } => {
                if let Some(shown) = self.shown.remove(id.as_ref()) {
                    self.drawn_live.remove(&shown.number);
                }
            }
            _ => {}
        }
    }

    /// The icon of an app is drawn.
    fn loaded(&mut self, job: &apps::Job, picture: Option<Picture>) {
        let image = |p: Picture| self.out.lock().upload(&p);
        let old = self.apps.loaded(job, picture.map(image));
        self.draw_apps(&job.app);
        // Nobody shows it any more.
        old.into_iter().for_each(|i| self.out.lock().forget(i));
    }

    fn draw_apps(&mut self, app: &str) {
        let name = format!("app:{app}");
        self.draw_again(|shown| shown.names.contains(&name));
    }

    /// Say that there are other icons, once for all that has changed.
    fn tell(&mut self) {
        if self.told != self.version {
            self.told = self.version;
            let props = [
                val("version", self.version.to_string()),
                val("theme", icons::chosen()),
                val("symbol-theme", icons::chosen_symbols()),
            ];
            self.out.batch(|em| em.upsert("icons", ALL, &props));
        }
    }

    /// Reading folders takes a while, so that is done elsewhere.
    fn answer(&self, kind: &str, seq: u64, is_ours: bool, props: Vec<Prop>) {
        let ask = match kind {
            "icons" | "icon" | "picture" if is_ours => kind.to_owned(),
            _ => {
                let error = [val("error", "unhandled")];
                return self.out.batch(|em| em.response(kind, seq, &error));
            }
        };
        let (out, tint) = (self.out.clone(), self.tint);
        let mut apps: Vec<String> = match get(&props, "set") {
            Some("app") => self.apps.names(),
            _ => Vec::new(),
        };
        apps.sort();
        std::thread::spawn(move || {
            let (answer, file) = match ask.as_str() {
                "icons" => all_of(&props, apps),
                "icon" => (list::about(get(&props, "name").unwrap_or_default()), None),
                _ => picture(&props, tint),
            };
            out.batch(|em| em.response(&ask, seq, &answer));
            if file.is_some() {
                std::thread::sleep(OPENING);
            }
        });
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let size = get(props, "size").and_then(|s| s.parse().ok());
        let number = self.shown.get(id).map(|s| s.number).unwrap_or_else(|| {
            self.next += 1;
            self.next
        });
        let shape = get(props, "app-icon-shape").map(str::to_owned);
        let tile = has(props, "tile").then(|| Tile {
            shape: shape.clone(),
            background: get(props, "background").and_then(tiles::color_of),
        });
        let shown = Shown {
            number,
            names: names_of(get(props, "name").unwrap_or_default()),
            size: size.unwrap_or(16u32).clamp(8, 512),
            has_accent: has(props, "accent"),
            themes: ["icon-theme", "symbol-theme"].map(|n| get(props, n).map(str::to_owned)),
            shape,
            tile,
            class: get(props, "class").unwrap_or_default().to_owned(),
            is_hidden: has(props, "hidden"),
        };
        self.shown.insert(id.to_owned(), shown.clone());
        let mut page = Page::new(());
        self.draw(&shown, &mut page);
        let commands = page.commands;
        // Pictures have been sent already, so they are there when this arrives.
        let mut body = format!("\n.expand {seq} {{").into_bytes();
        body.extend(commands);
        body.extend(b"\n}");
        self.out.lock().send(&body);
        self.clean();
    }

    /// Forget some pictures, and draw what may have them again.
    fn load_again(&mut self, is_old: impl Fn(&Key) -> bool, has_it: impl Fn(&Shown) -> bool) {
        let old: Vec<_> = self.known.extract_if(|key, _| is_old(key)).collect();
        self.draw_again(has_it);
        let images = old.into_iter().filter_map(|(_, known)| known.image);
        images.for_each(|image| self.out.lock().forget(image));
    }

    fn draw_again(&mut self, is_other: impl Fn(&Shown) -> bool) {
        let shown: Vec<_> = self
            .shown
            .values()
            .filter(|s| is_other(s))
            .cloned()
            .collect();
        let mut page = Page::new(());
        for shown in &shown {
            let was_live = self.drawn_live.contains(&shown.number);
            let kind = if was_live { "widget-view" } else { "view" };
            page.remove(kind, &format!("i{}-in", shown.number));
            self.draw(shown, &mut page);
        }
        page.send(&self.out);
    }

    fn draw(&mut self, shown: &Shown, page: &mut Page) {
        let size = shown.size.to_string();
        let mut props = vec![
            val("width", &*size),
            val("height", &*size),
            val("class", format!("shrink-0 {}", shown.class)),
        ];
        flag_if(&mut props, "hidden", shown.is_hidden);
        let found = self.find(shown);
        let id = format!("i{}", shown.number);
        let key = self.key_of(shown);
        match found {
            Some(Found::Live(_)) => self.drawn_live.insert(shown.number),
            _ => self.drawn_live.remove(&shown.number),
        };
        let shape = shown.shape.as_ref().unwrap_or(&self.shape);
        page.put_with("view", &id, &props, |page| {
            let id = format!("{id}-in");
            let class = "w-full h-full items-center justify-center";
            match found {
                Some(Found::Picture {
                    image,
                    is_shape,
                    key: (names, .., tile),
                }) => {
                    // The compositor knows which way lines go around it.
                    let class = match byo_symbols::mirrored::is(&names) {
                        true => "w-full h-full rtl:-scale-x-100",
                        false => "w-full h-full",
                    };
                    let mut props = vec![val("class", class), image];
                    if is_shape {
                        props.push(val("background-image-color", color_of(&shown.class)));
                    } else if tile.is_none() && is_symbol(&names) {
                        props.push(val("background-image-key", key));
                    }
                    page.put("view", &id, &props);
                }
                Some(Found::Text(text)) => page.view(&id, class, |page| {
                    // Emoji are a bit wider than the size of their font.
                    let size = f64::from(shown.size) * 0.8;
                    let class = format!("text-[{size:.0}px] leading-none");
                    page.text(&format!("{id}-text"), &text, &class);
                }),
                Some(Found::Later) => page.view(&id, class, |_| ()),
                Some(Found::Live(app)) => {
                    let props = [
                        val("icon", app),
                        val("size", &*size),
                        val("shape", &**shape),
                        val("class", class),
                    ];
                    page.put("widget-view", &id, &props);
                }
                // What whoever wants the icon has put there
                None => page.view(&id, class, |page| {
                    page.write(|em| {
                        em.slot_push("_")?;
                        em.pop()
                    });
                }),
            }
        });
    }

    /// The color of a symbol, which the compositor changes where it is hard to see
    fn key_of(&self, shown: &Shown) -> String {
        match self.tint.filter(|_| shown.has_accent) {
            Some(tint) => tint.name(),
            None => Tint::usual(),
        }
    }

    /// The first of the names that there is something for
    fn find(&mut self, shown: &Shown) -> Option<Found> {
        self.clock += 1;
        let (size, has_accent) = (shown.size, shown.has_accent);
        if let Some(tile) = &shown.tile {
            let all = shown.names.join(" ");
            return self.picture((all, size, false, shown.themes.clone(), Some(tile.clone())));
        }
        let mut rest = shown.names.as_slice();
        while let [name, others @ ..] = rest {
            rest = others;
            if let Some(emoji) = name.strip_prefix("emoji:") {
                return Some(Found::Text(emoji.to_owned()));
            }
            if let Some(app) = name.strip_prefix("app:") {
                if !self.apps.has(app) {
                    continue;
                }
                // Those of another theme are to see what that looks like.
                if shown.themes[0].is_none() && self.live.values().any(|l| l == app) {
                    return Some(Found::Live(app.to_owned()));
                }
                let Some(image) = self.apps.picture(app, size, &shown.themes[0], &shown.shape)
                else {
                    return Some(Found::Later);
                };
                return Some(Found::Picture {
                    image: image.prop("background-image"),
                    is_shape: false,
                    key: (name.clone(), size, false, Themes::default(), None),
                });
            }
            let mut all = name.clone();
            if name.starts_with("mime:") {
                // They should look alike, so a theme is asked for all of them before the next.
                let count = others.iter().take_while(|n| n.starts_with("mime:")).count();
                all = names_joined(name, &others[..count]);
                rest = &others[count..];
            } else if byo_symbols::is_symbol(name) {
                // Themes of others only know those.
                all = names_joined(name, others);
            }
            if let Some(found) = self.picture((all, size, has_accent, shown.themes.clone(), None)) {
                return Some(found);
            }
        }
        None
    }

    fn picture(&mut self, key: Key) -> Option<Found> {
        if !self.known.contains_key(&key) {
            let (name, size, has_accent, themes, tile) = &key;
            // Twice as large, for screens with a higher resolution
            let (mut picture, is_monochrome) = match tile {
                Some(tile) => (
                    on_tile(name, size * 2, themes, tile, self.apps.tiles()),
                    false,
                ),
                None => icons::with_themes(themes, || {
                    (icons::by_name(name, size * 2), icons::is_monochrome())
                }),
            };
            if picture.is_none() {
                tracing::debug!("there is no icon {name}");
            }
            let is_shape = is_monochrome && picture.as_ref().is_some_and(Picture::is_one_color);
            if is_shape {
                picture = picture.map(|p| p.painted([255; 3]));
            } else if let (Some(picture), Some(tint), true) = (&mut picture, self.tint, has_accent)
            {
                tint.apply(&mut picture.rgba);
            }
            let image = picture.map(|p| self.out.lock().upload(&p));
            let known = Known {
                image,
                is_shape,
                used: 0,
            };
            self.known.insert(key.clone(), known);
        }
        let known = self.known.get_mut(&key)?;
        known.used = self.clock;
        let image = known.image.as_ref()?.prop("background-image");
        let is_shape = known.is_shape;
        Some(Found::Picture {
            image,
            is_shape,
            key,
        })
    }

    /// Forget what hasn't been used for the longest time, and isn't shown.
    fn clean(&mut self) {
        if self.known.len() <= SPARE + self.shown.len() {
            return;
        }
        let shown: Vec<_> = self.shown.values().cloned().collect();
        let mut needed = HashSet::new();
        for shown in shown {
            if let Some(Found::Picture { key, .. }) = self.find(&shown) {
                needed.insert(key);
            }
        }
        let spare = self.known.iter().filter(|(key, _)| !needed.contains(*key));
        let mut spare: Vec<_> = spare.map(|(key, k)| (k.used, key.clone())).collect();
        spare.sort();
        // Half of them, so that this isn't done each time.
        for (_, key) in spare.iter().take(spare.len().saturating_sub(SPARE / 2)) {
            if let Some(image) = self.known.remove(key).and_then(|k| k.image) {
                self.out.lock().forget(image);
            }
        }
    }
}

/// The first of some names as the icon of an app. It is one, so the theme for these counts, also for symbols: others have those
/// in one color, and only know the names of `fd:`.
fn on_tile(
    names: &str,
    size: u32,
    themes: &Themes,
    tile: &Tile,
    mut tiles: Tiles,
) -> Option<Picture> {
    if let Some(shape) = &tile.shape {
        tiles.shape = Shape::parse(shape);
    }
    let theme = themes[0].clone().unwrap_or_else(icons::chosen);
    let is_ours = icons::is_our_theme(&theme);
    let mut names: Vec<&str> = names.split(' ').collect();
    if !is_ours {
        names.sort_by_key(|n| !n.starts_with("fd:"));
    }
    let symbols = if is_ours {
        theme.clone()
    } else {
        icons::USUAL.to_owned()
    };
    // What is behind it takes some of the space, but it should be sharp, too.
    let large = size * 2;
    let picture = icons::with_themes(&[Some(theme), Some(symbols)], || {
        names
            .into_iter()
            .find_map(|name| match name.strip_prefix("calendar:") {
                Some(day) => calendar::sheet(day, large),
                // Newer themes only have those of one color, which are no icons for apps.
                None => icons::by_name(name, large).filter(|p| is_ours || !p.is_one_color()),
            })
    });
    Some(tiles.draw(picture?, tile.background, size))
}

type Answer = (Vec<Prop>, Option<File>);

fn error(error: &str) -> Answer {
    (vec![val("error", error)], None)
}

/// Put something into shared memory. Others can open it for as long as the file is.
fn share(data: &[u8], mut answer: Vec<Prop>) -> Answer {
    let file = byo::memory::anonymous().and_then(|mut file| {
        file.write_all(data)?;
        Ok(file)
    });
    match file {
        Ok(file) => {
            answer.push(val("path", byo::memory::path_of(&file)));
            (answer, Some(file))
        }
        Err(e) => {
            tracing::warn!("there is no shared memory: {e}");
            error("failed")
        }
    }
}

/// The answer to `?icons`
fn all_of(props: &[Prop], apps: Vec<String>) -> Answer {
    let set = get(props, "set").unwrap_or_default();
    let Some(list) = list::List::of(set, apps) else {
        return error("no-such-set");
    };
    let text = list.lines();
    let mut answer = vec![
        val("count", list.len().to_string()),
        val("themes", list.themes.join("\n")),
    ];
    if text.len() > INLINE && !has(props, "inline") {
        return share(text.as_bytes(), answer);
    }
    answer.push(val("text", text));
    (answer, None)
}

/// The answer to `?picture`
fn picture(props: &[Prop], tint: Option<Tint>) -> Answer {
    let size = get(props, "size").and_then(|s| s.parse().ok());
    let size = size.unwrap_or(256u32).clamp(8, LARGEST);
    let names = names_of(get(props, "name").unwrap_or_default()).into_iter();
    let all: Vec<String> = names.collect();
    let mut names = all
        .iter()
        .enumerate()
        .map(|(i, n)| match byo_symbols::is_symbol(n) {
            true => names_joined(n, &all[i + 1..]),
            false => n.clone(),
        });
    let Some(mut picture) = names.find_map(|n| icons::by_name(&n, size)) else {
        return error("no-such-icon");
    };
    if let Some(tint) = tint.filter(|_| has(props, "accent")) {
        tint.apply(&mut picture.rgba);
    }
    let Some(data) = picture.to_png() else {
        return error("failed");
    };
    let mut answer = vec![
        val("type", "image/png"),
        val("width", picture.width.to_string()),
        val("height", picture.height.to_string()),
    ];
    if has(props, "inline") {
        answer.push(val("data", base64(&data)));
        return (answer, None);
    }
    share(&data, answer)
}

fn names_joined(first: &str, others: &[String]) -> String {
    let others = others.iter().map(String::as_str);
    let all: Vec<&str> = std::iter::once(first).chain(others).collect();
    all.join(" ")
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let icons = Icons::new(SharedOut::new(io.output));
    icons.out.batch(|em| {
        em.claim_many(&["icon"])?;
        em.observe_many(&OBSERVED)
    });
    let jobs = icons.apps.jobs.clone();
    let icons = Arc::new(Mutex::new(icons));
    let lock = |icons: &Mutex<Icons>, f: &mut dyn FnMut(&mut Icons)| {
        let mut icons = icons.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut icons);
        icons.tell();
    };
    lock(&icons, &mut |_| ());
    // Drawing hundreds of them takes a while, and everyone else needs theirs, too.
    let drawn = icons.clone();
    std::thread::spawn(move || {
        loop {
            let job = jobs.next();
            let mut picture = job.draw();
            lock(&drawn, &mut |icons| icons.loaded(&job, picture.take()));
        }
    });
    byo_kit::input::read_from(io.input, |commands| {
        let mut commands = Some(commands);
        lock(&icons, &mut |icons| {
            let commands = commands.take().into_iter().flatten();
            commands.for_each(|c| icons.command(c));
        });
    });
    0
}

#[cfg(test)]
mod tests;
