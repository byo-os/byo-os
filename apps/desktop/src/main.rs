//! What is behind all windows: a picture, and the files in the folder `Desktop`.
//!
//! The files are a `file-view` of the files daemon, which does everything that one can do with
//! them.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use byo::protocol::ResponseKind;
use byo::{Command, Prop};
use byo_kit::folders;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::wallpaper::{self, Fit};

/// Behind everything that others have
const ORDER: &str = "-900";

/// The settings in the domain `desktop`, and what they are by default
const SETTINGS: [(&str, &str); 11] = [
    ("wallpaper", ""),
    ("wallpaper-dark", ""),
    ("fit", "cover"),
    ("color", ""),
    ("icons", "true"),
    ("stacks", "false"),
    ("stack-by", "kind"),
    ("icon-size", "64"),
    ("sort", "name"),
    ("descending", "false"),
    ("folder", ""),
];

/// All that a picture depends on
#[derive(Debug, Clone, PartialEq, Default)]
struct Wanted {
    size: (u32, u32),
    path: Option<PathBuf>,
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
    /// The files as they were drawn
    files: Option<Vec<Prop>>,
}

impl Shown {
    /// What color names have
    fn names(&self) -> Prop {
        val("desktop", if self.is_bright { "dark" } else { "light" })
    }
}

struct Desktop {
    out: SharedOut,
    settings: HashMap<&'static str, String>,
    is_light: bool,
    /// Of the screen, in physical pixels
    size: (u32, u32),
    shown: Arc<Mutex<Shown>>,
    /// The space that others need at the edges, by who they are
    reserved: HashMap<String, [f64; 4]>,
    opener: Option<String>,
    requests: u64,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or("/".into(), PathBuf::from)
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
    let found = all.find(|(_, icon)| *icon == "user-desktop");
    found.map_or_else(|| home().join("Desktop"), |(path, _)| path)
}

/// Draw it, and put it in the place of what is there. This can take a while.
fn show(out: &SharedOut, shown: &Mutex<Shown>, wanted: &Wanted) {
    let file = wanted.path.as_ref().and_then(|path| {
        let picture = wallpaper::of_file(path, wanted.size, wanted.fit, wanted.back());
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
    page.patch_with("view", "wall", |page| {
        page.put("view", &format!("wall{}", shown.number), &props);
    });
    if old > 0 {
        page.remove("view", &format!("wall{old}"));
    }
    let names = shown.names();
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

impl Desktop {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["appearance", "reserve", "opener"])?;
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
        let mut page = Page::new(());
        let props = [
            val("class", "absolute inset-0"),
            val("order", ORDER),
            val("events", "resize"),
        ];
        page.put_with("view", "all", &props, |page| {
            page.view("wall", "absolute inset-0 pointer-events-none", |_| ());
        });
        page.send(&out);
        Self {
            out,
            settings: SETTINGS.map(|(k, v)| (k, v.to_owned())).into(),
            is_light: false,
            size: (0, 0),
            shown: Arc::default(),
            reserved: HashMap::new(),
            opener: None,
            requests: 0,
        }
    }

    fn wanted(&self) -> Wanted {
        let set = |name: &str| Some(&*self.settings[name]).filter(|v| !v.is_empty());
        let dark = set("wallpaper-dark").filter(|_| !self.is_light);
        Wanted {
            size: self.size,
            path: dark.or(set("wallpaper")).map(expand),
            fit: Fit::parse(&self.settings["fit"]),
            color: set("color").and_then(wallpaper::parse_color),
            is_light: self.is_light,
        }
    }

    fn draw_wall(&self) {
        let wanted = self.wanted();
        if wanted.size.0 == 0 || wanted.size.1 == 0 {
            return;
        }
        {
            let mut shown = self.shown.lock().expect("nobody panics with it");
            if shown.wanted == wanted {
                return;
            }
            shown.wanted = wanted.clone();
        }
        let (out, shown) = (self.out.clone(), self.shown.clone());
        std::thread::spawn(move || show(&out, &shown, &wanted));
    }

    fn draw_files(&mut self) {
        let mut shown = self.shown.lock().expect("nobody panics with it");
        let mut wanted = None;
        if self.settings["icons"] != "false" {
            let folder = match &*self.settings["folder"] {
                "" => desktop_folder(),
                folder => expand(folder),
            };
            // Panels and the dock have to be out of the way.
            let most = |i: usize| self.reserved.values().map(|r| r[i]).fold(0.0, f64::max);
            let [top, right, bottom, left] = [0, 1, 2, 3].map(|i| most(i) + 4.0);
            let class = format!(
                "absolute left-[{left}px] right-[{right}px] top-[{top}px] bottom-[{bottom}px]"
            );
            let mut props = vec![
                val("path", folder.to_string_lossy()),
                val("view", "grid"),
                val("class", class),
                shown.names(),
                flag("multiple"),
                flag("editable"),
                val("icon-size", &*self.settings["icon-size"]),
                val("sort", &*self.settings["sort"]),
            ];
            flag_if(
                &mut props,
                "descending",
                self.settings["descending"] == "true",
            );
            if self.settings["stacks"] == "true" {
                props.push(val("stacks", &*self.settings["stack-by"]));
            }
            wanted = Some(props);
        }
        if shown.files == wanted {
            return;
        }
        let mut page = Page::new(());
        match &wanted {
            Some(props) => page.patch_with("view", "all", |page| {
                page.put("file-view", "files", props);
            }),
            None => page.remove("file-view", "files"),
        }
        page.send(&self.out);
        shown.files = wanted;
    }

    fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, props } => match &*kind {
                "appearance" => {
                    self.is_light = get(&props, "color-scheme") == Some("light");
                    self.draw_wall();
                }
                "opener" => self.opener = Some(id.to_string()),
                "reserve" => {
                    let sides = ["top", "right", "bottom", "left"];
                    let sides = sides.map(|s| number(&props, s).unwrap_or(0.0));
                    self.reserved.insert(id.to_string(), sides);
                    self.draw_files();
                }
                _ => {}
            },
            Command::Patch { kind, props, id } => match &*kind {
                "appearance" => {
                    if let Some(scheme) = get(&props, "color-scheme") {
                        self.is_light = scheme == "light";
                        self.draw_wall();
                    }
                }
                "reserve" => {
                    if let Some(all) = self.reserved.get_mut(&*id) {
                        for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                            all[i] = number(&props, side).unwrap_or(all[i]);
                        }
                    }
                    self.draw_files();
                }
                _ => {}
            },
            Command::Destroy { kind, id } if kind == "reserve" => {
                self.reserved.remove(&*id);
                self.draw_files();
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { kind, props, .. } if kind == ResponseKind::Other("open".into()) => {
                if has(&props, "error") {
                    self.notify("There is no app that can open this file");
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
            val("app", "Desktop"),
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
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            ("all", "resize") => {
                let scale = number(props, "scale").unwrap_or(1.0);
                let side = |n| (number(props, n).unwrap_or(0.0) * scale).round().max(0.0) as u32;
                self.size = (side("width"), side("height"));
                self.draw_wall();
            }
            ("files", "open") => {
                let path = val("paths", get(props, "path").unwrap_or_default());
                let Some(opener) = self.opener.clone() else {
                    self.notify("Nothing here opens files. Is byo-apps running?");
                    return true;
                };
                let seq = self.requests;
                self.requests += 1;
                self.out
                    .batch(|em| em.request("open", seq, &opener, &[path]));
            }
            ("files", "options") => self.keep_options(props),
            ("note", "close") => self.out.batch(|em| em.destroy("notification", "note")),
            (name, "change") => {
                let Some(value) = self.settings.get_mut(name) else {
                    return false;
                };
                get(props, "value").unwrap_or_default().clone_into(value);
                self.draw_wall();
                self.draw_files();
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
        for command in commands {
            desktop.update(command);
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
        // What threads draw comes later.
        let wait = |part: &str| {
            let (start, mut all) = (Instant::now(), String::new());
            while !all.contains(part) {
                assert!(start.elapsed() < Duration::from_secs(20), "no {part}");
                std::thread::sleep(Duration::from_millis(5));
                all += &take();
            }
            all
        };
        send(&mut desktop, "!resize 0 all width=32 height=18 scale=2");
        let all = wait("+view wall1 ");
        assert!(
            all.contains("s=64,v=36"),
            "as many pixels as the screen has"
        );
        assert!(all.contains("background-image=$img(1)"));
        send(&mut desktop, "+appearance s:look color-scheme=light");
        let all = wait("a=d,d=I,i=1");
        assert!(all.contains("-view wall1"));
        send(&mut desktop, "!change 0 color value='#ff0000'");
        assert!(wait("+view wall3").contains("background-color=\"#ff0000\""));

        let out = send(
            &mut desktop,
            "+reserve l:space bottom=76 dock +opener a:opener",
        );
        assert!(
            out.contains("+file-view files ") && out.contains("bottom-[80px]"),
            "{out}"
        );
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
        let out = send(&mut desktop, "!open 0 files path=\"/a b\"");
        assert!(out.contains("?open 0 a:opener paths=\"/a b\""), "{out}");
        let out = send(&mut desktop, "!change 1 icons value=false type=bool");
        assert!(out.contains("-file-view files"), "{out}");
    }
}
