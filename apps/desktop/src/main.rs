//! What is behind all windows: a picture, and the files in the folder `Desktop`.
//!
//! The files are a `file-view` of the files daemon, which does everything that one can do with
//! them.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use byo::protocol::ResponseKind;
use byo::screens::{Screens, is_phone};
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::folders::{self, home};
use byo_kit::formats;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::wallpaper::{self, Fit};
use byo_kit::{here, tr, tr_later, tr_now, trc_later};

/// Behind everything that others have
const ORDER: &str = "-900";

/// What `byo-wallpapers` has for pictures from the web, and whom to ask for other ones
const FROM_WEB: &str = "wallpaper";
const WEB: &str = "wallpapers";

/// Our objects that say which color can be read on the picture of the main screen, and on those of phones next to it, for those
/// who draw right on them
const PICTURE: &str = "desktop-picture";

/// What can be done with one of those: names, and labels
const WEB_ITEMS: [(&str, &str); 4] = [
    ("about", tr_later!("About This Picture")),
    ("next", tr_later!("Next Picture")),
    ("keep", tr_later!("Keep This Picture")),
    ("hide", tr_later!("Don’t Show Again")),
];

/// The settings in the domain `desktop`, and what they are by default
const SETTINGS: [(&str, &str); 11] = [
    ("wallpaper", ""),
    ("wallpaper-dark", ""),
    ("fit", "cover"),
    ("color", ""),
    ("icons", "true"),
    ("stacks", "false"),
    ("stack-by", "kind"),
    // Up to the theme
    ("icon-size", ""),
    ("sort", "name"),
    ("descending", "false"),
    ("folder", ""),
];

/// Names, labels and keys of items. The names are those of `.do` in `FILES.md`, and there is a line for each
/// empty one.
type Item = (&'static str, &'static str, &'static str);

/// What can be done with the files
const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("folder", tr_later!("New Folder"), "Ctrl+Shift+N"),
            ("window", tr_later!("New Files Window"), ""),
            ("", "", ""),
            ("open", tr_later!("Open"), "Enter"),
            ("peek", tr_later!("Quick Look"), "Space"),
            ("", "", ""),
            ("rename", tr_later!("Rename"), "F2"),
            ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
            ("compress", tr_later!("Compress"), ""),
            ("share", byo_kit::share::LABEL, ""),
            ("trash", tr_later!("Move to Trash"), "Delete"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            // All others are what the files say, see `DESKTOP.md`.
            ("copy-path", tr_later!("Copy as Path"), "Ctrl+Alt+C"),
            ("move-here", tr_later!("Move Item Here"), "Ctrl+Alt+V"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("sort", tr_later!("Sort By"), ""),
            // Translators: Shows files of the same kind as one pile
            ("stacks", tr_later!("Stacks"), ""),
            ("", "", ""),
            ("larger", tr_later!("Increase Icon Size"), "Ctrl++"),
            ("smaller", tr_later!("Decrease Icon Size"), "Ctrl+-"),
            ("usual-size", tr_later!("Default Icon Size"), "Ctrl+0"),
            ("", "", ""),
            ("hidden", tr_later!("Show Hidden Files"), "Ctrl+H"),
        ],
    ),
];

const SORTS: [(&str, &str); 5] = [
    // Translators: Files are sorted by hand
    ("by-hand", tr_later!("Manual")),
    ("by-name", tr_later!("Name")),
    ("by-size", tr_later!("Size")),
    ("by-modified", tr_later!("Date Modified")),
    ("by-kind", tr_later!("Kind")),
];

/// As `byo-files` calls them
const STACKS: [(&str, &str); 10] = [
    ("none", tr_later!("None")),
    ("kind", tr_later!("Kind")),
    ("opened", tr_later!("Date Last Opened")),
    ("added", tr_later!("Date Added")),
    ("modified", tr_later!("Date Modified")),
    ("created", tr_later!("Date Created")),
    ("size", tr_later!("Size")),
    ("name", tr_later!("Name")),
    ("tags", tr_later!("Tags")),
    ("app", tr_later!("Application")),
];

/// All that a picture depends on
#[derive(Debug, Clone, PartialEq, Default)]
struct Wanted {
    size: (u32, u32),
    path: Option<PathBuf>,
    /// The picture is the one of the theme.
    is_of_theme: bool,
    fit: Fit,
    color: Option<[u8; 3]>,
    is_light: bool,
}

impl Wanted {
    fn back(&self) -> [u8; 3] {
        let plain = if self.is_light { [212; 3] } else { [9, 9, 11] };
        self.color.unwrap_or(plain)
    }
}

/// What is shown, which threads change once they have drawn something
#[derive(Default)]
struct Shown {
    wanted: Wanted,
    image: Option<Image>,
    /// For the IDs, so that a new one can come up over the old one
    number: u64,
    /// Whether it is so bright that text on it has to be dark
    is_bright: bool,
    /// The files as they were drawn, if they are on this one
    files: Option<Vec<Prop>>,
    /// The object that says how bright it is, if it isn't that of the main screen
    told: Option<String>,
}

impl Shown {
    /// What color names have
    fn names(&self) -> Prop {
        val("desktop", self.tone())
    }

    fn tone(&self) -> &'static str {
        if self.is_bright { "dark" } else { "light" }
    }
}

/// What is behind the windows of another screen than the main one: only the picture
struct Other {
    /// The ID of its screen without whose it is, which is a part of ours
    key: String,
    size: (u32, u32),
    shown: Arc<Mutex<Shown>>,
}

/// The start of the IDs of those
const OTHER: &str = "all-on-";

/// The view with the picture: that of the main screen, or of another one
fn wall_of(key: &str) -> String {
    match key {
        "" => "wall".to_owned(),
        key => format!("wall-on-{key}-"),
    }
}

struct Desktop {
    out: SharedOut,
    screens: Screens,
    others: Vec<Other>,
    /// The key of the screen that the files are on, as in `wall_of`. Not if there are none.
    files_on: Option<String>,
    settings: HashMap<&'static str, String>,
    is_light: bool,
    /// What the theme has instead of our own picture
    /// The props of the `appearance` that are about the desktop
    look: BTreeMap<String, String>,
    /// Of the screen, in physical pixels
    size: (u32, u32),
    shown: Arc<Mutex<Shown>>,
    /// The space that others need at the edges, by who they are, and on which screen
    reserved: HashMap<String, ([f64; 4], String)>,
    /// Which of them say that something else is shown instead of files
    covered_by: Vec<String>,
    opener: Option<String>,
    requests: u64,
    /// The pictures from the web that there are now, by the IDs of their objects, and who has them
    from_web: BTreeMap<String, Vec<Prop>>,
    web: Option<String>,
    /// What people are told about a picture that they want to know more about
    about: Vec<Prop>,
    /// Takes messages for all windows
    manager: Option<String>,
    /// The folders in the menu Go
    places: Vec<PathBuf>,
    /// The menus as they were drawn
    menus: Vec<u8>,
}

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => path.into(),
    }
}

/// The folder that is on the desktop, as other programs know it, too
fn desktop_folder() -> PathBuf {
    // Without one, it is the home folder there, which nobody wants to see all of.
    let mut all = folders::special().into_iter();
    let found = all.find(|(_, role)| *role == "desktop");
    found.map_or_else(|| home().join("Desktop"), |(path, _)| path)
}

/// What the theme wants instead of our own picture: a picture, or only a color
fn of_theme(look: &BTreeMap<String, String>) -> (Option<PathBuf>, Option<[u8; 3]>) {
    let of = |name: &str| look.get(name).map(String::as_str);
    let has_none = matches!(of("desktop-look"), Some("plain" | "own"));
    let color = of("backdrop").filter(|_| has_none);
    let picture = of("desktop-picture").map(PathBuf::from);
    (picture, color.and_then(wallpaper::parse_color))
}

/// Draw it, and put it in the place of what is there. This can take a while.
///
/// `phone` is the key and the ID of the screen if that is one next to the main one.
fn show(
    out: &SharedOut,
    shown: &Mutex<Shown>,
    wanted: &Wanted,
    wall: &str,
    phone: Option<(String, String)>,
) {
    let file = wanted.path.as_ref().and_then(|path| {
        let (size, back) = (wanted.size, wanted.back());
        let picture = wallpaper::of(path, size, wanted.fit, back, wanted.is_light);
        if picture.is_none() {
            tracing::warn!("can't show {}", path.display());
        }
        picture
    });
    let picture = match (file, wanted.color) {
        (Some(picture), _) => Some(picture),
        // Someone wants nothing but a color.
        (None, Some(_)) if wanted.path.is_none() => None,
        _ => Some(wallpaper::own(wanted.size, wanted.is_light)),
    };
    let mut shown = shown.lock().expect("nobody panics with it");
    if shown.wanted != *wanted {
        return;
    }
    let [r, g, b] = wanted.back();
    shown.is_bright = match &picture {
        // Names on such pictures were white, with a shadow. They are only dark if it is almost white.
        Some(picture) if wanted.is_of_theme => wallpaper::light(&picture.rgba) > 200.0,
        Some(picture) => wallpaper::is_bright(&picture.rgba),
        None => wallpaper::is_bright(&[r, g, b, 255]),
    };
    let image = picture.map(|p| out.lock().upload(&p));
    let old = shown.number;
    shown.number += 1;
    let mut props = vec![
        val("class", "absolute inset-0 pointer-events-none"),
        val("background-color", format!("#{r:02x}{g:02x}{b:02x}")),
    ];
    props.extend(image.iter().map(|i| i.prop("background-image")));
    let mut page = Page::new(());
    page.patch_with("view", wall, |page| {
        page.put("view", &format!("{wall}{}", shown.number), &props);
    });
    if old > 0 {
        page.remove("view", &format!("{wall}{old}"));
    }
    let names = shown.names();
    if wall == wall_of("") {
        page.put(PICTURE, "picture", &[val("names", shown.tone())]);
    } else if let Some((key, id)) = phone {
        tell_picture(&mut shown, &key, &id, &mut page);
    }
    if let Some(files) = &mut shown.files
        && let Some(prop) = files.iter_mut().find(|p| p.key() == "desktop")
        && *prop != names
    {
        *prop = names.clone();
        page.patch("file-view", "files", &[names]);
    }
    page.send(out);
    if let Some(old) = std::mem::replace(&mut shown.image, image) {
        out.lock().forget(old);
    }
}

/// Say how bright the wallpaper of a phone is that isn't the main screen.
fn tell_picture(shown: &mut Shown, key: &str, id: &str, page: &mut Page) {
    let name = format!("picture-on-{key}");
    let props = [val("names", shown.tone()), val("screen", id)];
    page.put(PICTURE, &name, &props);
    shown.told = Some(name);
}

/// Minimized windows can be icons on the desktop, which only files have to leave free. The sides are as in `reserved`.
fn make_space_for_icons(sides: &mut [f64; 4], props: &[Prop]) {
    let Some(icons) = number(props, "icons") else {
        return;
    };
    let at = match get(props, "side") {
        Some("top") => 0,
        Some("right") => 1,
        Some("left") => 3,
        _ => 2,
    };
    sides[at] = sides[at].max(icons);
}

/// What a `reserve` has if its owner shows something else on the desktop than files
const COVERS: &str = "covers-desktop";

/// Whether something says so, and not that it isn't so any more
fn is_cover(prop: &Prop) -> bool {
    prop.key() == COVERS && !matches!(prop, Prop::Remove { .. })
}

impl Desktop {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&[
                "appearance",
                "reserve",
                "opener",
                "window-manager",
                "screen",
                FROM_WEB,
                WEB,
            ])?;
            for (name, default) in SETTINGS {
                let props = [
                    val("domain", "desktop"),
                    val("key", name),
                    val("default", default),
                ];
                em.upsert("setting", name, &props)?;
            }
            Ok(())
        });
        formats::observe(&out);
        let mut page = Page::new(());
        let props = [
            val("class", "absolute inset-0"),
            val("order", ORDER),
            // Whoever uses the files uses the desktop, too.
            val("events", "resize, pointerdown capture"),
            // The wallpaper goes on below a keyboard that is always there.
            flag("whole-screen"),
        ];
        page.put_with("view", "all", &props, |page| {
            page.view("wall", "absolute inset-0 pointer-events-none", |_| ());
        });
        page.send(&out);
        let mut places = vec![home()];
        places.extend(folders::special().into_iter().map(|(path, _)| path));
        places.push("/".into());
        let mut desktop = Self {
            out,
            screens: Screens::default(),
            others: Vec::new(),
            files_on: None,
            settings: SETTINGS.map(|(k, v)| (k, v.to_owned())).into(),
            is_light: false,
            look: BTreeMap::new(),
            size: (0, 0),
            shown: Arc::default(),
            reserved: HashMap::new(),
            covered_by: Vec::new(),
            opener: None,
            requests: 0,
            from_web: BTreeMap::new(),
            web: None,
            about: Vec::new(),
            manager: None,
            places,
            menus: Vec::new(),
        };
        desktop.draw_menus();
        desktop
    }

    /// On a phone, there is the home screen instead, and others can have something of their own there.
    fn has_files(&self) -> bool {
        self.settings["icons"] != "false" && self.covered_by.is_empty() && self.host().is_some()
    }

    /// Someone shows something else there from now on, or doesn't any more.
    fn cover(&mut self, id: &str, is_covered: bool) {
        if self.covered_by.iter().any(|c| c == id) == is_covered {
            return;
        }
        match is_covered {
            true => self.covered_by.push(id.to_owned()),
            false => self.covered_by.retain(|c| c != id),
        }
        self.draw_menus();
    }

    /// The key of the screen that has files if people want any: the main one, or else the first one that isn't a phone
    fn host(&self) -> Option<String> {
        let main = self.screens.main();
        if self.screens.len() < 2 {
            let says_so = self.look.get("device").is_some_and(|d| is_phone(d));
            let is_phone = says_so || main.is_some_and(|s| s.is_phone());
            return (!is_phone).then(String::new);
        }
        if main.is_none_or(|s| !s.is_phone()) {
            return Some(String::new());
        }
        let others = self.screens.iter().filter(|s| !s.is_phone());
        let first = others.min_by(|a, b| a.id.cmp(&b.id));
        first.map(|s| s.key().to_owned())
    }

    /// The ID of a screen
    fn id_of(&self, key: &str) -> &str {
        let screen = match key {
            "" => self.screens.main(),
            key => self.screens.iter().find(|s| s.key() == key),
        };
        screen.map_or("", |s| s.id.as_str())
    }

    /// What is on a screen
    fn shown_on(&self, key: &str) -> Option<&Arc<Mutex<Shown>>> {
        match key {
            "" => Some(&self.shown),
            key => (self.others.iter())
                .find(|o| o.key == key)
                .map(|o| &o.shown),
        }
    }

    /// What the menu bar has while no window is active
    fn draw_menus(&mut self) {
        let mut page = Page::new(());
        let app = [
            val("window", "all"),
            val("standard", "app"),
            val("label", tr!("Desktop")),
        ];
        page.put_with("menu", "app", &app, |page| {
            let label = [val("label", tr!("Change Wallpaper…"))];
            page.put("menu-item", "do-wallpaper", &label);
            if self.host_from_web().is_some() {
                for (name, label) in WEB_ITEMS {
                    let label = [val("label", tr_now!(label))];
                    page.put("menu-item", &format!("web-{name}"), &label);
                }
            }
        });
        let bar = [val("window", "all"), flag("desktop")];
        page.put_with("menu", "bar", &bar, |page| {
            for (title, items) in MENUS {
                let props = byo_kit::bar::title(here!(), title);
                page.put_with("menu-item", &format!("title-{title}"), &props, |page| {
                    for (i, item) in items.iter().enumerate() {
                        self.draw_item(&format!("line-{title}-{i}"), item, page);
                    }
                });
            }
            let title = byo_kit::bar::title(here!(), trc_later!("menu", "Go"));
            page.put_with("menu-item", "title-Go", &title, |page| {
                for (i, path) in self.places.iter().enumerate() {
                    let name = path.file_name().map(|n| n.to_string_lossy());
                    let label = match i {
                        // Translators: The folder with all files of a person
                        0 => tr!("Home").into(),
                        _ => name.unwrap_or(tr!("Computer").into()),
                    };
                    page.put("menu-item", &format!("go-{i}"), &[val("label", label)]);
                }
            });
        });
        if page.commands != self.menus {
            self.menus.clone_from(&page.commands);
            page.send(&self.out);
        }
    }

    fn draw_item(&self, line: &str, (name, label, keys): &Item, page: &mut Page) {
        if name.is_empty() {
            return page.put("menu-item", line, &[val("type", "separator")]);
        }
        let mut props = vec![val("label", tr_now!(label))];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        let is_off = !self.has_files() && *name != "window";
        flag_if(&mut props, "disabled", is_off);
        let id = format!("do-{name}");
        match *name {
            "sort" => page.put_with("menu-item", &id, &props, |page| {
                for (by, label) in SORTS {
                    page.put(
                        "menu-item",
                        &format!("do-{by}"),
                        &[val("label", tr_now!(label))],
                    );
                }
            }),
            "stacks" => page.put_with("menu-item", &id, &props, |page| {
                let now = match &*self.settings["stacks"] {
                    "true" => &*self.settings["stack-by"],
                    _ => "none",
                };
                for (by, label) in STACKS {
                    let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
                    flag_if(&mut props, "checked", by == now);
                    page.put("menu-item", &format!("do-stack-{by}"), &props);
                }
            }),
            _ => page.put("menu-item", &id, &props),
        }
    }

    /// Someone has chosen an item of a menu.
    fn choose(&mut self, item: &str, seat: &str) {
        if let Some(place) = item.strip_prefix("go-") {
            let place = place.parse().ok().and_then(|i: usize| self.places.get(i));
            if let Some(path) = place.map(|p| p.to_string_lossy().into_owned()) {
                self.open(vec![val("paths", path)]);
            }
            return;
        }
        if let Some(name) = item.strip_prefix("web-") {
            return self.do_with_picture(name);
        }
        match item.strip_prefix("do-") {
            Some("window") => self.open(vec![val("paths", home().to_string_lossy())]),
            Some("wallpaper") => self.open(vec![val("url", "byo-settings:desktop")]),
            Some(name) if self.has_files() => {
                let mut props = vec![val("name", name)];
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.out.batch(|em| em.message("do", "files", &props));
            }
            _ => {}
        }
    }

    /// The picture from the web that is on a screen, if there is one
    fn of_web(&self, screen: &str) -> Option<&Vec<Prop>> {
        let on = |props: &Vec<Prop>| get(props, "screen").map(str::to_owned);
        let mut own = self.from_web.values();
        let own = own.find(|p| on(p).as_deref() == Some(screen));
        own.or_else(|| self.from_web.values().find(|p| on(p).is_none()))
    }

    fn host_from_web(&self) -> Option<&Vec<Prop>> {
        self.of_web(self.id_of(&self.host().unwrap_or_default()))
    }

    /// Something in the menu about the picture from the web that the files are on
    fn do_with_picture(&mut self, name: &str) {
        let Some(picture) = self.host_from_web().cloned() else {
            return;
        };
        if name == "about" {
            return self.tell_about(picture);
        }
        let Some(web) = self.web.clone() else {
            return;
        };
        let of = |name| Some(val(name, get(&picture, name)?));
        let props: Vec<_> = [of("picture"), of("screen")]
            .into_iter()
            .flatten()
            .collect();
        let seq = self.requests;
        self.requests += 1;
        self.out.batch(|em| em.request(name, seq, &web, &props));
    }

    /// Who made it, and what one may do with it
    fn tell_about(&mut self, picture: Vec<Prop>) {
        let of = |name| get(&picture, name).unwrap_or_default();
        let by = match of("date") {
            "" => of("by").to_owned(),
            date => format!("{}, {date}", of("by")),
        };
        let lines = [&*by, of("source"), of("license")];
        let lines: Vec<_> = lines.into_iter().filter(|l| !l.is_empty()).collect();
        let is_link = |name| of(name).starts_with("https://");
        let mut alert = Alert::new(of("title"))
            .text(&lines.join("\n"))
            .button("ok", tr!("OK"))
            .with("default", "ok");
        if is_link("url") {
            alert = alert.button("url", tr!("Show Web Page"));
        }
        if is_link("license-url") {
            alert = alert.button("license-url", tr!("Show License"));
        }
        let mut page = Page::new(());
        alert.put("about", &mut page);
        page.send(&self.out);
        self.about = picture;
    }

    /// Have an app open something.
    fn open(&mut self, mut what: Vec<Prop>) {
        let Some(opener) = self.opener.clone() else {
            return self.notify(tr!("Files can’t be opened because byo-apps isn’t running"));
        };
        // With a phone next to it, the window should be here and not there.
        if let Some(key) = self.host()
            && self.screens.iter().any(|s| s.is_phone())
        {
            what.push(val("screen", self.id_of(&key)));
        }
        let seq = self.requests;
        self.requests += 1;
        self.out.batch(|em| em.request("open", seq, &opener, &what));
    }

    /// Someone pressed something here, so no window is the active one any more.
    fn come_to_front(&self, seat: &str) {
        let seat_prop = (!seat.is_empty()).then(|| val("seat", seat));
        if let Some(manager) = &self.manager {
            self.out
                .batch(|em| em.message("deactivate", manager, seat_prop.as_slice()));
        }
        // Files take the focus themselves.
        if !self.has_files() {
            let mut page = Page::new(());
            page.focus("all", seat);
            page.send(&self.out);
        }
    }

    /// `screen` is its ID.
    fn wanted(&self, size: (u32, u32), screen: &str) -> Wanted {
        if let Some(picture) = self.of_web(screen) {
            return Wanted {
                size,
                path: get(picture, "path").map(PathBuf::from),
                is_of_theme: false,
                fit: Fit::parse(get(picture, "fit").unwrap_or_default()),
                color: None,
                is_light: self.is_light,
            };
        }
        let set = |name: &str| Some(&*self.settings[name]).filter(|v| !v.is_empty());
        let dark = set("wallpaper-dark").filter(|_| !self.is_light);
        let path = dark.or(set("wallpaper")).map(expand);
        let color = set("color").and_then(wallpaper::parse_color);
        let has_own = path.is_some() || color.is_some();
        let (picture, plain) = of_theme(&self.look);
        let (picture, plain) = (picture.filter(|_| !has_own), plain.filter(|_| !has_own));
        let fit = match picture {
            Some(_) => Fit::default(),
            None => Fit::parse(&self.settings["fit"]),
        };
        Wanted {
            size,
            color: color.or(plain),
            is_of_theme: picture.is_some(),
            path: path.or(picture),
            fit,
            is_light: self.is_light,
        }
    }

    fn update_look(&mut self, props: &[Prop]) {
        let old = self.host();
        self.keep_look(props);
        if self.host() != old {
            self.draw_files();
            self.draw_menus();
        }
    }

    fn keep_look(&mut self, props: &[Prop]) {
        for prop in props {
            let key = prop.key();
            if ![
                "color-scheme",
                "desktop-look",
                "desktop-picture",
                "backdrop",
                "device",
            ]
            .contains(&key)
            {
                continue;
            }
            match prop {
                Prop::Value { value, .. } => drop(self.look.insert(key.into(), value.to_string())),
                _ => drop(self.look.remove(key)),
            }
        }
        self.is_light = self.look.get("color-scheme").is_some_and(|s| s == "light");
        self.draw_walls();
    }

    fn draw_walls(&self) {
        self.draw_wall("", self.size, &self.shown);
        for other in &self.others {
            self.draw_wall(&other.key, other.size, &other.shown);
        }
    }

    /// There are more screens, or fewer. All but one only have a picture.
    fn update_screens(&mut self) {
        let main = self.screens.main().map(|s| s.id.clone());
        let mut page = Page::new(());
        let others: Vec<_> = (self.screens.iter())
            .filter(|s| Some(&s.id) != main.as_ref())
            .map(|s| (s.key().to_owned(), s.id.clone()))
            .collect();
        for gone in self
            .others
            .iter()
            .filter(|o| !others.iter().any(|(key, _)| *key == o.key))
        {
            page.remove("view", &format!("{OTHER}{}", gone.key));
            let mut shown = gone.shown.lock().expect("nobody panics with it");
            // Whoever is still drawing it doesn't have to go on.
            shown.wanted = Wanted::default();
            if let Some(told) = shown.told.take() {
                page.remove(PICTURE, &told);
            }
            if let Some(image) = shown.image.take() {
                self.out.lock().forget(image);
            }
        }
        self.others
            .retain(|o| others.iter().any(|(key, _)| *key == o.key));
        for (key, id) in others {
            if self.others.iter().any(|o| o.key == key) {
                continue;
            }
            let props = [
                val("class", "absolute inset-0"),
                val("order", ORDER),
                val("screen", id),
                val("events", "resize, pointerdown capture"),
                flag("whole-screen"),
            ];
            page.put_with("view", &format!("{OTHER}{key}"), &props, |page| {
                page.view(
                    &wall_of(&key),
                    "absolute inset-0 pointer-events-none",
                    |_| (),
                );
            });
            self.others.push(Other {
                key,
                size: (0, 0),
                shown: Arc::default(),
            });
        }
        // One of them may be a phone now, or none any more.
        for other in &self.others {
            let screen = self.screens.iter().find(|s| s.key() == other.key);
            let mut shown = other.shown.lock().expect("nobody panics with it");
            match screen.filter(|s| s.is_phone()) {
                Some(screen) if shown.told.is_none() && shown.number > 0 => {
                    tell_picture(&mut shown, &other.key, &screen.id, &mut page);
                }
                Some(_) => {}
                None => {
                    if let Some(told) = shown.told.take() {
                        page.remove(PICTURE, &told);
                    }
                }
            }
        }
        page.send(&self.out);
        // The files leave space for the panels of the screen that they are on, which may be another one now.
        self.draw_files();
        // So may the picture on it.
        self.draw_walls();
        self.draw_menus();
    }

    fn draw_wall(&self, key: &str, size: (u32, u32), shown: &Arc<Mutex<Shown>>) {
        let id = self.id_of(key);
        let wanted = self.wanted(size, id);
        if wanted.size.0 == 0 || wanted.size.1 == 0 {
            return;
        }
        {
            let mut shown = shown.lock().expect("nobody panics with it");
            if shown.wanted == wanted {
                return;
            }
            shown.wanted = wanted.clone();
        }
        let (out, shown, wall) = (self.out.clone(), shown.clone(), wall_of(key));
        let phone = self.screens.get(id).filter(|s| s.is_phone());
        let phone = phone.map(|s| (key.to_owned(), s.id.clone()));
        std::thread::spawn(move || show(&out, &shown, &wanted, &wall, phone));
    }

    fn draw_files(&mut self) {
        let host = self.host().filter(|_| self.has_files());
        // They were on another screen, or that is gone, with all that was in its view.
        let old = self
            .files_on
            .take()
            .filter(|old| Some(old) != host.as_ref());
        if let Some(shown) = old.and_then(|old| self.shown_on(&old)) {
            let mut shown = shown.lock().expect("nobody panics with it");
            if shown.files.take().is_some() && host.is_none() {
                let mut page = Page::new(());
                page.remove("file-view", "files");
                page.send(&self.out);
            }
        }
        self.files_on.clone_from(&host);
        let Some(key) = host else {
            return;
        };
        let Some(shown) = self.shown_on(&key).cloned() else {
            return;
        };
        let mut shown = shown.lock().expect("nobody panics with it");
        let wanted = {
            let folder = match &*self.settings["folder"] {
                "" => desktop_folder(),
                folder => expand(folder),
            };
            // Panels and the dock have to be out of the way.
            let own = self.id_of(&key);
            let is_here = |screen: &str| match screen {
                // Without one, it is about the main screen.
                "" => key.is_empty(),
                screen => screen == own,
            };
            let its = self.reserved.values().filter(|(_, screen)| is_here(screen));
            let most = |i: usize| its.clone().map(|(r, _)| r[i]).fold(0.0, f64::max);
            let [top, right, bottom, left] = [0, 1, 2, 3].map(|i| most(i) + 4.0);
            // Files aren't below that keyboard, and the dock is above it.
            let bottom = bottom + self.screens.get(own).map_or(0.0, |s| s.inset);
            let class = format!(
                "absolute dir-auto left-[{left}px] right-[{right}px] top-[{top}px] bottom-[{bottom}px]"
            );
            let mut props = vec![
                val("path", folder.to_string_lossy()),
                val("view", "grid"),
                val("class", class),
                shown.names(),
                flag("multiple"),
                flag("editable"),
                val("sort", &*self.settings["sort"]),
            ];
            let size = Some(&*self.settings["icon-size"]).filter(|s| !s.is_empty());
            props.extend(size.map(|size| val("icon-size", size)));
            flag_if(
                &mut props,
                "descending",
                self.settings["descending"] == "true",
            );
            if self.settings["stacks"] == "true" {
                props.push(val("stacks", &*self.settings["stack-by"]));
            }
            if self.host_from_web().is_some() {
                let items = WEB_ITEMS.map(|(name, label)| format!("{name}={}", tr_now!(label)));
                props.push(val("menu", items.join("\n")));
            }
            props
        };
        if shown.files.as_ref() == Some(&wanted) {
            return;
        }
        let view = match &*key {
            "" => "all".to_owned(),
            key => format!("{OTHER}{key}"),
        };
        let mut page = Page::new(());
        page.patch_with("view", &view, |page| {
            page.put("file-view", "files", &wanted);
        });
        page.send(&self.out);
        shown.files = Some(wanted);
    }

    /// Another picture from the web, or none any more
    fn update_web(&mut self, id: String, props: Option<Vec<Prop>>) {
        match props {
            Some(props) => drop(self.from_web.insert(id, props)),
            None => drop(self.from_web.remove(&id)),
        }
        self.draw_walls();
        self.draw_files();
        self.draw_menus();
    }

    fn update(&mut self, command: Command) {
        if self.screens.apply(&command) {
            return self.update_screens();
        }
        match command {
            Command::Upsert { kind, id, props } => match &*kind {
                "appearance" => {
                    // What it doesn't say any more is gone.
                    let is_there = |key: &String| props.iter().any(|p| p.key() == key);
                    let gone = self.look.keys().filter(|key| !is_there(key));
                    let gone: Vec<Prop> = gone.map(|key| Prop::remove(key.clone())).collect();
                    let props: Vec<Prop> = gone.into_iter().chain(props).collect();
                    self.update_look(&props);
                }
                "opener" => self.opener = Some(id.to_string()),
                FROM_WEB => self.update_web(id.to_string(), Some(props)),
                WEB => self.web = Some(id.to_string()),
                "window-manager" => self.manager = Some(id.to_string()),
                "reserve" => {
                    let sides = ["top", "right", "bottom", "left"];
                    let mut sides = sides.map(|s| number(&props, s).unwrap_or(0.0));
                    make_space_for_icons(&mut sides, &props);
                    let screen = get(&props, "screen").unwrap_or_default().to_owned();
                    self.reserved.insert(id.to_string(), (sides, screen));
                    let is_covered = props.iter().any(is_cover);
                    self.cover(&id, is_covered);
                    self.draw_files();
                }
                _ => {}
            },
            Command::Patch { kind, props, id } => match &*kind {
                "appearance" => {
                    self.update_look(&props);
                }
                "reserve" => {
                    if let Some((all, _)) = self.reserved.get_mut(&*id) {
                        for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                            all[i] = number(&props, side).unwrap_or(all[i]);
                        }
                        make_space_for_icons(all, &props);
                    }
                    if has(&props, COVERS) {
                        let is_covered = props.iter().any(is_cover);
                        self.cover(&id, is_covered);
                    }
                    self.draw_files();
                }
                _ => {}
            },
            Command::Destroy { kind, id } if kind == "reserve" => {
                self.reserved.remove(&*id);
                self.cover(&id, false);
                self.draw_files();
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Destroy { kind, id } if kind == FROM_WEB => {
                self.update_web(id.to_string(), None);
            }
            Command::Destroy { kind, .. } if kind == WEB => self.web = None,
            Command::Response { kind, props, .. }
                if matches!(kind.as_str(), "next" | "hide" | "keep") =>
            {
                match get(&props, "error") {
                    // Our own words, or those of the orchestrator
                    Some("unhandled") => self.notify(tr!("Online images aren’t available")),
                    Some(error) => self.notify(error),
                    None if kind.as_str() == "keep" => {
                        self.notify(tr!("The image was saved to your pictures"));
                    }
                    None => {}
                }
            }
            Command::Destroy { kind, .. } if kind == "window-manager" => self.manager = None,
            Command::Response { kind, props, .. } if kind == ResponseKind::Other("open".into()) => {
                if has(&props, "error") {
                    self.notify(tr!("No app is installed that can open this file"));
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            _ => {}
        }
    }

    fn notify(&self, text: &str) {
        let props = [
            val("app", tr!("Desktop")),
            val("summary", text),
            val("timeout", "5000"),
        ];
        self.out
            .batch(|em| em.upsert("notification", "note", &props));
    }

    /// Someone shows files in another way, with the menu of the desktop.
    fn keep_options(&mut self, props: &[Prop]) {
        let mut new: Vec<(&'static str, &str)> = ["icon-size", "sort", "descending"]
            .into_iter()
            .filter_map(|name| Some((name, get(props, name)?)))
            .collect();
        match get(props, "stacks") {
            Some("none") => new.push(("stacks", "false")),
            // The other setting is only what they are by, also while there are none.
            Some(by) => new.extend([("stacks", "true"), ("stack-by", by)]),
            None => {}
        }
        new.retain(|(name, value)| self.settings[name] != *value);
        if new.is_empty() {
            return;
        }
        self.out.batch(|em| {
            let mut new = new.iter();
            new.try_for_each(|(name, value)| em.message("set", name, &[val("value", *value)]))
        });
        for (name, value) in new {
            self.settings.insert(name, value.to_owned());
        }
        self.draw_files();
        self.draw_menus();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            ("all", "resize") => {
                let scale = number(props, "scale").unwrap_or(1.0);
                let side = |n| (number(props, n).unwrap_or(0.0) * scale).round().max(0.0) as u32;
                self.size = (side("width"), side("height"));
                self.draw_walls();
            }
            (other, "resize") if other.starts_with(OTHER) => {
                let scale = number(props, "scale").unwrap_or(1.0);
                let side = |n| (number(props, n).unwrap_or(0.0) * scale).round().max(0.0) as u32;
                let mut others = self.others.iter_mut();
                if let Some(it) = others.find(|o| o.key == other[OTHER.len()..]) {
                    it.size = (side("width"), side("height"));
                }
                self.draw_walls();
            }
            (all, "pointerdown") if all == "all" || all.starts_with(OTHER) => {
                self.come_to_front(get(props, "seat").unwrap_or_default());
                // It is for what is below the pointer.
                return false;
            }
            (item, "activate") => {
                self.choose(item, get(props, "seat").unwrap_or_default());
            }
            ("files", "open") => {
                let mut what = vec![val("paths", get(props, "path").unwrap_or_default())];
                // Its window comes out of the icon.
                what.extend(get(props, "from").map(|f| val("from", f)));
                self.open(what);
            }
            ("files", "options") => self.keep_options(props),
            ("files", "do") => self.do_with_picture(get(props, "name").unwrap_or_default()),
            ("about", "press") => {
                let mut page = Page::new(());
                page.remove("alert", "about");
                page.send(&self.out);
                let picture = std::mem::take(&mut self.about);
                if let name @ ("url" | "license-url") = Answer::of(props).button
                    && let Some(url) = get(&picture, name)
                {
                    self.open(vec![val("url", url)]);
                }
            }
            ("note", "close") => self.out.batch(|em| em.destroy("notification", "note")),
            (name, "change") => {
                let Some(value) = self.settings.get_mut(name) else {
                    return false;
                };
                get(props, "value").unwrap_or_default().clone_into(value);
                self.draw_walls();
                self.draw_files();
                self.draw_menus();
            }
            _ => return false,
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let folder = desktop_folder();
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!("can't make {}: {e}", folder.display());
    }
    let mut desktop = Desktop::new(SharedOut::new(io::stdout()));
    byo_kit::input::read(|commands| {
        let is_new = formats::is_new(&commands);
        for command in commands {
            desktop.update(command);
        }
        if is_new {
            // The menus may be in another language now, also that of the files.
            desktop.draw_menus();
            desktop.draw_files();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;
    use std::time::{Duration, Instant};

    #[test]
    fn each_screen_has_a_picture() {
        let (out, take) = test_out();
        let mut desktop = Desktop::new(out);
        take();
        let send = |desktop: &mut Desktop, text: &str| {
            for command in parse(text).unwrap() {
                desktop.update(command);
            }
            take()
        };
        let out = send(
            &mut desktop,
            "+screen c:dp-1 x=0 y=0 width=32 height=18 scale=1 main",
        );
        assert!(!out.contains("screen="), "{out}");
        let out = send(
            &mut desktop,
            "+screen c:dp-2 x=32 y=0 width=16 height=9 scale=1
             +reserve p:space top=32 +reserve p:space-2 top=50 screen=c:dp-2",
        );
        assert!(out.contains("+view all-on-dp-2 "), "{out}");
        assert!(
            out.contains("top-[36px]") && !out.contains("top-[54px]"),
            "{out}"
        );
        let mut out = send(
            &mut desktop,
            "!resize 0 all-on-dp-2 width=16 height=9 scale=2",
        );
        let start = Instant::now();
        while !out.contains("+view wall-on-dp-2-1 ") {
            assert!(start.elapsed() < Duration::from_secs(20), "{out}");
            std::thread::sleep(Duration::from_millis(5));
            out += &take();
        }
        assert!(out.contains("s=32,v=18"), "{out}");
        let out = send(&mut desktop, "-screen c:dp-2");
        assert!(out.contains("-view all-on-dp-2"), "{out}");
    }

    #[test]
    fn files_are_on_the_monitor_next_to_a_phone() {
        for is_phone_main in [true, false] {
            let (out, take) = test_out();
            let mut desktop = Desktop::new(out);
            take();
            let send = |desktop: &mut Desktop, text: &str| {
                for command in parse(text).unwrap() {
                    desktop.update(command);
                }
                take()
            };
            let (phone, monitor) = match is_phone_main {
                true => ("main", ""),
                false => ("", "main"),
            };
            send(
                &mut desktop,
                &format!(
                    "+opener a:opener +appearance s:look {}
                     +screen c:p x=0 y=0 width=9 height=18 scale=1 device=phone {phone}",
                    if is_phone_main { "device=phone" } else { "" }
                ),
            );
            let out = send(
                &mut desktop,
                &format!(
                    "+screen c:d x=100 y=0 width=32 height=18 scale=1 {monitor}
                     +reserve p:phone top=44 screen=c:p +reserve p:space top=32 screen=c:d"
                ),
            );
            let view = if is_phone_main { "all-on-d" } else { "all" };
            assert_eq!(
                desktop.files_on.as_deref(),
                Some(if is_phone_main { "d" } else { "" })
            );
            assert!(out.contains(&format!("@view {view} ")), "{out}");
            assert!(out.contains("top-[36px]"), "{out}");
            let out = send(&mut desktop, "!open 0 files path=/a");
            assert!(
                out.contains("?open 0 a:opener paths=\"/a\" screen=c:d"),
                "{out}"
            );

            // The phone has its picture, and says which color can be read on it.
            let view = if is_phone_main { "all" } else { "all-on-p" };
            let mut out = send(
                &mut desktop,
                &format!("!resize 0 {view} width=9 height=18 scale=1"),
            );
            let expected = match is_phone_main {
                true => "+desktop-picture picture names=",
                false => "+desktop-picture picture-on-p names=",
            };
            let start = Instant::now();
            while !out.contains(expected) {
                assert!(start.elapsed() < Duration::from_secs(20), "{out}");
                std::thread::sleep(Duration::from_millis(5));
                out += &take();
            }

            // Without the monitor, there are no files.
            let out = send(&mut desktop, "-screen c:d @screen c:p main");
            if is_phone_main {
                assert!(out.contains("-view all-on-d"), "{out}");
            }
            assert_eq!(desktop.files_on, None);
            assert!(!out.contains("+file-view"), "{out}");
        }
    }

    #[test]
    fn pictures_from_the_web() {
        let (out, take) = test_out();
        let mut desktop = Desktop::new(out);
        take();
        let send = |desktop: &mut Desktop, text: &str| {
            for command in parse(text).unwrap() {
                desktop.update(command);
            }
            take()
        };
        send(
            &mut desktop,
            "+opener a:opener +screen c:dp-1 x=0 y=0 width=32 height=18 scale=1 main
             +screen c:dp-2 x=32 y=0 width=16 height=9 scale=1
             !change 0 wallpaper value='/own.png'",
        );
        let path = |desktop: &Desktop, screen: &str| {
            let wanted = desktop.wanted((32, 18), screen);
            (wanted.path.unwrap(), wanted.fit)
        };
        assert_eq!(path(&desktop, "c:dp-1"), ("/own.png".into(), Fit::Cover));
        let out = send(
            &mut desktop,
            "+wallpapers w:all state=ok +wallpaper w:now path='/web.jpg' fit=frame \
             picture=met-1 title=Wheat by=Vincent date=1889 source='The Met' license='Public domain' \
             url='https://a.org/1' license-url='https://b.org/2'",
        );
        assert!(
            out.contains("+menu-item web-next label=\"Next Picture\""),
            "{out}"
        );
        assert!(
            out.contains(" menu=\"about=About This Picture\\nnext="),
            "{out}"
        );
        for screen in ["c:dp-1", "c:dp-2"] {
            assert_eq!(path(&desktop, screen), ("/web.jpg".into(), Fit::Frame));
        }
        let out = send(&mut desktop, "!activate 0 web-hide");
        assert!(out.contains("?hide 0 w:all picture=met-1"), "{out}");
        let out = send(&mut desktop, "!do 0 files name=about");
        assert!(out.contains("+alert about title=Wheat"), "{out}");
        assert!(
            out.contains("Vincent, 1889\\nThe Met\\nPublic domain"),
            "{out}"
        );
        let out = send(&mut desktop, "!press 0 about button=url");
        assert!(out.contains("-alert about"), "{out}");
        assert!(
            out.contains("?open 1 a:opener url=\"https://a.org/1\"")
                || out.contains("?open 1 a:opener url=https://a.org/1"),
            "{out}"
        );
        let out = send(&mut desktop, ".next 0 error='The Met is busy'");
        assert!(
            out.contains("+notification note") && out.contains("The Met is busy"),
            "{out}"
        );
        // One of them has its own.
        send(
            &mut desktop,
            "+wallpaper w:now-dp-2 path='/b.jpg' fit=cover screen=c:dp-2",
        );
        assert_eq!(path(&desktop, "c:dp-2").0, PathBuf::from("/b.jpg"));
        assert_eq!(path(&desktop, "c:dp-1").0, PathBuf::from("/web.jpg"));
        let out = send(&mut desktop, "-wallpaper w:now -wallpaper w:now-dp-2");
        assert!(!out.contains("web-next"), "{out}");
        assert_eq!(path(&desktop, "c:dp-1").0, PathBuf::from("/own.png"));
    }

    #[test]
    fn a_phone_has_no_files_on_its_wallpaper() {
        let (out, take) = test_out();
        let mut desktop = Desktop::new(out);
        take();
        let send = |desktop: &mut Desktop, text: &str| {
            for command in parse(text).unwrap() {
                desktop.update(command);
            }
            take()
        };
        let out = send(&mut desktop, "+reserve p:space top=32");
        assert!(out.contains("+file-view files "), "{out}");
        let out = send(&mut desktop, "+appearance s:look device=phone");
        assert!(out.contains("-file-view files"), "{out}");
        let out = send(&mut desktop, "+reserve p:space top=44 safe");
        assert!(!out.contains("+file-view"), "{out}");
        let out = send(&mut desktop, "+appearance s:look color-scheme=dark");
        assert!(out.contains("+file-view files "), "{out}");
    }

    #[test]
    fn wallpaper_and_files() {
        let (out, take) = test_out();
        let mut desktop = Desktop::new(out);
        assert!(take().contains("+setting wallpaper domain=desktop key=wallpaper"));
        let send = |desktop: &mut Desktop, text: &str| {
            parse(text)
                .unwrap()
                .into_iter()
                .for_each(|c| desktop.update(c));
            take()
        };
        // What threads draw comes later, or is there already.
        let wait = |mut all: String, part: &str| {
            let start = Instant::now();
            while !all.contains(part) {
                assert!(start.elapsed() < Duration::from_secs(20), "no {part}");
                std::thread::sleep(Duration::from_millis(5));
                all += &take();
            }
            all
        };
        let all = send(&mut desktop, "!resize 0 all width=32 height=18 scale=2");
        let all = wait(all, "+view wall1 ");
        assert!(all.contains("+desktop-picture picture names="), "{all}");
        assert!(
            all.contains("s=64,v=36"),
            "as many pixels as the screen has"
        );
        assert!(all.contains("background-image=$img(1)"));
        let all = send(&mut desktop, "+appearance s:look color-scheme=light");
        let all = wait(all, "a=d,d=I,i=1");
        assert!(all.contains("-view wall1"));
        let all = send(&mut desktop, "!change 0 color value='#ff0000'");
        assert!(wait(all, "+view wall3").contains("background-color=\"#ff0000\""));

        let out = send(
            &mut desktop,
            "+reserve l:space bottom=76 dock +opener a:opener",
        );
        assert!(
            out.contains("+file-view files ") && out.contains("bottom-[80px]"),
            "{out}"
        );
        let out = send(
            &mut desktop,
            "+reserve l:space side=left dock icons=90 @reserve l:space side=left icons=174",
        );
        assert!(
            out.contains("left-[178px]") && out.contains("bottom-[4px]"),
            "{out}"
        );
        // The launcher shows apps there, until it doesn't any more.
        let out = send(&mut desktop, "@reserve l:space covers-desktop");
        assert!(out.contains("-file-view files"), "{out}");
        let out = send(&mut desktop, "@reserve l:space ~covers-desktop");
        assert!(out.contains("+file-view files "), "{out}");
        send(&mut desktop, "@reserve l:space covers-desktop");
        let out = send(&mut desktop, "+reserve l:space side=left dock icons=174");
        assert!(out.contains("+file-view files "), "{out}");
        let out = send(&mut desktop, "!change 0 stacks value=true type=bool");
        assert!(out.contains(" stacks=kind"), "{out}");
        let options = "sort=name descending=false icon-size=64 view=grid";
        let out = send(
            &mut desktop,
            &format!("!options 0 files {options} stacks=modified"),
        );
        assert!(out.contains(".set stack-by value=modified"), "{out}");
        assert!(
            !out.contains(".set stacks") && !out.contains(".set sort"),
            "{out}"
        );
        assert!(out.contains(" stacks=modified"), "{out}");
        let out = send(
            &mut desktop,
            &format!("!options 1 files {options} stacks=none"),
        );
        assert!(out.contains(".set stacks value=false"), "{out}");
        assert!(!out.contains(" stacks="), "{out}");
        let out = send(&mut desktop, "!open 0 files path=\"/a b\" from=\"1 2 3 4\"");
        assert!(
            out.contains("?open 0 a:opener paths=\"/a b\" from=\"1 2 3 4\""),
            "{out}"
        );
        let out = send(
            &mut desktop,
            "+window-manager w:m !pointerdown 0 all target=files:v1-p1 seat=c:s",
        );
        assert!(out.contains(".deactivate w:m seat=c:s"), "{out}");
        assert!(out.contains("!ack pointerdown 0 handled=false"), "{out}");
        let out = send(&mut desktop, "!activate 0 do-stack-size seat=c:s");
        assert!(out.contains(".do files name=stack-size seat=c:s"), "{out}");
        let out = send(&mut desktop, "!options 2 files stacks=size");
        assert!(
            out.contains("+menu bar window=all desktop")
                && out.contains("+menu-item do-stack-size label=Size type=radio checked"),
            "{out}"
        );
        let out = send(&mut desktop, "!activate 1 go-0");
        assert!(out.contains("?open 1 a:opener paths="), "{out}");
        let out = send(&mut desktop, "!change 1 icons value=false type=bool");
        assert!(out.contains("-file-view files"), "{out}");
    }
}
