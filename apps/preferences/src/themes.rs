//! Which themes there are, from the `desktop-theme` objects of `byo-settings`, and the sheet to choose one in, with
//! pictures of what they look like.

use std::collections::HashMap;

use byo::{Command, Prop};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::icons;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_later, tr_now};

use crate::colors::{Answered, Swatches};
use crate::matching::{Matching, Scene};
use crate::parts::{button, ring, wide_row};
use crate::settings::Settings;

pub const OBSERVED: &str = "desktop-theme";

/// What our own look is called. It isn't in a file.
pub const STANDARD: &str = tr_later!("Default");

/// The headings in the sheet, and which of ours are below each. Those that others made come last.
const FAMILIES: [(&str, &[&str]); 10] = [
    // Only ours
    (tr_later!("Modern"), &[]),
    (
        // Translators: A group of themes that look like Windows, named after the city
        tr_later!("Redmond"),
        &[
            "redmond-vintage",
            "redmond-classic",
            "redmond-blue",
            "redmond-glass",
        ],
    ),
    (
        tr_later!("Cupertino"),
        &[
            "cupertino-vintage",
            "cupertino-classic",
            "cupertino-pinstripe",
            "cupertino-pocket",
        ],
    ),
    // Several companies have made desktops there.
    (
        tr_later!("Mountain View"),
        &["mountain-view-classic", "mountain-view-studio", "paper"],
    ),
    (
        // Translators: A group of themes that look like Unix workstations of the 1990s
        tr_later!("Workstations"),
        &["palo-alto", "redwood-classic", "workstation-classic"],
    ),
    (
        // Translators: A group of themes that look like computers people had at home in the 1980s and 1990s
        tr_later!("Home Computers"),
        &["santa-clara", "text-mode"],
    ),
    (
        // Translators: A group of themes that look like computers in films about the future
        tr_later!("Science Fiction"),
        &["code-amber", "phosphor", "light-grid", "hologram"],
    ),
    (
        // Translators: A group of themes that look like the menus of old video games
        tr_later!("Video Games"),
        &["save-point", "pocket-quest", "illuminated"],
    ),
    (
        // Translators: A group of themes that look like things, such as a music player made of metal or a wooden desk
        tr_later!("Objects"),
        &["rack-unit", "candy-shell", "captains-desk"],
    ),
    (
        // Translators: A group of themes that look as if someone had made them by hand, such as of clay or with crayons
        tr_later!("Made by Hand"),
        &["ea-nasir", "sketchbook", "blueprint", "gingerbread"],
    ),
];

const SHEET: &str = "themes-sheet";

/// How large the sheet is at most
const SIZE: (f64, f64) = (720.0, 600.0);

/// How wide the window is until it has another size
const WINDOW: f64 = 800.0;

/// How wide pictures are on the page, and at most in the sheet. They are 8:5, as those of `previews/make.sh`.
const SMALL: f64 = 120.0;
const LARGE: f64 = 240.0;
const SHAPE: f64 = 5.0 / 8.0;

/// The longest side of a picture in its own pixels. Larger ones are made smaller.
const MOST_PIXELS: u32 = 640;

/// The space between those in the sheet, and what is next to all of them: paddings and the scroll bar
const GAP: f64 = 16.0;
const AROUND: f64 = 72.0;

/// The path and version of a picture
type File = (String, String);

/// One that people can choose. Ours has no ID.
#[derive(Clone, Copy)]
struct Entry<'a> {
    id: Option<&'a str>,
    props: &'a [Prop],
}

impl Entry<'_> {
    fn name(&self) -> &str {
        match self.id {
            Some(_) => get(self.props, "name").unwrap_or_default(),
            None => tr_now!(STANDARD),
        }
    }

    /// The file with its picture. Ours looks different in the dark.
    fn file(&self, look: &[Prop]) -> Option<File> {
        let is_dark = get(look, "color-scheme") != Some("light");
        let dark = get(self.props, "preview-dark").filter(|_| is_dark);
        let path = dark.or_else(|| get(self.props, "preview"))?;
        let version = get(self.props, "preview-version").unwrap_or_default();
        Some((path.to_owned(), version.to_owned()))
    }
}

pub struct Themes {
    /// Their IDs and props, in the order of their names. One is about our own look.
    all: Vec<(String, Vec<Prop>)>,
    /// The pictures that were needed until now. `None` if there is something wrong with the file.
    pictures: HashMap<File, Option<Image>>,
    swatches: Swatches,
    /// The sheet is open.
    is_choosing: bool,
    /// The sheet should show the one that is chosen.
    reveals: bool,
    /// How wide our window and the sheet are
    window: f64,
    width: f64,
    groups: Parts,
    /// What happens to other settings with another theme
    matching: Matching,
}

impl Default for Themes {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            pictures: HashMap::new(),
            swatches: Swatches::default(),
            is_choosing: false,
            reveals: false,
            window: WINDOW,
            width: SIZE.0,
            groups: Parts::default(),
            matching: Matching::default(),
        }
    }
}

type All = [(String, Vec<Prop>)];

/// The one with an ID that is in a file. Without one, it is ours.
fn find<'a>(all: &'a All, id: Option<&str>) -> Option<&'a [Prop]> {
    let id = id?;
    let mut all = all.iter().map(|(_, props)| props.as_slice());
    all.find(|props| !has(props, "standard") && get(props, "theme") == Some(id))
}

/// How many are next to each other in a sheet that is so wide, and how wide each is
fn columns(width: f64) -> (usize, f64) {
    let space = width - AROUND;
    let columns = match space {
        ..220.0 => 1,
        220.0..540.0 => 2,
        _ => 3,
    };
    let each = (space - GAP * (columns - 1) as f64) / columns as f64;
    (columns, each.floor().clamp(60.0, LARGE))
}

/// Scroll to one in the sheet.
fn reveal(at: usize, page: &mut Page) {
    match at {
        // With the heading above it
        0 => page.message("scroll-to", "themes-all-scroll", &[val("y", "0")]),
        at => page.message("reveal", &format!("style-{at}"), &[]),
    }
}

/// Where a key leads to from the one at `at`, which also goes from group to group. `counts` is how many are in each.
fn step(counts: &[usize], columns: usize, at: usize, key: &str) -> Option<usize> {
    let mut rows = Vec::new();
    let mut start = 0;
    for &count in counts {
        let end = start + count;
        while start < end {
            let next = (start + columns).min(end);
            rows.push(start..next);
            start = next;
        }
    }
    let last = start.checked_sub(1)?;
    let row = rows.iter().position(|row| row.contains(&at))?;
    let column = at - rows[row].start;
    let in_row = |i: usize| rows.get(i).map(|r| (r.start + column).min(r.end - 1));
    Some(match key {
        "ArrowLeft" => at.saturating_sub(1),
        "ArrowRight" => (at + 1).min(last),
        "ArrowUp" => row.checked_sub(1).and_then(in_row).unwrap_or(at),
        "ArrowDown" => in_row(row + 1).unwrap_or(at),
        "Home" => 0,
        "End" => last,
        _ => return None,
    })
}

impl Themes {
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { id, props, .. } => {
                self.all.retain(|(i, _)| *i != *id);
                self.all.push((id.to_string(), props));
            }
            Command::Patch { id, props, .. } => {
                let Some((_, old)) = self.all.iter_mut().find(|(i, _)| *i == *id) else {
                    return;
                };
                for prop in props {
                    old.retain(|p| p.key() != prop.key());
                    if !matches!(prop, Prop::Remove { .. }) {
                        old.push(prop);
                    }
                }
            }
            Command::Destroy { id, .. } => self.all.retain(|(i, _)| *i != *id),
            _ => {}
        }
        let name = |props: &[Prop]| get(props, "name").unwrap_or_default().to_lowercase();
        self.all.sort_by_key(|(_, props)| name(props));
    }

    /// Those from files
    fn from_files(&self) -> impl Iterator<Item = &[Prop]> {
        let all = self.all.iter().map(|(_, props)| props.as_slice());
        all.filter(|props| !has(props, "standard"))
    }

    /// The props of the one that an `appearance` has, or `None` for ours
    pub fn of(&self, look: &[Prop]) -> Option<&[Prop]> {
        find(&self.all, get(look, "theme"))
    }

    /// Those with combinations of colors, which people can change for each theme
    pub fn with_colors(&self) -> impl Iterator<Item = &str> {
        let all = self.from_files().filter(|props| has(props, "colors"));
        all.filter_map(|props| get(props, "theme"))
    }

    /// Whether people are choosing one, or are asked something about it
    pub fn is_busy(&self) -> bool {
        self.is_choosing || self.matching.is_open()
    }

    pub fn is_empty(&self) -> bool {
        self.from_files().next().is_none()
    }

    pub fn swatches(&self) -> &Swatches {
        &self.swatches
    }

    fn standard(&self) -> Entry<'_> {
        let mut all = self.all.iter().map(|(_, props)| props.as_slice());
        Entry {
            id: None,
            props: all.find(|p| has(p, "standard")).unwrap_or_default(),
        }
    }

    fn chosen(&self, look: &[Prop]) -> Entry<'_> {
        match self.of(look) {
            Some(props) => Entry {
                id: get(props, "theme"),
                props,
            },
            None => self.standard(),
        }
    }

    /// All in the order of the sheet, below their headings
    fn grouped(&self) -> Vec<(&'static str, Vec<Entry<'_>>)> {
        let all = self.from_files().filter_map(|props| {
            let id = Some(get(props, "theme")?);
            Some(Entry { id, props })
        });
        let mut rest: Vec<Entry> = all.collect();
        let mut groups = vec![(tr!("Modern"), vec![self.standard()])];
        for (family, ids) in FAMILIES {
            let mut own = Vec::new();
            for id in ids {
                let at = rest.iter().position(|e| e.id == Some(*id));
                own.extend(at.map(|at| rest.remove(at)));
            }
            match groups.iter_mut().find(|(name, _)| *name == tr_now!(family)) {
                Some((_, all)) => all.extend(own),
                None => groups.push((tr_now!(family), own)),
            }
        }
        groups.push((tr!("Others"), rest));
        groups.retain(|(_, entries)| !entries.is_empty());
        groups
    }

    fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.grouped().into_iter().flat_map(|(_, entries)| entries)
    }

    // -- Pictures --------------------------------------------------------------------------------

    /// Read the pictures that are shown next.
    pub fn load(&mut self, look: &[Prop], out: &SharedOut) {
        let mut needed: Vec<_> = self.chosen(look).file(look).into_iter().collect();
        if self.is_choosing {
            needed.extend(self.entries().filter_map(|e| e.file(look)));
        }
        for file in needed {
            self.pictures.entry(file).or_insert_with_key(|(path, _)| {
                let data = std::fs::read(path).ok()?;
                let picture = icons::decode(&data, MOST_PIXELS)?;
                Some(out.lock().upload(&picture))
            });
        }
        let theme = self.of(look).map(<[Prop]>::to_vec);
        self.swatches
            .load(theme.as_deref().unwrap_or_default(), out);
    }

    /// Forget those of files that have changed. Nothing may show them any more.
    pub fn clean(&mut self, out: &SharedOut) {
        let light = [val("color-scheme", "light")];
        let known =
            |look: &[Prop]| -> Vec<File> { self.entries().filter_map(|e| e.file(look)).collect() };
        let known = [known(&light), known(&[])].concat();
        self.pictures.retain(|file, image| {
            let is_known = known.contains(file);
            if !is_known && let Some(image) = image.take() {
                out.lock().forget(image);
            }
            is_known
        });
        self.swatches.clean(out);
    }

    /// What a theme looks like
    fn picture(
        &self,
        id: &str,
        entry: Entry,
        look: &[Prop],
        width: f64,
        is_chosen: bool,
        page: &mut Page,
    ) {
        let height = (width * SHAPE).round();
        let file = entry.file(look);
        let image = file.and_then(|f| self.pictures.get(&f)?.as_ref());
        let border = ring(is_chosen);
        let class = format!("flow-horizontal shrink-0 {border} overflow-clip pointer-events-none");
        let props = vec![
            val("class", class),
            val("width", width.to_string()),
            val("height", height.to_string()),
        ];
        match (image, entry.id) {
            (Some(image), _) => {
                // The picture is inside of the border, which shows which one is chosen.
                page.put_with("view", id, &props, |page| {
                    let props = [
                        val("class", "w-full h-full rounded-concentric"),
                        image.prop("background-image"),
                    ];
                    page.put("view", &format!("{id}-image"), &props);
                });
            }
            (None, Some(_)) => drawing(id, entry.props, props, width, page),
            (None, None) => drawing(id, &ours(look), props, width, page),
        }
    }

    // -- On the page -----------------------------------------------------------------------------

    pub fn draw(&self, look: &[Prop], page: &mut Page) {
        let chosen = self.chosen(look);
        let mistakes = get(chosen.props, "mistakes");
        let note = match mistakes.and_then(|m| m.lines().next()) {
            // Translators: {reason} is what is wrong in the file, in English.
            Some(reason) => tr!(
                "{theme}. Parts of this theme’s file are invalid and were ignored. {reason}",
                theme = chosen.name(),
                reason
            ),
            None => chosen.name().to_owned(),
        };
        wide_row("theme", tr!("Theme"), &note, page, |page| {
            page.view("theme", "flex flex-row items-center gap-3", |page| {
                self.picture("theme-now", chosen, look, SMALL, false, page);
                page.view("theme-buttons", "flex flex-col items-start gap-2", |page| {
                    button("theme-change", tr!("Change…"), "default", page);
                    button(
                        "theme-match",
                        tr!("Match Settings to Theme…"),
                        "default",
                        page,
                    );
                });
            });
        });
    }

    /// What to change in the `appearance` object
    pub fn event(&self, kind: &str, id: &str, look: &[Prop]) -> Option<Prop> {
        if kind != "pointerdown" {
            return None;
        }
        let i = id.strip_prefix("theme-accent-")?;
        if i == "multicolor" {
            return Some(Prop::remove("theme-accent"));
        }
        let all = accents(self.of(look)?);
        let [id, ..] = all.get(i.parse::<usize>().ok()?)?;
        Some(val("theme-accent", *id))
    }

    // -- The sheet -------------------------------------------------------------------------------

    /// What is in the sheet, or in that for other settings, if one of them is open
    pub fn update_sheet(&mut self, look: &[Prop], settings: &Settings, page: &mut Page) {
        let theme = find(&self.all, self.matching.theme());
        self.matching.update(theme, settings, page);
        if !self.is_choosing {
            return;
        }
        let (_, width) = columns(self.width);
        let chosen = self.chosen(look).id;
        let mut i = 0;
        let mut groups = Vec::new();
        for (n, (name, entries)) in self.grouped().into_iter().enumerate() {
            groups.push(Part::new("view", format!("themes-{n}"), |id, page| {
                page.view(id, "w-full shrink-0 flex flex-col gap-2", |page| {
                    let class = "text-sm font-semibold text-fg";
                    page.text(&format!("{id}-title"), name, class);
                    // These are the gaps in `columns`.
                    let class = "w-full flex flex-row flex-wrap gap-x-4 gap-y-3";
                    page.view(&format!("{id}-all"), class, |page| {
                        for entry in entries {
                            let id = format!("style-{i}");
                            i += 1;
                            let class = format!("w-[{width}px] flex flex-col items-center gap-1");
                            page.press(&id, &class, |page| {
                                let picture = format!("{id}-picture");
                                let is_chosen = entry.id == chosen;
                                self.picture(&picture, entry, look, width, is_chosen, page);
                                let class = "max-w-full text-xs text-fg text-center truncate";
                                page.text(&format!("{id}-label"), entry.name(), class);
                            });
                        }
                    });
                });
            }));
        }
        let at = self.entries().position(|e| e.id == chosen);
        self.groups.update("themes-all", groups, page);
        if std::mem::take(&mut self.reveals)
            && let Some(at) = at
        {
            reveal(at, page);
        }
    }

    fn open(&mut self, look: &[Prop], settings: &Settings, page: &mut Page) {
        let theme = find(&self.all, get(look, "theme"));
        self.matching.begin(theme, settings);
        self.is_choosing = true;
        self.reveals = true;
        self.groups.clear();
        self.width = (self.window - 24.0).clamp(300.0, SIZE.0);
        let window = [
            val("title", tr!("Theme")),
            val("app-id", crate::APP),
            val("parent", "settings"),
            flag("sheet"),
            flag("modal"),
            val("width", self.width.to_string()),
            val("height", SIZE.1.to_string()),
            val("min-width", "300"),
            val("min-height", "260"),
        ];
        page.put_with("app-window", SHEET, &window, |page| {
            let body = [
                val("class", byo_kit::page::SHEET),
                val("events", "keydown"),
                flag("focusable"),
                flag("autofocus"),
            ];
            let actions = Actions::new()
                .confirm("themes-done", tr!("Done"))
                .with(val("size", "sm"));
            let dialog = Dialog::new("themes-dialog", tr!("Theme"), actions).fills();
            let inside = |page: &mut Page| {
                let class = "w-full flex-1 min-h-0";
                page.scroll("themes-all", class, "flex flex-col gap-4", |_| ());
            };
            page.put_with("view", "themes-body", &body, |page| {
                dialog.draw(page, inside);
            });
        });
    }

    /// The window has gone, and the sheet with it.
    pub fn forget(&mut self) {
        self.matching.end();
        self.close();
    }

    fn close(&mut self) {
        self.is_choosing = false;
        self.groups.clear();
    }

    /// People are done. If they have another theme now, they may be asked about other settings.
    fn finish(&mut self, settings: &Settings, scene: &Scene, page: &mut Page) {
        self.close();
        page.remove("app-window", SHEET);
        let theme = find(&self.all, self.matching.theme());
        self.matching.ask(theme, settings, scene, page);
    }

    /// Choose the one at a place in the sheet. Returns what to change in the `appearance` object, all at once, so that
    /// nobody sees what the theme says about other settings.
    fn choose(&mut self, i: usize, settings: &Settings) -> Option<Vec<Prop>> {
        let id = self.entries().nth(i)?.id.map(str::to_owned);
        let mut changes = vec![match &id {
            Some(id) => val("theme", id.as_str()),
            None => Prop::remove("theme"),
        }];
        let theme = find(&self.all, id.as_deref());
        changes.extend(self.matching.choose(theme, settings));
        Some(changes)
    }

    /// `None` if it wasn't about the sheet. Otherwise, what is on the page may be different.
    pub fn sheet_event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        look: &[Prop],
        settings: &mut Settings,
        scene: &Scene,
    ) -> Option<Answered> {
        let now = match self.matching.is_open() {
            true => self.matching.theme(),
            false => get(look, "theme"),
        };
        let theme = find(&self.all, now);
        let event = (kind, id);
        let matched = (self.matching).event(event, props, theme, self.window, settings);
        if let Some((edits, page)) = matched {
            settings.group = Some(self.matching.group());
            return Some(Answered {
                changes: edits.look,
                unset: edits.unset,
                set: edits.set,
                page: Some(page),
            });
        }
        let mut page = Page::new(());
        let mut changes = Vec::new();
        let size = |name: &str| get(props, name)?.parse::<f64>().ok();
        match (kind, id) {
            // How much space there is for the sheet the next time
            ("configure", "settings") => {
                self.window = size("width").unwrap_or(self.window);
                return None;
            }
            ("press", "theme-change") => self.open(look, settings, &mut page),
            _ if !self.is_choosing => return None,
            ("press", "themes-done") | ("close", SHEET) => {
                self.finish(settings, scene, &mut page);
            }
            ("pointerdown", id) => {
                let i = id.strip_prefix("style-")?.parse().ok()?;
                changes = self.choose(i, settings)?;
            }
            ("keydown", "themes-body") => {
                let with = ["mod-meta", "mod-ctrl", "mod-alt", "mod-shift"];
                if with.iter().any(|name| has(props, name)) {
                    return None;
                }
                match get(props, "key")? {
                    "Escape" | "Enter" => self.finish(settings, scene, &mut page),
                    key => {
                        let groups = self.grouped().into_iter();
                        let counts: Vec<usize> = groups.map(|(_, all)| all.len()).collect();
                        let chosen = self.chosen(look).id;
                        let at = self.entries().position(|e| e.id == chosen)?;
                        let to = step(&counts, columns(self.width).0, at, key)?;
                        if to != at {
                            changes = self.choose(to, settings)?;
                            reveal(to, &mut page);
                        }
                    }
                }
            }
            ("activate", SHEET) => {
                page.focus("themes-body", get(props, "seat").unwrap_or_default());
            }
            ("configure", SHEET) => {
                self.width = size("width").unwrap_or(self.width);
                let size = ["width", "height"].map(|name| Some(val(name, get(props, name)?)));
                let size: Vec<Prop> = size.into_iter().flatten().collect();
                page.patch("app-window", SHEET, &size);
            }
            _ => return None,
        }
        settings.group = Some(self.matching.group());
        Some(Answered {
            changes,
            page: Some(page),
            ..Answered::default()
        })
    }
}

/// The accent colors that a theme has: their IDs, colors and names
pub fn accents(theme: &[Prop]) -> Vec<[&str; 3]> {
    let lines = get(theme, "accents").unwrap_or_default().lines();
    let all = lines.filter_map(|line| {
        let mut parts = line.splitn(3, ' ');
        Some([parts.next()?, parts.next()?, parts.next()?])
    });
    all.collect()
}

/// Our look, as if it was a theme. The colors have to be here, as another theme may be on now.
fn ours(look: &[Prop]) -> Vec<Prop> {
    // The scheme can be that of a theme, so it isn't always the one that someone would get.
    let colors = match get(look, "color-scheme") {
        Some("light") => ["#bae6fd", "#fafafa", "#e4e4e7", "#a1a1aa", "#d4d4d8"],
        _ => ["#1e293b", "#18181b", "#3f3f46", "#71717a", "#3f3f46"],
    };
    let names = ["backdrop", "surface", "titlebar", "fg", "line-strong"];
    let mut props: Vec<Prop> = names
        .into_iter()
        .zip(colors)
        .map(|(n, c)| val(n, c))
        .collect();
    props.push(val("accent", "#3b82f6"));
    props.push(val("window-radius", "12"));
    props.push(val("control-radius", "6"));
    props
}

/// A small window with the colors and corners of a theme, if there is no picture of it. All of them are props, not
/// classes, as classes have those of the theme that is on. `back` is what is behind it.
fn drawing(id: &str, theme: &[Prop], mut back: Vec<Prop>, width: f64, page: &mut Page) {
    let color = |name: &str, other: &'static str| get(theme, name).unwrap_or(other).to_owned();
    let radius = |name: &str, share: f64| {
        let radius = get(theme, name).and_then(|r| r.parse::<f64>().ok());
        val("border-radius", (radius.unwrap_or(0.0) * share).to_string())
    };
    // The lengths are for one that is 96 wide.
    let px = |length: f64| (length * width / 96.0).round();
    let size = |width: f64, height: f64| {
        [("width", width), ("height", height)].map(|(name, v)| val(name, px(v).to_string()))
    };
    let part = |name: &str| format!("{id}-{name}");
    let bar = color("titlebar", "#e4e4e7");
    let bar_end = get(theme, "titlebar-end").map_or(bar.clone(), str::to_owned);
    let button = color("control", "#e4e4e7");
    let line = color("line-strong", "#71717a");
    let inside = format!("p-[{}px]", px(8.0));
    back.push(val("background-color", color("backdrop", "#a1a1aa")));
    page.put_with("view", id, &back, |page| {
        page.view(
            &part("space"),
            &format!("w-full h-full flex {inside}"),
            |page| {
                let props = [
                    val(
                        "class",
                        "w-full h-full flex flex-col border rounded-always overflow-clip",
                    ),
                    val("background-color", color("surface", "#fafafa")),
                    val("border-color", &*line),
                    radius("window-radius", 0.4),
                ];
                page.put_with("view", &part("window"), &props, |page| {
                    let to = match get(theme, "window-buttons") {
                        Some("right") => "justify-end",
                        Some("split") => "justify-between",
                        _ => "justify-start",
                    };
                    let class =
                        format!("w-full shrink-0 flex flex-row items-center gap-px px-0.5 {to}");
                    let gradient = format!("linear-gradient(to right, {bar}, {bar_end})");
                    let props = [
                        val("class", class),
                        val("height", px(10.0).to_string()),
                        val("background-gradient", gradient),
                    ];
                    page.put_with("view", &part("bar"), &props, |page| {
                        let round = match has(theme, "window-buttons") {
                            true => 0.0,
                            false => px(3.0),
                        };
                        for n in 0..3 {
                            let mut props = vec![
                                val("class", "shrink-0 rounded-always border"),
                                val("background-color", &*button),
                                val("border-color", &*line),
                                val("border-radius", round.to_string()),
                            ];
                            props.extend(size(6.0, 6.0));
                            page.put("view", &part(&format!("sign{n}")), &props);
                        }
                    });
                    let mut props = vec![
                        val("class", "m-1 shrink-0"),
                        val("background-color", color("fg", "#71717a")),
                    ];
                    props.extend(size(40.0, 4.0));
                    page.put("view", &part("text"), &props);
                    let mut props = vec![
                        val("class", "mx-1 shrink-0 rounded-always"),
                        val("background-color", color("accent", "#3b82f6")),
                        radius("control-radius", 0.5),
                    ];
                    props.extend(size(24.0, 10.0));
                    page.put("view", &part("button"), &props);
                });
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_from_group_to_group() {
        // 0 | 1 2 3 / 4 | 5 6
        let to = |at, key| step(&[1, 4, 2], 3, at, key).unwrap();
        assert_eq!((to(0, "ArrowDown"), to(1, "ArrowUp")), (1, 0));
        assert_eq!((to(3, "ArrowDown"), to(4, "ArrowDown")), (4, 5));
        assert_eq!((to(6, "ArrowUp"), to(6, "ArrowDown")), (4, 6));
        assert_eq!((to(0, "ArrowLeft"), to(0, "ArrowRight")), (0, 1));
        assert_eq!((to(3, "Home"), to(3, "End")), (0, 6));
        assert_eq!(to(6, "ArrowRight"), 6);
        assert_eq!(step(&[1], 3, 0, "a"), None);
        assert_eq!(step(&[], 3, 0, "End"), None);
    }

    #[test]
    fn at_most_three_in_a_row() {
        assert_eq!(columns(720.0), (3, 205.0));
        assert_eq!(columns(2000.0), (3, LARGE));
        assert_eq!(columns(316.0).0, 2);
        assert_eq!(columns(280.0).0, 1);
        for width in 300..900 {
            let (columns, each) = columns(f64::from(width));
            let all = each * columns as f64 + GAP * (columns - 1) as f64;
            assert!(all <= f64::from(width) - AROUND, "{width}");
        }
    }
}
