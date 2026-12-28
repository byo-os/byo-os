//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{device, formats};

use super::{APP, App, Mode, effects};
use crate::frame::Area;

/// How much space the name of a mode has, in the direction that they slide in
pub const MODE_SIZE: f64 = 80.0;

/// What is chosen, on black
const CHOSEN: &str = "text-[#ffd60a]";

const TIMERS: [(&str, &str); 3] = [("0", "None"), ("3", "3 Seconds"), ("10", "10 Seconds")];

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("last", "Open Last Picture", "Ctrl+O"),
            ("show", "Show in Files", "Ctrl+Shift+R"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Camera",
        &[
            ("shutter", "Take Photo", "Space"),
            LINE,
            ("mode-photo", "Photo", "Ctrl+1"),
            ("mode-video", "Video", "Ctrl+2"),
            LINE,
            ("flip", "Next Camera", "Ctrl+Shift+C"),
        ],
    ),
    (
        "View",
        &[
            ("zoom-in", "Zoom In", "Ctrl++"),
            ("zoom-out", "Zoom Out", "Ctrl+-"),
            ("zoom-1", "Actual Size", "Ctrl+0"),
            LINE,
            ("mirror", "Mirror Preview", "Ctrl+Shift+M"),
            ("grid", "Show Grid", "Ctrl+G"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
    (
        "Timer",
        &[
            ("timer-0", "None", ""),
            ("timer-3", "3 Seconds", ""),
            ("timer-10", "10 Seconds", ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Camera"),
        val("app-id", APP),
        val("width", "900"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "340"),
        val("min-height", "420"),
    ];
    let body = [
        val("class", "w-full h-full"),
        val("events", "keydown,resize"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "phone:hidden w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.view("around", "w-full flex-1 min-h-0 flex-col", |page| {
                page.view("tools", "hidden", |_| ());
                let stage = [
                    val(
                        "class",
                        "relative flex-1 min-w-0 min-h-0 self-stretch overflow-clip",
                    ),
                    val(
                        "events",
                        "pointerdown,pointermove,pointerup,pointercancel,pinch,resize",
                    ),
                    val("touch-action", "none"),
                ];
                page.put("view", "stage", &stage);
                page.view("controls", "hidden", |_| ());
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

impl App {
    /// A phone that someone holds sideways
    pub fn is_sideways(&self) -> bool {
        device::is_phone("w") && self.size.0 > self.size.1
    }

    /// There is a camera, so there is a picture, or about to be one.
    fn has_picture(&self) -> bool {
        self.ended.is_none() && self.camera().is_some()
    }

    /// Everything is on black, as on phones.
    fn is_black(&self) -> bool {
        device::is_phone("w") && self.has_picture()
    }

    fn can_flip(&self) -> bool {
        self.is_free() && self.cameras.as_ref().is_some_and(|c| c.len() > 1)
    }
}

/// Give a view other classes, if it doesn't have them already.
fn look(app: &mut App, id: &'static str, class: String, page: &mut Page) {
    if app.looks_of.get(id) != Some(&class) {
        page.patch("view", id, &[val("class", &*class)]);
        app.looks_of.insert(id, class);
    }
}

pub fn all(app: &mut App, page: &mut Page) {
    let is_phone = device::is_phone("w");
    let (is_sideways, is_black) = (app.is_sideways(), app.is_black());
    let color = if is_black {
        "bg-black"
    } else {
        "skin-window-content"
    };
    let class = format!(
        "relative w-full h-full flex-col {color} rounded-concentric overflow-clip focus:outline-none"
    );
    if app.looks_of.get("body") != Some(&class) {
        // What is in the status bar has to be seen, too.
        let mut window = Vec::new();
        match is_black {
            true => window.push(val("status-bar", "light")),
            false => window.push(Prop::remove("status-bar")),
        }
        page.patch("app-window", "w", &window);
    }
    look(app, "body", class, page);
    let way = if is_sideways { "flex-row" } else { "flex-col" };
    let class = format!("w-full flex-1 min-h-0 {way}");
    look(app, "around", class, page);
    let has_picture = app.has_picture();
    let class = match (is_phone && has_picture, is_sideways) {
        (false, _) => "hidden",
        (true, false) => {
            "w-full shrink-0 flex-row items-center justify-between pt-safe-offset-2 pb-2 px-4"
        }
        (true, true) => {
            "h-full shrink-0 flex-col items-center justify-between pl-safe-offset-3 pr-3 py-safe-offset-4"
        }
    };
    look(app, "tools", class.to_owned(), page);
    let class = match (has_picture, is_phone, is_sideways) {
        (false, ..) => "hidden",
        (_, false, _) => "w-full h-24 shrink-0 flex-row items-center px-4 gap-4",
        (_, _, false) => "w-full shrink-0 flex-col items-center gap-3 pt-3 pb-safe-offset-5",
        (_, _, true) => {
            "h-full shrink-0 flex-row items-center gap-3 pl-3 pr-safe-offset-4 py-safe-offset-4"
        }
    };
    look(app, "controls", class.to_owned(), page);

    let bar = if is_phone { Vec::new() } else { bar(app) };
    app.bar.update_in("toolbar", "bar-top", bar, page);
    let tools = if is_phone { tools(app) } else { Vec::new() };
    app.tools.update("tools", tools, page);
    let stage = stage(app);
    app.stage.update("stage", stage, page);
    let controls = match (has_picture, is_phone) {
        (false, _) => Vec::new(),
        (true, false) => desk_controls(app),
        (true, true) => phone_controls(app),
    };
    app.controls.update("controls", controls, page);
    let menus = menus(app);
    app.menus.update_in("menu", "bar", menus, page);
}

/// Something small in the toolbar, or at the top of a phone
struct Tool {
    name: &'static str,
    icon: &'static str,
    label: &'static str,
    is_on: bool,
    is_disabled: bool,
    opens_menu: bool,
}

/// Those for how to take a picture
fn all_tools(app: &App) -> Vec<Tool> {
    let is_free = app.is_free();
    let mut all = Vec::new();
    if app.light.is_some() {
        let is_on = app.settings.is("flash");
        all.push(Tool {
            name: "flash",
            icon: if is_on {
                "sf:bolt.fill fd:flashlight-on"
            } else {
                "sf:bolt.slash.fill fd:flashlight-off"
            },
            label: "Flash",
            is_on,
            is_disabled: false,
            opens_menu: false,
        });
    }
    all.push(Tool {
        name: "timer-menu",
        icon: "sf:timer fd:chronometer",
        label: "Timer",
        is_on: app.settings.number("timer") > 0.0,
        is_disabled: !is_free,
        opens_menu: true,
    });
    all.push(Tool {
        name: "grid",
        icon: "sf:grid fd:view-grid",
        label: "Grid",
        is_on: app.settings.is("grid"),
        is_disabled: false,
        opens_menu: false,
    });
    all.push(Tool {
        name: "effect-menu",
        icon: "sf:camera.filters fd:desktop-effects",
        label: "Effect",
        is_on: !matches!(app.settings.get("effect"), "" | "none"),
        is_disabled: false,
        opens_menu: true,
    });
    all
}

impl Tool {
    fn part(self, more: &[Prop]) -> Part {
        let mut props = vec![
            val("name", self.name),
            val("label", self.label),
            val("icon", self.icon),
        ];
        props.extend_from_slice(more);
        flag_if(&mut props, "selected", self.is_on);
        flag_if(&mut props, "disabled", self.is_disabled);
        flag_if(&mut props, "opens-menu", self.opens_menu);
        Part::new("button", format!("do-{}", self.name), |id, page| {
            page.put("button", id, &props);
        })
    }
}

fn bar(app: &App) -> Vec<Part> {
    let mut all = vec![Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "90"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            page.text(
                "heading",
                "Camera",
                "text-sm font-semibold text-fg truncate",
            );
        });
    })];
    if !app.has_picture() {
        return all;
    }
    let cameras = app.cameras.as_deref().unwrap_or_default();
    if cameras.len() > 1 {
        let line = |c: char| if c.is_control() { ' ' } else { c };
        let options = cameras.iter().enumerate().map(|(i, camera)| {
            let name: String = camera.name.chars().map(line).collect();
            format!("{i}={}", cut(&name, 40))
        });
        let options: Vec<_> = options.collect();
        let at = cameras
            .iter()
            .position(|c| Some(&c.id) == app.chosen.as_ref());
        let mut props = vec![
            val("options", options.join("\n")),
            val("value", at.unwrap_or(0).to_string()),
            val("variant", "bubble"),
        ];
        flag_if(&mut props, "disabled", !app.is_free());
        all.push(Part::new("toolbar-item", "cameras", |id, page| {
            page.put_with("toolbar-item", id, &[val("label", "Camera")], |page| {
                page.put("select", "camera", &props);
            });
        }));
    }
    all.extend(all_tools(app).into_iter().map(|t| t.part(&[])));
    all
}

fn tools(app: &App) -> Vec<Part> {
    if !app.has_picture() {
        return Vec::new();
    }
    all_tools(app)
        .into_iter()
        .map(|tool| {
            let mut more = vec![val("variant", "bubble"), flag("solid")];
            more.extend(tool.is_on.then(|| val("tone", "accent")));
            tool.part(&more)
        })
        .collect()
}

/// The menu of a button
pub fn popup(app: &App, name: &str, seat: &str) {
    let (key, all): (_, Vec<_>) = match name {
        "timer-menu" => ("timer", TIMERS.to_vec()),
        _ => (
            "effect",
            effects::ALL.map(|(_, name, label)| (name, label)).to_vec(),
        ),
    };
    let mut props = vec![val("at", format!("do-{name}")), val("window", "w")];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    app.page(|page| {
        page.put_with("popup", "popup", &props, |page| {
            for (value, label) in all {
                let mut item = vec![val("label", label), val("type", "radio")];
                flag_if(&mut item, "checked", is_set(app, key, value));
                page.put("menu-item", &format!("pop-{key}-{value}"), &item);
            }
        });
    });
}

/// Whether something has this value, or none and this is the usual one
fn is_set(app: &App, key: &str, value: &str) -> bool {
    match app.settings.get(key) {
        "" => matches!(value, "0" | "none"),
        now => now == value,
    }
}

// -- The picture ------------------------------------------------------------------------------

/// Where a picture is in a place that it has to fit into: left, top, width and height
fn fit((width, height): (f64, f64), area: &Area) -> [f64; 4] {
    let (own_width, own_height) = (area.width as f64, area.height as f64);
    let scale = (width / own_width).min(height / own_height).max(0.0);
    let (new_width, new_height) = (own_width * scale, own_height * scale);
    [
        (width - new_width) / 2.0,
        (height - new_height) / 2.0,
        new_width,
        new_height,
    ]
}

fn stage(app: &App) -> Vec<Part> {
    if !app.has_picture() {
        return vec![empty(app)];
    }
    let mut all = vec![Part::new("view", "dark", |id, page| {
        page.view(id, "absolute inset-0 bg-black pointer-events-none", |_| ());
    })];
    if let Some(size) = app.picture_size()
        && app.stage_size.0 > 0.0
    {
        let area = Area::middle(size, app.zoom);
        let [left, top, width, height] = fit(app.stage_size, &area);
        let source = format!("{} {} {} {}", area.x, area.y, area.width, area.height);
        let props = [
            val("class", "absolute overflow-clip pointer-events-none"),
            val("left", format!("{left:.1}")),
            val("top", format!("{top:.1}")),
            val("width", format!("{width:.1}")),
            val("height", format!("{height:.1}")),
            val("background-image", "$buf(pixels)"),
            val("background-image-source", source),
        ];
        let has_grid = app.settings.is("grid");
        all.push(Part::new("view", "picture", |id, page| {
            page.put_with("view", id, &props, |page| {
                if has_grid {
                    grid(page);
                }
            });
        }));
    }
    if app.count > 0 {
        // Dark for a moment, as if something had closed
        let id = format!("blink-{}", app.count);
        all.push(Part::new("view", id, |id, page| {
            let class = "absolute inset-0 bg-black opacity-0 transition-opacity duration-200 \
                         pointer-events-none";
            page.put(
                "view",
                id,
                &[val("class", class), val("enter", "opacity-70")],
            );
        }));
    }
    if let Some(end) = app.countdown {
        let left = end.saturating_duration_since(app.now).as_secs_f64().ceil();
        all.push(Part::new("view", "countdown", |id, page| {
            let class = "absolute inset-0 flex-row items-center justify-center pointer-events-none";
            page.view(id, class, |page| {
                let class = "text-[120px] font-light text-white tabular-nums drop-shadow-lg";
                page.text("countdown-number", &format!("{left:.0}"), class);
            });
        }));
    }
    all.extend(app.live.as_ref().map(|live| {
        let text = match live.started {
            _ if live.is_done => "Saving…".to_owned(),
            None => "Starting…".to_owned(),
            Some(since) => formats::clock(app.now.saturating_duration_since(since).as_secs()),
        };
        let color = match live.started.is_some() && !live.is_done {
            true => "bg-danger",
            false => "bg-black/60",
        };
        Part::new("view", "time", |id, page| {
            let class = "absolute left-0 top-3 w-full flex-row justify-center pointer-events-none";
            page.view(id, class, |page| {
                let class = format!("px-2.5 py-1 rounded-full {color}");
                page.view("time-pill", &class, |page| {
                    let class = "text-sm font-medium text-white tabular-nums whitespace-nowrap";
                    page.text("time-text", &text, class);
                });
            });
        })
    }));
    if app.needs_ffmpeg() {
        all.push(ffmpeg(app));
    } else {
        all.extend(zooms(app));
    }
    all.extend(problem(app));
    all
}

/// Two lines each way
fn grid(page: &mut Page) {
    for (name, class) in [
        ("grid-left", "left-[33.333%] top-0 w-px h-full"),
        ("grid-right", "left-[66.667%] top-0 w-px h-full"),
        ("grid-top", "left-0 top-[33.333%] w-full h-px"),
        ("grid-bottom", "left-0 top-[66.667%] w-full h-px"),
    ] {
        let class = format!("absolute {class} bg-white/40 pointer-events-none");
        page.view(name, &class, |_| ());
    }
}

/// How far someone has zoomed in. On a phone, there are steps to press, too.
fn zooms(app: &App) -> Option<Part> {
    let now = match (app.zoom * 10.0).round() / 10.0 {
        zoom if zoom.fract() == 0.0 => format!("{zoom:.0}×"),
        zoom => format!("{zoom:.1}×"),
    };
    let steps: &[f64] = match device::is_phone("w") {
        true => &[1.0, 2.0, 4.0],
        false if app.zoom > 1.0 => &[1.0],
        false => return None,
    };
    // The last step that isn't further than now shows how far it is.
    let is_phone = device::is_phone("w");
    let at = steps.iter().rposition(|s| *s <= app.zoom).unwrap_or(0);
    Some(Part::new("view", "zooms", |id, page| {
        let class =
            "absolute left-0 bottom-3 w-full flex-row justify-center gap-2 pointer-events-none";
        page.view(id, class, |page| {
            for (i, step) in steps.iter().enumerate() {
                let name = format!("do-zoom-{step:.0}");
                let (label, color) = match i == at {
                    true if is_phone => (now.clone(), CHOSEN),
                    true => (now.clone(), "text-white"),
                    false => (format!("{step:.0}"), "text-white"),
                };
                let class = "h-9 min-w-9 px-2 rounded-full rounded-always bg-black/50 flex-row \
                             items-center justify-center pointer-events-auto";
                click(page, &name, class, |page| {
                    let class = format!("text-sm font-medium {color} pointer-events-none");
                    page.text(&format!("{name}-text"), &label, &class);
                });
            }
        });
    }))
}

/// Something that does something once it is released, so that a finger can also swipe over it
fn click(page: &mut Page, id: &str, class: &str, children: impl FnOnce(&mut Page)) {
    let props = [
        val("class", class),
        val("events", "click"),
        val("cursor", "pointer"),
    ];
    page.put_with("view", id, &props, children);
}

/// What there is to install first
fn ffmpeg(app: &App) -> Part {
    let shown = app.installer.shown();
    Part::new("view", "no-ffmpeg", |id, page| {
        let class = "absolute inset-0 flex-col items-center justify-center p-4";
        page.view(id, class, |page| {
            let class = "w-full max-w-md flex-col items-center gap-2 p-4 rounded-card bg-raised \
                         border border-line";
            page.view("no-ffmpeg-card", class, |page| shown.draw("", page));
        });
    })
}

/// What went wrong, until someone has read it
fn problem(app: &App) -> Option<Part> {
    (!app.problem.is_empty()).then(|| {
        Part::new("view", "problem", |id, page| {
            let class =
                "absolute left-0 top-0 w-full flex-row justify-center p-3 pointer-events-none";
            page.view(id, class, |page| {
                let class = "w-full max-w-md flex-row items-center gap-3 px-3 py-2 rounded-card \
                             border border-line bg-raised pointer-events-auto";
                page.view("problem-card", class, |page| {
                    let icon = [
                        val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                        val("size", "20"),
                        val("class", "shrink-0"),
                    ];
                    page.put("icon", "problem-icon", &icon);
                    let class = "flex-1 min-w-0 text-sm text-fg";
                    page.text("problem-text", &app.problem, class);
                    let hide = [val("label", "OK"), val("size", "sm")];
                    page.put("button", "do-hide-problem", &hide);
                });
            });
        })
    })
}

/// There is no camera, or it doesn't work.
fn empty(app: &App) -> Part {
    let is_mac = cfg!(target_os = "macos");
    let (title, note, has_button) = if app.cameras.is_none() {
        // It only takes a moment.
        ("", "", false)
    } else if let Some(why) = &app.ended {
        ("Camera Unavailable", &**why, true)
    } else if let Some(why) = &app.trouble {
        ("Camera Unavailable", &**why, true)
    } else {
        let note = match device::is_phone("w") {
            true => "BYO/OS can’t use the camera of this device yet.",
            false => "Connect a camera to take photos and videos.",
        };
        // Elsewhere, we hear about new ones.
        ("No Camera Found", note, is_mac)
    };
    let shown = (app.needs_ffmpeg() && is_mac).then(|| app.installer.shown());
    let problem = problem(app);
    Part::new("view", "empty", |id, page| {
        let class = "absolute inset-0 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            if let Some(shown) = shown {
                shown.draw("", page);
            } else if !title.is_empty() {
                let icon = [
                    val("name", "sf:camera fd:camera-photo"),
                    val("size", "64"),
                    val("class", "opacity-60"),
                ];
                page.put("icon", "empty-icon", &icon);
                let class = "text-lg font-semibold text-fg text-center";
                page.text("empty-title", title, class);
                let class = "text-sm text-fg-muted text-center max-w-sm";
                page.text("empty-note", note, class);
                if has_button {
                    page.put("button", "do-again", &[val("label", "Try Again")]);
                }
            }
            if let Some(problem) = problem {
                problem.draw(page);
            }
        });
    })
}

// -- The controls -----------------------------------------------------------------------------

fn shutter(app: &App, page: &mut Page) {
    let is_live = app.live.as_ref().is_some_and(|l| !l.is_done);
    let is_done = app.live.as_ref().is_some_and(|l| l.is_done);
    let label = match app.mode {
        _ if app.countdown.is_some() => "Cancel",
        _ if is_live => "Stop",
        Mode::Photo => "Take Photo",
        Mode::Video => "Record",
    };
    let is_phone = device::is_phone("w");
    let faint = match is_done || app.needs_ffmpeg() {
        true => "opacity-40",
        false => "",
    };
    let (size, line) = match is_phone {
        true => ("w-[72px] h-[72px]", "border-4 border-white"),
        false => ("w-[60px] h-[60px]", "border-[3px] border-line"),
    };
    let class = format!(
        "{size} {line} {faint} shrink-0 flex-row items-center justify-center rounded-full \
         rounded-always"
    );
    let props = [
        val("class", class),
        val("events", "click"),
        val("title", label),
    ];
    page.put_with("view", "do-shutter", &props, |page| {
        let shape = match (is_live || app.countdown.is_some(), is_phone) {
            (true, _) => "w-7 h-7 rounded-md",
            (false, true) => "w-[56px] h-[56px] rounded-full",
            (false, false) => "w-[46px] h-[46px] rounded-full",
        };
        let color = match (app.mode, is_phone) {
            (Mode::Video, _) => "bg-danger",
            (Mode::Photo, true) => "bg-white",
            (Mode::Photo, false) => "bg-fg/80",
        };
        let class = format!("{shape} {color} rounded-always pointer-events-none");
        let turns = "width 160ms ease-out, height 160ms ease-out, background-color 160ms ease-out";
        let props = [val("class", class), val("transition", turns)];
        page.put("view", "shutter-dot", &props);
    });
}

/// The last picture, which opens it
fn last(app: &App, page: &mut Page) {
    let path = app.last.as_ref().filter(|_| app.live.is_none());
    let class = "w-12 h-12 shrink-0 rounded-md overflow-clip";
    let Some(path) = path else {
        return page.view("no-last", class, |_| ());
    };
    let path = path.to_string_lossy();
    let props = [
        val("class", format!("{class} bg-control/40")),
        val("events", "click"),
        val("title", "Open Last Picture"),
    ];
    page.put_with("view", "do-last", &props, |page| {
        let props = [val("path", &*path), val("size", "48"), flag("fill")];
        page.put("thumbnail", "last-picture", &props);
    });
}

fn desk_controls(app: &App) -> Vec<Part> {
    let options: Vec<_> = Mode::ALL
        .iter()
        .map(|(_, name, label)| format!("{name}={label}"))
        .collect();
    let mut modes = vec![
        val("options", options.join("\n")),
        val("value", Mode::ALL[app.mode.at()].1),
    ];
    flag_if(&mut modes, "disabled", !app.is_free());
    vec![
        Part::new("view", "left", |id, page| {
            page.view(id, "flex-1 min-w-0 flex-row justify-start", |page| {
                page.put("segmented", "mode", &modes);
            });
        }),
        Part::new("view", "middle", |id, page| {
            page.view(id, "shrink-0", |page| shutter(app, page));
        }),
        Part::new("view", "right", |id, page| {
            page.view(id, "flex-1 min-w-0 flex-row justify-end", |page| {
                last(app, page);
            });
        }),
    ]
}

fn phone_controls(app: &App) -> Vec<Part> {
    let is_sideways = app.is_sideways();
    let is_free = app.is_free();
    let modes = Part::new("view", "modes", |id, page| {
        // The one that counts is in the middle, and the others next to it.
        let count = Mode::ALL.len() as f64;
        let middle = ((count - 1.0) / 2.0 - app.mode.at() as f64) * MODE_SIZE;
        let moved = app.moved();
        let (class, way, axis, item) = match is_sideways {
            true => (
                "w-20 h-full flex-col items-center justify-center overflow-clip",
                "flex-col",
                "translate-y",
                "w-20 h-[80px]",
            ),
            false => (
                "w-full h-8 flex-row items-center justify-center overflow-clip",
                "flex-row",
                "translate-x",
                "w-[80px] h-8",
            ),
        };
        let hidden = if is_free { "" } else { "opacity-0" };
        let props = [
            val("class", format!("{class} {hidden} shrink-0")),
            val("events", "pointerdown,pointermove,pointerup,pointercancel"),
            val("touch-action", "none"),
        ];
        page.put_with("view", id, &props, |page| {
            // Below a finger, it is where that is.
            let motion = match moved == 0.0 {
                true => "transition-transform duration-200 ease-out",
                false => "",
            };
            let props = [
                val("class", format!("{way} shrink-0 {motion}")),
                val(axis, format!("{:.1}", middle + moved)),
            ];
            page.put_with("view", "modes-row", &props, |page| {
                for (mode, name, label) in Mode::ALL {
                    let class = format!("{item} shrink-0 flex-row items-center justify-center");
                    click(page, &format!("do-mode-{name}"), &class, |page| {
                        let color = match mode == app.mode {
                            true => CHOSEN,
                            false => "text-white/70",
                        };
                        let class = format!("text-sm font-semibold {color} pointer-events-none");
                        page.text(&format!("mode-text-{name}"), label, &class);
                    });
                }
            });
        });
    });
    let buttons = Part::new("view", "buttons", |id, page| {
        let class = match is_sideways {
            true => "h-full shrink-0 flex-col-reverse items-center justify-between py-4",
            false => "w-full shrink-0 flex-row items-center justify-between px-8",
        };
        page.view(id, class, |page| {
            last(app, page);
            shutter(app, page);
            page.view(
                "flip-place",
                "w-12 h-12 shrink-0 flex-row items-center justify-center",
                |page| {
                    if app.can_flip() {
                        let icon =
                            "sf:arrow.triangle.2.circlepath fd:camera-switch fd:view-refresh";
                        let props = [
                            val("icon", icon),
                            val("label", "Next Camera"),
                            val("variant", "bubble"),
                            flag("solid"),
                        ];
                        page.put("button", "do-flip", &props);
                    }
                },
            );
        });
    });
    vec![modes, buttons]
}

// -- The menus --------------------------------------------------------------------------------

fn menus(app: &App) -> Vec<Part> {
    let has_picture = app.has_picture();
    let is_possible = |name: &str| match name {
        "last" | "show" => app.last.is_some(),
        "shutter" => app.live.is_some() || app.countdown.is_some() || app.is_ready(),
        "flip" => app.can_flip(),
        "mode-photo" | "mode-video" => app.is_free(),
        _ if name.starts_with("zoom-") => has_picture,
        _ if name.starts_with("timer-") => app.is_free(),
        _ => true,
    };
    let label = |name: &str, label: &'static str| match name {
        "shutter" if app.countdown.is_some() => "Cancel Timer",
        "shutter" if app.live.is_some() => "Stop Recording",
        "shutter" if app.mode == Mode::Video => "Record Video",
        _ => label,
    };
    // What kind of item it is, and whether it has a check mark
    let mark = |name: &str| match name.split_once('-') {
        Some(("mode", mode)) => Some(("radio", Mode::ALL[app.mode.at()].1 == mode)),
        Some(("timer", value)) => Some(("radio", is_set(app, "timer", value))),
        _ if matches!(name, "mirror" | "grid") => Some(("checkbox", app.settings.is(name))),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, text, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(name, *text))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    if let Some((kind, is_on)) = mark(name) {
                        props.push(val("type", kind));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit() {
        let area = Area::middle((1920, 1080), 1.0);
        assert_eq!(fit((960.0, 740.0), &area), [0.0, 100.0, 960.0, 540.0]);
        assert_eq!(fit((2000.0, 540.0), &area), [520.0, 0.0, 960.0, 540.0]);
    }
}
