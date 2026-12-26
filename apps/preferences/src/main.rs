//! A window for the settings that `byo-settings` keeps, and one about this computer.

mod about;
mod hardware;
mod typing;

use std::collections::BTreeSet;
use std::io;

use byo::{Command, Prop};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has};

use hardware::Hardware;
use typing::Typing;

/// Close to those of others, so that apps that only know a few find the right one
/// The first isn't a color: things keep their own.
const ACCENTS: [(&str, &str); 9] = [
    ("multicolor", "Multicolor"),
    ("#3b82f6", "Blue"),
    ("#8b5cf6", "Purple"),
    ("#ec4899", "Pink"),
    ("#ef4444", "Red"),
    ("#f97316", "Orange"),
    ("#eab308", "Yellow"),
    ("#22c55e", "Green"),
    ("#71717a", "Gray"),
];

/// How large text can be
/// Sizes of the mouse pointer, and colors that it can have
const POINTER_SIZES: (f64, f64) = (1.0, 4.0);
const POINTER_COLORS: [(&str, &str); 6] = [
    ("", "Black"),
    ("#ffffff", "White"),
    ("#ef4444", "Red"),
    ("#f59e0b", "Orange"),
    ("#22c55e", "Green"),
    ("#3b82f6", "Blue"),
];

const SCALES: (f64, f64) = (0.8, 1.6);

/// A circle with a quarter in each of several colors
fn multicolor(id: &str, page: &mut Page) {
    // A corner can't be rounder than half of a view, so each is a whole circle that is cut.
    const QUARTERS: [(&str, &str); 4] = [
        ("left-0 top-0", "bg-pink-500"),
        ("right-0 top-0", "bg-yellow-400"),
        ("left-0 bottom-0", "bg-blue-500"),
        ("right-0 bottom-0", "bg-green-500"),
    ];
    page.view(id, "relative w-full h-full pointer-events-none", |page| {
        for (i, (place, color)) in QUARTERS.into_iter().enumerate() {
            let class = format!("absolute w-2 h-2 overflow-clip pointer-events-none {place}");
            page.view(&format!("{id}{i}"), &class, |page| {
                let class =
                    format!("absolute w-4 h-4 rounded-full pointer-events-none {place} {color}");
                page.view(&format!("{id}{i}-c"), &class, |_| {});
            });
        }
    });
}

/// Domains, keys, and what they are by default
const SETTINGS: [(&str, &str, &str); 8] = [
    ("desktop", "wallpaper", ""),
    ("desktop", "fit", "cover"),
    ("desktop", "icons", "true"),
    ("desktop", "stacks", "false"),
    ("text", "spelling", "auto"),
    ("files", "open-archives", "extract"),
    ("lock", "after", "10"),
    ("lock", "sleep", "true"),
];

const PICTURES: &str = "Pictures:*.png *.jpg *.jpeg *.webp *.bmp *.gif *.tiff";

const APP: &str = "org.byo.Preferences";

struct App {
    out: SharedOut,
    look: Vec<Prop>,
    look_id: Option<String>,
    keys: Vec<Prop>,
    keys_id: Option<String>,
    /// Which side the buttons of windows are at, and when they have a bar at the bottom
    buttons: String,
    handle: String,
    /// In the order of [`SETTINGS`]
    desktop: [String; SETTINGS.len()],
    logo: Option<Image>,
    /// What is open: `settings` and `about`
    windows: BTreeSet<&'static str>,
    themes: Vec<(String, String)>,
    hardware: Hardware,
    typing: Typing,
    /// Which of [`PAGES`] is shown, and whether that is all there is space for
    page: &'static str,
    is_in_page: bool,
    parts: Parts,
    side: Parts,
}

/// Those that someone can choose: their folder, and what they are called
fn icon_themes() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for folder in byo_kit::types::data_folders() {
        let entries = std::fs::read_dir(folder.join("icons"));
        for entry in entries.into_iter().flatten().flatten() {
            let Ok(index) = std::fs::read_to_string(entry.path().join("index.theme")) else {
                continue;
            };
            let value = |name: &str| {
                let mut lines = index.lines().filter_map(|l| l.split_once('='));
                lines.find(|(n, _)| *n == name).map(|(_, v)| v.trim())
            };
            // Some only have cursors.
            let has_icons = value("Directories").is_some_and(|d| !d.is_empty());
            if value("Hidden") == Some("true") || !has_icons {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let name = value("Name").unwrap_or(&id).to_owned();
            if id != "hicolor" && !found.iter().any(|(i, _)| *i == id) {
                found.push((id, name));
            }
        }
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

/// The pages: their name, title and picture
const PAGES: [(&str, &str, &str); 7] = [
    (
        "looks",
        "Appearance",
        "sf:paintbrush.fill fd:preferences-desktop-theme",
    ),
    (
        "desktop",
        "Desktop",
        "sf:display fd:preferences-desktop-wallpaper",
    ),
    ("keys", "Keyboard", "sf:keyboard.fill fd:input-keyboard"),
    ("network", "Network", "sf:wifi fd:network-wireless"),
    ("bluetooth", "Bluetooth", "sf:wave.3.right fd:bluetooth"),
    (
        "sound",
        "Sound",
        "sf:speaker.wave.2.fill fd:audio-volume-high",
    ),
    ("power", "Power", "sf:battery.100 fd:battery"),
];

/// A card with a title
fn card(id: &str, title: &str, page: &mut Page, rows: impl FnOnce(&mut Page)) {
    page.text(&format!("{id}-t"), title, "text-sm font-semibold text-fg");
    let class =
        "w-full shrink-0 flex flex-col rounded-xl bg-raised border border-line px-4 py-1 mb-3";
    page.view(id, class, rows);
}

/// What it is about, and what changes it
fn row(id: &str, label: &str, note: &str, page: &mut Page, control: impl FnOnce(&mut Page)) {
    let class = "w-full flex flex-row items-center gap-4 py-2 min-h-[48px]";
    page.view(&format!("{id}-row"), class, |page| {
        page.view(
            &format!("{id}-what"),
            "flex-1 min-w-0 flex flex-col",
            |page| {
                page.text(&format!("{id}-label"), label, "text-sm text-fg");
                if !note.is_empty() {
                    page.text(&format!("{id}-note"), note, "text-xs text-fg-muted");
                }
            },
        );
        control(page);
    });
}

fn line(id: &str, page: &mut Page) {
    page.view(id, "w-full h-px bg-line", |_| ());
}

/// A small window with the colors of a scheme
fn preview(scheme: &str, label: &str, is_chosen: bool, page: &mut Page) {
    let (back, window, bar, text) = match scheme {
        "dark" => ("bg-slate-800", "bg-zinc-900", "bg-zinc-700", "bg-zinc-500"),
        _ => ("bg-sky-200", "bg-zinc-50", "bg-zinc-200", "bg-zinc-400"),
    };
    let ring = if is_chosen {
        "border-accent"
    } else {
        "border-line"
    };
    let part = |name: &str| format!("{scheme}-{name}");
    page.press(
        &format!("scheme-{scheme}"),
        "flex flex-col items-center gap-1",
        |page| {
            let class =
                format!("w-[96px] h-[60px] rounded-lg border-2 {ring} {back} p-2 overflow-clip");
            page.view(&part("back"), &class, |page| {
                let class = format!("w-full h-full rounded {window} flex flex-col overflow-clip");
                page.view(&part("window"), &class, |page| {
                    page.view(&part("bar"), &format!("w-full h-2 {bar}"), |_| ());
                    page.view(&part("a"), &format!("w-10 h-1 m-1 rounded {text}"), |_| ());
                    page.view(&part("b"), "w-6 h-2 mx-1 rounded bg-accent", |_| ());
                });
            });
            page.text(&part("label"), label, "text-xs text-fg-muted");
        },
    );
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["appearance", "key-bindings"])?;
            em.observe_many(&hardware::KINDS)?;
            for (name, default) in [("buttons", "left"), ("handle", "auto")] {
                let props = [
                    val("domain", "windows"),
                    val("key", name),
                    val("default", default),
                ];
                em.upsert("setting", name, &props)?;
            }
            for (domain, name, default) in SETTINGS {
                let props = [
                    val("domain", domain),
                    val("key", name),
                    val("default", default),
                ];
                em.upsert("setting", &format!("desktop-{name}"), &props)?;
            }
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let typing = Typing::default();
        typing.start(&out);
        Self {
            out,
            look: Vec::new(),
            look_id: None,
            keys: Vec::new(),
            keys_id: None,
            buttons: "left".into(),
            handle: "auto".into(),
            desktop: SETTINGS.map(|(_, _, default)| default.to_owned()),
            logo: None,
            windows: BTreeSet::new(),
            themes: icon_themes(),
            hardware: Hardware::default(),
            typing,
            page: PAGES[0].0,
            is_in_page: false,
            parts: Parts::default(),
            side: Parts::default(),
        }
    }

    /// Open a window, or show it if it is there.
    fn open(&mut self, name: &'static str, seat: Option<&str>) {
        if !self.windows.insert(name) {
            let seat: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
            return self.out.batch(|em| em.message("activate", name, &seat));
        }
        let (title, width, height) = match name {
            "about" => ("About This Computer", 380, 340),
            _ => ("Settings", 780, 580),
        };
        let mut window = vec![
            val("title", title),
            val("app-id", APP),
            val("width", width.to_string()),
            val("height", height.to_string()),
        ];
        if name == "about" {
            window.push(flag("fixed"));
            self.logo = self.logo.take().or_else(|| about::logo(&self.out));
        } else {
            window.extend([val("min-width", "340"), val("min-height", "300")]);
        }
        let mut page = Page::new(());
        page.put_with("app-window", name, &window, |page| match name {
            "about" => about::draw(self.logo.as_ref(), page),
            _ => {
                let class = "w-full h-full bg-surface rounded-b-concentric overflow-clip";
                let keys = [
                    val("class", class),
                    val("events", "keydown"),
                    flag("focusable"),
                    flag("autofocus"),
                ];
                page.put_with("view", "body", &keys, |page| {
                    let nav = [
                        val("title", PAGES[0].1),
                        val("showing", "sidebar"),
                        val("sidebar-width", "200"),
                        val("class", "w-full h-full"),
                    ];
                    page.put_with("navigation-view", "nav", &nav, |page| {
                        page.slot("sidebar", |page| {
                            page.view("side", "w-full h-full flex flex-col gap-0.5 p-2", |_| ());
                        });
                        let class = "w-full h-full flex flex-col p-5 overflow-y-scroll";
                        page.view("content", class, |_| ());
                    });
                });
            }
        });
        page.send(&self.out);
        self.parts.clear();
        self.side.clear();
        self.draw();
    }

    fn draw(&mut self) {
        if !self.windows.contains("settings") {
            return;
        }
        let pages = PAGES.iter().filter(|(name, ..)| self.hardware.has(name));
        let pages: Vec<_> = pages.collect();
        if !pages.iter().any(|(name, ..)| *name == self.page) {
            self.page = PAGES[0].0;
        }
        let side = pages.iter().map(|(name, title, icon)| {
            let is_chosen = *name == self.page;
            Part::new("view", format!("go-{name}"), |id, page| {
                let back = match is_chosen {
                    true => "@xl:bg-control",
                    false => "",
                };
                let class = format!(
                    "w-full shrink-0 flex flex-row items-center gap-2.5 px-2 h-9 rounded-lg {back}"
                );
                page.press(id, &class, |page| {
                    let props = [val("name", *icon), val("size", "22")];
                    page.put("icon", &format!("{id}-i"), &props);
                    page.text(&format!("{id}-t"), title, "text-sm text-fg");
                });
            })
        });
        let side: Vec<_> = side.collect();
        let shown = Part::new("view", format!("page-{}", self.page), |id, page| {
            page.view(id, "w-full shrink-0 flex flex-col gap-2", |page| {
                self.draw_page(page);
            });
        });
        let title = pages.iter().find(|(name, ..)| *name == self.page);
        let mut page = Page::new(());
        let nav = [
            val("title", title.map_or("", |(_, title, _)| title)),
            val(
                "showing",
                if self.is_in_page {
                    "content"
                } else {
                    "sidebar"
                },
            ),
        ];
        page.patch("navigation-view", "nav", &nav);
        self.side.update("side", side, &mut page);
        self.parts.update("content", vec![shown], &mut page);
        if let Some((field, seat)) = self.hardware.focus.take() {
            page.focus(&field, &seat);
        }
        page.send(&self.out);
    }

    fn draw_page(&self, page: &mut Page) {
        if self.look_id.is_none() && matches!(self.page, "looks" | "desktop" | "keys") {
            let text = "Nothing here keeps settings. Is byo-settings running?";
            return page.text("nobody", text, "text-sm text-fg-muted");
        }
        match self.page {
            "looks" => {
                self.draw_looks(page);
                self.draw_pointer(page);
            }
            "desktop" => {
                self.draw_desktop(page);
                self.draw_lock(page);
            }
            "keys" => self.draw_keys(page),
            name => self.hardware.draw(name, page),
        }
    }

    fn draw_looks(&self, page: &mut Page) {
        let look = |name| get(&self.look, name).unwrap_or_default();
        card("looks", "Appearance", page, |page| {
            row("scheme", "Colors", "", page, |page| {
                let is_light = look("color-scheme") == "light";
                page.view("schemes", "flex flex-row gap-3 pt-1", |page| {
                    preview("light", "Light", is_light, page);
                    preview("dark", "Dark", !is_light, page);
                });
            });
            line("looks-1", page);
            let accent = look("accent");
            let name = ACCENTS.iter().find(|(a, _)| *a == accent);
            let name = name.map_or(accent, |(_, name)| name);
            row("accent", "Accent color", name, page, |page| {
                page.view("accents", "flex flex-row gap-2", |page| {
                    for (i, (color, _)) in ACCENTS.iter().enumerate() {
                        let ring = match *color == accent {
                            true => "border-fg",
                            false => "border-transparent",
                        };
                        let class = format!("w-6 h-6 p-[2px] rounded-full border-2 {ring}");
                        page.press(&format!("accent-{i}"), &class, |page| {
                            let id = format!("accent-{i}-c");
                            if *color == "multicolor" {
                                return multicolor(&id, page);
                            }
                            let props = [
                                val("class", "w-full h-full rounded-full"),
                                val("background-color", *color),
                            ];
                            page.put("view", &id, &props);
                        });
                    }
                });
            });
            if !self.themes.is_empty() {
                line("looks-2", page);
                let options = self.themes.iter().map(|(id, name)| format!("{id}={name}"));
                let options: Vec<_> = options.collect();
                row(
                    "icons",
                    "Icons",
                    "Apps show them when they start again",
                    page,
                    |page| {
                        let props = [
                            val("options", options.join("\n")),
                            val("value", look("icon-theme")),
                            val("class", "w-[180px]"),
                            val("events", "change"),
                        ];
                        page.put("select", "icon-theme", &props);
                    },
                );
            }
        });
        card("reading", "Reading", page, |page| {
            let scale: f64 = look("text-scale").parse().unwrap_or(1.0);
            let percent = format!("{:.0} %", scale * 100.0);
            row("scale", "Text size", &percent, page, |page| {
                let props = [
                    val("min", SCALES.0.to_string()),
                    val("max", SCALES.1.to_string()),
                    val("step", "0.1"),
                    val("value", scale.to_string()),
                    val("events", "input,change"),
                    flag("plain"),
                ];
                page.view("scale-box", "w-[180px] shrink-0 flex flex-col", |page| {
                    page.put("slider", "text-scale", &props);
                });
            });
            line("reading-1", page);
            let boxes = [
                ("contrast", "More contrast", look("contrast") == "high"),
                (
                    "reduced-motion",
                    "Less motion",
                    has(&self.look, "reduced-motion"),
                ),
            ];
            for (i, (id, label, is_on)) in boxes.into_iter().enumerate() {
                if i > 0 {
                    line("reading-2", page);
                }
                row(&format!("{id}-r"), label, "", page, |page| {
                    let is_on = val("checked", is_on.to_string());
                    page.put("checkbox", id, &[is_on, val("events", "change")]);
                });
            }
        });
    }

    fn draw_pointer(&self, page: &mut Page) {
        let look = |key| get(&self.look, key).unwrap_or_default();
        card("pointer", "Pointer", page, |page| {
            let size: f64 = look("pointer-size").parse().unwrap_or(1.0);
            let percent = format!("{:.0} %", size * 100.0);
            row("pointer-size", "Size", &percent, page, |page| {
                let props = [
                    val("min", POINTER_SIZES.0.to_string()),
                    val("max", POINTER_SIZES.1.to_string()),
                    val("step", "0.25"),
                    val("value", size.to_string()),
                    val("events", "input,change"),
                    flag("plain"),
                ];
                page.view("pointer-box", "w-[180px] shrink-0 flex flex-col", |page| {
                    page.put("slider", "pointer-size", &props);
                });
            });
            line("pointer-1", page);
            row("pointer-color-r", "Color", "", page, |page| {
                let chosen = look("pointer-color");
                let chosen = POINTER_COLORS.iter().position(|(c, _)| *c == chosen);
                page.view("pointer-colors", "flex flex-row gap-2", |page| {
                    for (i, (color, name)) in POINTER_COLORS.iter().enumerate() {
                        let fill = if color.is_empty() { "#18181b" } else { color };
                        let ring = match chosen.unwrap_or_default() == i {
                            true => "border-2 border-accent",
                            false => "border border-line-strong",
                        };
                        let props = [
                            val(
                                "class",
                                format!("w-6 h-6 rounded-full shrink-0 bg-[{fill}] {ring}"),
                            ),
                            val("events", "pointerdown"),
                            val("aria-label", *name),
                        ];
                        page.put("view", &format!("pointer-color-{i}"), &props);
                    }
                });
            });
            line("pointer-2", page);
            let note = "It gets larger if you move it back and forth quickly";
            row("pointer-shake-r", "Shake to find", note, page, |page| {
                let is_on = look("pointer-shake") != "off";
                let props = [val("checked", is_on.to_string()), val("events", "change")];
                page.put("switch", "pointer-shake", &props);
            });
        });
    }

    fn draw_desktop(&self, page: &mut Page) {
        card("back", "Desktop", page, |page| {
            let [wallpaper, fit, icons, stacks, ..] = &self.desktop;
            let name = wallpaper.rsplit('/').next().unwrap_or_default();
            let note = if name.is_empty() { "Bubbles" } else { name };
            row("wall", "Wallpaper", note, page, |page| {
                let buttons = [("wall-own", "Bubbles"), ("wall-choose", "Choose…")];
                let shown = usize::from(name.is_empty());
                for (id, label) in &buttons[shown..] {
                    page.put("button", id, &[val("label", *label), val("size", "sm")]);
                }
            });
            line("back-1", page);
            row("fit", "Size of the picture", "", page, |page| {
                let options = "cover=Fill the screen\ncontain=Show all of it\n\
                                   center=In the middle\ntile=Next to each other";
                let props = [
                    val("options", options),
                    val("value", fit.as_str()),
                    val("class", "w-[180px]"),
                    val("events", "change"),
                ];
                page.put("select", "wall-fit", &props);
            });
            let boxes = [
                ("files-icons", "Files on the desktop", icons),
                ("files-stacks", "Files of a kind in stacks", stacks),
            ];
            for (i, (id, label, value)) in boxes.into_iter().enumerate() {
                line(&format!("back-{}", i + 2), page);
                row(&format!("{id}-r"), label, "", page, |page| {
                    let props = [val("checked", value.as_str()), val("events", "change")];
                    page.put("checkbox", id, &props);
                });
            }
            line("back-4", page);
            row("archives-r", "Opening an archive", "", page, |page| {
                let props = [
                    val("options", "extract=Extracts it\nbrowse=Shows what is in it"),
                    val("value", self.desktop[5].as_str()),
                    val("class", "w-[180px]"),
                    val("events", "change"),
                ];
                page.put("select", "files-archives", &props);
            });
        });
        card("frames", "Windows", page, |page| {
            let choices = [
                (
                    "window-buttons",
                    "Buttons",
                    "left=Left\nright=Right",
                    &self.buttons,
                ),
                (
                    "window-handle",
                    "Bar at the bottom",
                    "auto=With touch\nalways=Always\nnever=Never",
                    &self.handle,
                ),
            ];
            for (i, (id, label, options, value)) in choices.into_iter().enumerate() {
                if i > 0 {
                    line("frames-1", page);
                }
                row(&format!("{id}-r"), label, "", page, |page| {
                    let props = [
                        val("options", options),
                        val("value", value.as_str()),
                        val("class", "w-[180px]"),
                        val("events", "change"),
                    ];
                    page.put("select", id, &props);
                });
            }
        });
    }

    fn draw_lock(&self, page: &mut Page) {
        card("locking", "Lock screen", page, |page| {
            let [.., after, sleep] = &self.desktop;
            row(
                "lock-after-r",
                "Lock it by itself",
                "If nobody uses the computer",
                page,
                |page| {
                    let options = "1=After 1 minute\n5=After 5 minutes\n10=After 10 minutes\n\
                               30=After 30 minutes\n60=After an hour\n0=Never";
                    let props = [
                        val("options", options),
                        val("value", after.as_str()),
                        val("class", "w-[180px]"),
                        val("events", "change"),
                    ];
                    page.put("select", "lock-after", &props);
                },
            );
            line("locking-1", page);
            row(
                "lock-sleep-r",
                "Lock it before sleeping",
                "",
                page,
                |page| {
                    let is_on = val("checked", (sleep != "false").to_string());
                    page.put("switch", "lock-sleep", &[is_on, val("events", "change")]);
                },
            );
        });
    }

    fn draw_keys(&self, page: &mut Page) {
        card("typing", "Keyboard", page, |page| {
            let style = get(&self.keys, "style").unwrap_or("pc");
            let note = match style {
                "mac" => "⌘C copies, ⌘Q quits and ⌘Tab switches",
                _ => "Ctrl+C copies, Alt+F4 quits and Alt+Tab switches",
            };
            row("keys", "Shortcuts", note, page, |page| {
                let props = [
                    val("options", "mac=As on a Mac\npc=As on a PC"),
                    val("value", style),
                    val("class", "w-[180px]"),
                    val("events", "change"),
                ];
                page.put("select", "key-style", &props);
            });
            line("typing-1", page);
            let habit = get(&self.keys, "text-editing").unwrap_or("standard");
            let note = match habit {
                "emacs" => "⌃K kills, ⌃Y yanks and ⌃Space sets the mark",
                "vim" => "Modes and motions, in fields with several lines",
                _ => "",
            };
            row("text-editing-r", "Editing text", note, page, |page| {
                let props = [
                    val("options", "standard=Standard\nemacs=Emacs\nvim=Vim"),
                    val("value", habit),
                    val("class", "w-[180px]"),
                    val("events", "change"),
                ];
                page.put("select", "text-editing", &props);
            });
            line("typing-2", page);
            let note = "Words that aren't in a dictionary are underlined";
            row("spelling-r", "Check spelling", note, page, |page| {
                let is_on = val("checked", (self.desktop[4] != "off").to_string());
                page.put("switch", "spelling", &[is_on, val("events", "change")]);
            });
        });
        self.typing.draw(page);
    }

    fn go(&mut self, name: &str) {
        if let Some((name, ..)) = PAGES.iter().find(|(n, ..)| *n == name) {
            self.page = name;
            self.is_in_page = true;
            self.hardware.enter(name, &self.out);
            self.draw();
        }
    }

    /// The next page, or the one before
    fn go_by(&mut self, step: isize) {
        let pages = PAGES.iter().map(|(name, ..)| *name);
        let pages: Vec<_> = pages.filter(|name| self.hardware.has(name)).collect();
        let at = pages
            .iter()
            .position(|name| *name == self.page)
            .unwrap_or(0);
        let at = at.saturating_add_signed(step).min(pages.len() - 1);
        self.go(pages[at]);
    }

    /// Another of our apps. It is an `application` object of `byo-apps`.
    fn launch(&mut self, app: &str, seat: Option<&str>) {
        let props: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
        let target = format!("apps:byo-{app}");
        self.hardware.launch(target, &props, &self.out);
    }

    /// Change one of [`SETTINGS`]. Nobody tells us about that again.
    fn set_desktop(&mut self, name: &str, value: &str) {
        if let Some(i) = SETTINGS.iter().position(|(_, n, _)| *n == name) {
            value.clone_into(&mut self.desktop[i]);
            let id = Some(format!("desktop-{name}"));
            self.set(&id, val("value", value));
            self.draw();
        }
    }

    fn set(&self, object: &Option<String>, prop: Prop) {
        if let Some(id) = object {
            self.out.batch(|em| em.message("set", id, &[prop]));
        }
    }

    /// Returns whether to go on.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let value = get(props, "value").unwrap_or_default();
        let is_checked = get(props, "checked") == Some("true");
        let closes = matches!(get(props, "key"), Some("w"))
            && (has(props, "mod-meta") || has(props, "mod-ctrl"));
        if self.hardware.event(kind, id, props, &self.out)
            || self.typing.event(kind, id, props, &self.out)
        {
            self.draw();
            return true;
        }
        match (kind, id) {
            ("pointerdown", id) if id.starts_with("go-") => self.go(&id["go-".len()..]),
            ("keydown", "body") if matches!(get(props, "key"), Some("ArrowDown")) => self.go_by(1),
            ("keydown", "body") if matches!(get(props, "key"), Some("ArrowUp")) => self.go_by(-1),
            ("back", "nav") => {
                self.is_in_page = false;
                self.draw();
            }
            ("quit", "main") => return false,
            ("configure", "settings") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    let mut page = Page::new(());
                    page.patch("app-window", id, &size);
                    page.send(&self.out);
                }
            }
            ("activate", "main") => self.open("settings", get(props, "seat")),
            ("action", "main") if get(props, "name") == Some("about") => {
                self.open("about", get(props, "seat"));
            }
            ("action", "main") if get(props, "name") == Some("config") => {
                self.launch("config-editor", get(props, "seat"));
            }
            ("activate", window @ ("settings" | "about")) => {
                let body = if window == "about" {
                    "about-body"
                } else {
                    "body"
                };
                let mut page = Page::new(());
                page.focus(body, get(props, "seat").unwrap_or_default());
                page.send(&self.out);
            }
            ("press", "about-more") => self.launch("device-info", get(props, "seat")),
            ("press", "wall-own") => self.set_desktop("wallpaper", ""),
            ("press", "wall-choose") => {
                let props = [
                    val("mode", "open"),
                    val("title", "Choose a wallpaper"),
                    val("parent", "settings"),
                    val("filters", PICTURES),
                ];
                self.out
                    .batch(|em| em.upsert("file-dialog", "wall-file", &props));
            }
            ("select", "wall-file") => {
                self.out.batch(|em| em.destroy("file-dialog", "wall-file"));
                let path = get(props, "paths").unwrap_or_default().to_owned();
                self.set_desktop("wallpaper", &path);
            }
            ("close", "wall-file") => self.out.batch(|em| em.destroy("file-dialog", "wall-file")),
            ("change", "wall-fit") => self.set_desktop("fit", value),
            ("change", "files-archives") => self.set_desktop("open-archives", value),
            ("change", "files-icons") => self.set_desktop("icons", &is_checked.to_string()),
            ("change", "lock-after") => self.set_desktop("after", value),
            ("change", "lock-sleep") => self.set_desktop("sleep", &is_checked.to_string()),
            ("change", "files-stacks") => self.set_desktop("stacks", &is_checked.to_string()),
            // From elsewhere
            ("change", id) if id.starts_with("desktop-") => {
                let name = id.trim_start_matches("desktop-");
                if let Some(i) = SETTINGS.iter().position(|(_, n, _)| *n == name) {
                    value.clone_into(&mut self.desktop[i]);
                    self.draw();
                }
            }
            ("close", window) => return self.close(window),
            ("keydown", "body") if closes => return self.close("settings"),
            ("keydown", "about-body") if closes => return self.close("about"),
            ("pointerdown", id) => {
                if let Some(scheme) = id.strip_prefix("scheme-") {
                    self.set(&self.look_id, val("color-scheme", scheme));
                } else if let Some(i) = id.strip_prefix("pointer-color-")
                    && let Some((color, _)) =
                        i.parse().ok().and_then(|i: usize| POINTER_COLORS.get(i))
                {
                    let prop = match color.is_empty() {
                        true => Prop::remove("pointer-color"),
                        false => val("pointer-color", *color),
                    };
                    self.set(&self.look_id, prop);
                } else if let Some(i) = id.strip_prefix("accent-").and_then(|i| i.parse().ok())
                    && let Some((color, _)) = ACCENTS.get::<usize>(i)
                {
                    self.set(&self.look_id, val("accent", *color));
                }
            }
            ("input", "pointer-size") => {
                let percent = value.parse::<f64>().unwrap_or(1.0) * 100.0;
                let percent = format!("{percent:.0} %");
                self.out.batch(|em| {
                    em.patch("slider", "pointer-size", &[val("value", value)])?;
                    em.patch("text", "pointer-size-note", &[val("content", percent)])
                });
                self.set(&self.look_id, val("pointer-size", value));
            }
            ("change", "pointer-size") => self.set(&self.look_id, val("pointer-size", value)),
            ("change", "pointer-shake") => {
                let value = if is_checked { "on" } else { "off" };
                self.set(&self.look_id, val("pointer-shake", value));
            }
            ("input", "text-scale") => {
                // Everything moves if it changes, so that has to wait until it is let go.
                let percent = value.parse::<f64>().unwrap_or(1.0) * 100.0;
                self.out.batch(|em| {
                    em.patch("slider", "text-scale", &[val("value", value)])?;
                    let percent = format!("{percent:.0} %");
                    em.patch("text", "scale-note", &[val("content", percent)])
                });
            }
            ("change", "text-scale") => {
                let value = value.parse::<f64>().unwrap_or(1.0);
                let value = (value * 10.0).round() / 10.0;
                self.set(&self.look_id, val("text-scale", value.to_string()));
            }
            ("change", "icon-theme") => self.set(&self.look_id, val("icon-theme", value)),
            ("change", "window-buttons" | "window-handle") => {
                let (own, name) = match id {
                    "window-buttons" => (&mut self.buttons, "buttons"),
                    _ => (&mut self.handle, "handle"),
                };
                value.clone_into(own);
                let new = [val("value", value)];
                self.out.batch(|em| em.message("set", name, &new));
                // The control shows what we say, and nobody tells us about our own change.
                self.draw();
            }
            // From elsewhere
            ("change", "buttons" | "handle") => {
                let own = match id {
                    "buttons" => &mut self.buttons,
                    _ => &mut self.handle,
                };
                value.clone_into(own);
                self.draw();
            }
            ("change", "key-style") => self.set(&self.keys_id, val("style", value)),
            ("change", "spelling") => {
                self.set_desktop("spelling", if is_checked { "auto" } else { "off" });
            }
            ("change", "text-editing") => self.set(&self.keys_id, val("text-editing", value)),
            ("change", "contrast") => {
                let new = match is_checked {
                    true => val("contrast", "high"),
                    false => Prop::remove("contrast"),
                };
                self.set(&self.look_id, new);
            }
            ("change", "reduced-motion") => {
                let new = match is_checked {
                    true => flag("reduced-motion"),
                    false => Prop::remove("reduced-motion"),
                };
                self.set(&self.look_id, new);
            }
            _ => {}
        }
        true
    }

    fn close(&mut self, window: &str) -> bool {
        self.windows.retain(|w| *w != window);
        self.out.batch(|em| em.destroy("app-window", window));
        !self.windows.is_empty()
    }

    /// Returns whether to go on.
    fn update(&mut self, commands: Vec<Command>) -> bool {
        let mut has_changed = false;
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &[]));
                    if !self.event(kind.as_str(), &id, &props) {
                        return false;
                    }
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if hardware::KINDS.contains(&kind.as_ref()) =>
                {
                    self.hardware.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if kind == "input-methods" =>
                {
                    self.typing.update(command);
                    has_changed = true;
                }
                Command::Response { seq, props, .. } => {
                    self.hardware.answer(seq, &props);
                    has_changed = true;
                }
                Command::Upsert { kind, id, props } => {
                    let (own, own_id) = match kind.as_ref() {
                        "appearance" => (&mut self.look, &mut self.look_id),
                        "key-bindings" => (&mut self.keys, &mut self.keys_id),
                        _ => continue,
                    };
                    *own = props;
                    *own_id = Some(id.to_string());
                    has_changed = true;
                }
                Command::Patch { kind, props, .. } => {
                    let own = match kind.as_ref() {
                        "appearance" => &mut self.look,
                        "key-bindings" => &mut self.keys,
                        _ => continue,
                    };
                    for prop in props {
                        own.retain(|p| p.key() != prop.key());
                        if !matches!(prop, Prop::Remove { .. }) {
                            own.push(prop);
                        }
                    }
                    has_changed = true;
                }
                _ => {}
            }
        }
        if has_changed {
            self.draw();
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut app = App::new(SharedOut::new(io::stdout()));
    match std::env::args().nth(1).as_deref() {
        Some("about") => app.open("about", None),
        _ => app.open("settings", None),
    }
    byo_kit::input::read(|commands| {
        if !app.update(commands) {
            std::process::exit(0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn settings() {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open("settings", None);
        let mut send = |text: &str| {
            let goes_on = app.update(parse(text).unwrap());
            (take(), goes_on)
        };
        let (out, _) = send(
            "+appearance s:look color-scheme=dark accent='#ef4444' text-scale=1 reduced-motion
             +key-bindings s:keys style=mac",
        );
        assert!(out.contains("content=Red"), "{out}");
        assert!(
            out.contains("+checkbox reduced-motion checked=true"),
            "{out}"
        );
        let (out, _) =
            send("!pointerdown 0 scheme-light !pointerdown 1 accent-1 !pointerdown 2 accent-0");
        assert!(out.contains(".set s:look color-scheme=light"), "{out}");
        assert!(out.contains(".set s:look accent=\"#3b82f6\""), "{out}");
        assert!(out.contains(".set s:look accent=multicolor"), "{out}");
        let (out, _) = send("!change 0 reduced-motion checked=false !change 1 key-style value=pc");
        assert!(out.contains(".set s:look ~reduced-motion"), "{out}");
        assert!(out.contains(".set s:keys style=pc"), "{out}");
        let (out, _) = send("!input 0 text-scale value=1.3 !change 2 text-scale value=1.3");
        assert!(out.contains("130 %"), "{out}");
        assert!(out.contains(".set s:look text-scale=1.3"), "{out}");
        let (out, _) = send(
            "!change 1 pointer-shake checked=false !pointerdown 4 pointer-color-2 !pointerdown 5 pointer-color-0",
        );
        assert!(out.contains(".set s:look pointer-shake=off"), "{out}");
        assert!(
            out.contains(".set s:look pointer-color=\"#ef4444\""),
            "{out}"
        );
        assert!(out.contains(".set s:look ~pointer-color"), "{out}");
        let (out, _) = send("!pointerdown 3 go-desktop");
        assert!(
            out.contains("-view page-looks") && out.contains("showing=content"),
            "{out}"
        );
        let (out, _) = send("!press 0 wall-choose");
        assert!(out.contains("+file-dialog wall-file mode=open"), "{out}");
        let (out, _) = send("!select 0 wall-file paths=\"/a/b c.png\"");
        assert!(
            out.contains(".set desktop-wallpaper value=\"/a/b c.png\""),
            "{out}"
        );
        assert!(out.contains("content=\"b c.png\""), "{out}");
        let (out, _) = send("!change 3 files-stacks checked=true");
        assert!(out.contains(".set desktop-stacks value=true"), "{out}");
        let (out, _) = send("!change 4 window-buttons value=right");
        assert!(out.contains(".set buttons value=right"), "{out}");
        assert!(
            out.contains("+select window-buttons") && out.contains("value=right class="),
            "{out}"
        );
        // One of us has all windows, and ends with the last.
        assert!(
            send("!action 0 main name=about")
                .0
                .contains("+app-window about")
        );
        let (out, _) = send("!activate 0 main seat=c:s");
        assert!(out.contains(".activate settings seat=c:s"), "{out}");
        let (out, _) = send("!activate 1 settings seat=c:s");
        assert!(out.contains(".focus body seat=c:s"), "{out}");
        assert!(send("!keydown 9 about-body key=w mod-meta").1);
        assert!(!send("!close 0 settings").1);
    }

    #[test]
    fn languages() {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open("settings", None);
        let mut send = |text: &str| {
            app.update(parse(text).unwrap());
            take()
        };
        send(
            "+appearance s:look color-scheme=dark +key-bindings s:keys style=mac
             !pointerdown 0 go-keys",
        );
        let out = send(
            "+input-methods i:all available=\"abc=ABC\\njapanese=Japanese\\nkorean=Korean\" missing=Japanese",
        );
        assert!(out.contains("+button source-remove-abc"), "{out}");
        assert!(out.contains("japanese=Japanese\\nkorean=Korean"), "{out}");
        assert!(!out.contains("typing-predictions"), "{out}");
        let out = send("!change 0 source-add value=japanese");
        assert!(
            out.contains(".set input-sources value=\"abc\\njapanese\" type=list"),
            "{out}"
        );
        assert!(
            out.contains("+switch typing-predictions checked=true"),
            "{out}"
        );
        assert!(!out.contains("typing-shift-switches"), "{out}");
        let out = send("!press 0 source-up-japanese");
        assert!(out.contains("value=\"japanese\\nabc\""), "{out}");
        let out = send("!press 1 source-remove-abc");
        assert!(out.contains("value=japanese type=list"), "{out}");
        let out =
            send("!change 1 typing-learn checked=false !press 2 input-forget !press 3 input-fetch");
        assert!(out.contains(".set input-learn value=false"), "{out}");
        assert!(
            out.contains(".forget i:all") && out.contains(".fetch i:all"),
            "{out}"
        );
    }

    #[test]
    fn hardware_pages() {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open("settings", None);
        let mut send = |text: &str| {
            app.update(parse(text).unwrap());
            take()
        };
        let out = send("!configure 0 settings width=500 height=400 !configure 1 settings active");
        assert!(
            out.contains("@app-window settings width=500 height=400"),
            "{out}"
        );
        let out = send(
            "+radio h:wifi kind=wifi name=Wi-Fi on
             +network h:net1 kind=wifi name=Home state=available strength=80 secure
             +audio-device h:sound3 name=Loud direction=output volume=0.5 chosen",
        );
        assert!(
            out.contains("+view go-network") && !out.contains("go-power"),
            "{out}"
        );
        let out = send("!pointerdown 0 go-network");
        assert!(
            out.contains(".scan h:wifi") && out.contains("content=Home"),
            "{out}"
        );
        // It asks for the password first, and again if that is wrong.
        let out = send("!press 0 connect-net1 seat=c:s");
        assert!(out.contains("+text-field password-net1"), "{out}");
        assert!(out.contains(".focus password-net1 seat=c:s"), "{out}");
        send("!input 0 password-net1 value=wrong");
        let out = send("!change 0 password-net1 value=wrong entered");
        assert!(out.contains("?connect 0 h:net1 password=wrong"), "{out}");
        let out = send(".connect 0 error=password");
        assert!(out.contains("The password isn't right"), "{out}");
        assert!(out.contains("+text-field password-net1"), "{out}");
        let out = send("+network h:net1 kind=wifi name=Home state=connected saved");
        assert!(out.contains("+button disconnect-net1"), "{out}");
        assert!(send("!press 1 disconnect-net1").contains(".disconnect h:net1"));

        // A slider stays where it is until the new value is known.
        send("!pointerdown 1 go-sound");
        let out = send("!input 1 level-sound3 value=0.8");
        assert!(
            out.contains(".set h:sound3 volume=0.8") && out.contains("80 %"),
            "{out}"
        );
        let out = send("+audio-device h:sound3 name=Loud direction=output volume=0.7 chosen");
        assert!(!out.contains("70 %"), "{out}");
        send("!change 1 level-sound3 value=0.9");
        let out = send("+audio-device h:sound3 name=Loud direction=output volume=0.9 chosen muted");
        assert!(out.contains("content=Muted"), "{out}");
        assert!(send("!change 2 radio-wifi checked=false").contains(".set h:wifi on=false"));
    }
}
