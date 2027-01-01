//! What is in front of everything while someone chooses, and afterwards.

use byo::Prop;
use byo_capture::program;
use byo_capture::sound::Input;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::encoder;
use crate::eyedropper::SIDE;
use crate::geometry::{Point, Rect, beside};
use crate::settings::{Mode, Settings};
use crate::tool::Tool;

/// In front of all else, menus too, so that these can be on a picture
const FRONT: &str = "1600000";
/// Behind menus, while our own is open
const BEHIND: &str = "890000";

static MODES: [(Mode, &str, &str); 5] = [
    (
        Mode::Screen,
        "sf:menubar.dock.rectangle fd:video-display",
        tr_later!("Capture Entire Screen"),
    ),
    (
        Mode::Window,
        "sf:rectangle fd:window",
        tr_later!("Capture Selected Window"),
    ),
    (
        Mode::Area,
        "sf:rectangle.dashed fd:edit-select-all",
        tr_later!("Capture Selected Portion"),
    ),
    (
        Mode::RecordScreen,
        "sf:menubar.dock.rectangle.badge.record fd:media-record",
        tr_later!("Record Entire Screen"),
    ),
    (
        Mode::RecordArea,
        "sf:rectangle.dashed.badge.record fd:camera-video",
        tr_later!("Record Selected Portion"),
    ),
];

pub const PANEL: &str = "rounded-xl border border-line bg-raised shadow-xl pointer-events-auto";
const LABEL: &str = "absolute rounded-control bg-raised border border-line px-1.5 py-0.5 shadow-md";

fn place(rect: &Rect) -> String {
    let Rect {
        x,
        y,
        width,
        height,
    } = rect;
    format!("absolute left-[{x}px] top-[{y}px] w-[{width}px] h-[{height}px]")
}

/// Below all of what is in a view that gets all input, so that this is so on all screens. That view itself has the size of
/// the main one.
pub fn everywhere(all: &Rect) -> Part {
    let class = place(all);
    Part::new("view", "everywhere", |id, page| {
        page.view(id, &class, |_| ());
    })
}

/// What pictures are of if there are several screens
pub fn all_screens(id: &str, all: &Rect, page: &mut Page) {
    let class = format!("{} pointer-events-none", place(all));
    page.put("view", id, &[val("order", "-1000"), val("class", class)]);
}

/// The view that has all of it, and gets all input
pub fn overlay(tool: &Tool, page: &mut Page) {
    page.put_with("view", "overlay", &overlay_props(tool), |_| ());
}

pub fn overlay_props(tool: &Tool) -> [Prop; 6] {
    let class = "absolute left-0 top-0 w-full h-full pointer-events-auto";
    [
        val("class", class),
        val("order", if tool.has_menu { BEHIND } else { FRONT }),
        val("cursor", tool.cursor()),
        val(
            "events",
            "keydown capture, keyup, pointerdown, pointermove, pointerup",
        ),
        // The app keeps its focus, so that menus stay open and a caret is on the picture.
        flag("focus-over"),
        // A keyboard that is always there can be on a picture, too.
        flag("whole-screen"),
    ]
}

pub fn tool(tool: &Tool, settings: &Settings, screen: &Rect) -> Vec<Part> {
    // It has the focus. What it is in only gets the keys first.
    let mut all = vec![Part::new("view", "keys", |id, page| {
        let props = [
            val("class", "absolute left-0 top-0 w-1 h-1"),
            flag("focusable"),
        ];
        page.put("view", id, &props);
    })];
    if tool.mode.has_area() {
        if let Some(area) = tool.shown_area(screen) {
            all.extend(area_parts(tool, &area, screen));
        } else if !tool.has_bar {
            let Point { x, y } = tool.pointer;
            all.push(label(&format!("{x:.0}\n{y:.0}"), tool.pointer, screen));
        }
    }
    if tool.mode == Mode::Window
        && let Some((rect, title)) = &tool.window
    {
        all.push(Part::new("view", "window", |id, page| {
            let class = format!(
                "{} rounded-window border-2 border-accent bg-accent/30 pointer-events-none",
                place(rect)
            );
            page.view(id, &class, |_| ());
        }));
        if !title.is_empty() {
            all.push(label(&cut(title, 40), tool.pointer, screen));
        }
    }
    if tool.has_bar {
        all.push(bar(tool, settings));
    }
    all
}

fn label(text: &str, at: Point, screen: &Rect) -> Part {
    let lines = text.lines().count() as f64;
    let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    // Only to know whether it would be over the edge
    let size = (longest as f64 * 7.0 + 14.0, lines * 16.0 + 6.0);
    let Point { x, y } = beside(at, size, screen);
    let class = format!("{LABEL} left-[{x:.0}px] top-[{y:.0}px] flex-col pointer-events-none");
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    Part::new("view", "label", |id, page| {
        page.view(id, &class, |page| {
            for (i, line) in lines.iter().enumerate() {
                let class = "text-xs text-fg tabular-nums whitespace-nowrap";
                page.text(&format!("label-{i}"), line, class);
            }
        });
    })
}

fn area_parts(tool: &Tool, area: &Rect, screen: &Rect) -> Vec<Part> {
    let mut all = Vec::new();
    // What isn't on the picture is darker.
    let around = [
        (0.0, 0.0, screen.width, area.y),
        (
            0.0,
            area.bottom(),
            screen.width,
            screen.height - area.bottom(),
        ),
        (0.0, area.y, area.x, area.height),
        (
            area.right(),
            area.y,
            screen.width - area.right(),
            area.height,
        ),
    ];
    for (i, (x, y, width, height)) in around.into_iter().enumerate() {
        let rect = Rect {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        };
        all.push(Part::new("view", format!("dim-{i}"), |id, page| {
            let class = format!("{} bg-black/30 pointer-events-none", place(&rect));
            page.view(id, &class, |_| ());
        }));
    }
    all.push(Part::new("view", "area", |id, page| {
        let class = format!("{} border border-white pointer-events-none", place(area));
        page.view(id, &class, |_| ());
    }));
    let size = format!("{:.0} × {:.0}", area.width, area.height);
    if !tool.has_bar {
        all.push(label(&size.replace(" × ", "\n"), tool.pointer, screen));
        return all;
    }
    for (i, (h, v)) in [
        (0.0, 0.0),
        (0.5, 0.0),
        (1.0, 0.0),
        (0.0, 0.5),
        (1.0, 0.5),
        (0.0, 1.0),
        (0.5, 1.0),
        (1.0, 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        let x = (area.x + area.width * h - 4.0).round();
        let y = (area.y + area.height * v - 4.0).round();
        all.push(Part::new("view", format!("handle-{i}"), |id, page| {
            let class = format!(
                "absolute left-[{x}px] top-[{y}px] w-[8px] h-[8px] rounded-full bg-white border \
                 border-black/40 pointer-events-none"
            );
            page.view(id, &class, |_| ());
        }));
    }
    if tool.is_dragging() {
        let corner = Point {
            x: area.right() - 8.0,
            y: area.bottom() - 8.0,
        };
        all.push(label(&size, corner, screen));
    }
    all
}

fn bar(tool: &Tool, settings: &Settings) -> Part {
    let is_missing = tool.mode.records() && !encoder::is_there();
    Part::new("view", "bar-place", |id, page| {
        let class = "absolute dir-auto left-0 bottom-24 w-full flex-col items-center gap-2 px-2 \
                     pointer-events-none";
        page.view(id, class, |page| {
            if is_missing {
                let props = panel("max-w-md px-3 py-2 flex-col items-center gap-2");
                page.put_with("view", "missing", &props, |page| {
                    page.text("missing-text", &program::FFMPEG.hint(), "text-sm text-fg");
                    let manage = [val("label", tr!("Manage Components…")), val("size", "sm")];
                    page.put("button", "missing-manage", &manage);
                });
            }
            let class = "max-w-full flex-row flex-wrap items-center justify-center gap-2 p-2";
            page.put_with("view", "bar", &panel(class), |page| {
                let close = [
                    val("sign", "close"),
                    val("label", tr!("Close")),
                    val("variant", "bubble"),
                ];
                page.put("button", "do-close", &close);
                let groups = [("shots", &MODES[..3]), ("videos", &MODES[3..])];
                for (group, modes) in groups {
                    page.put_with("button-group", group, &[], |page| {
                        for (mode, icon, name) in modes {
                            let mut props = vec![val("icon", *icon), val("label", tr_now!(name))];
                            flag_if(&mut props, "selected", *mode == tool.mode);
                            page.put("button", &format!("mode-{}", mode.name()), &props);
                        }
                    });
                }
                let options = [val("label", tr!("Options")), flag("opens-menu")];
                page.put("button", "do-options", &options);
                let mut props = vec![val("variant", "primary")];
                let name = match (tool.mode.records(), settings.timer) {
                    // Translators: A button that starts recording a video of the screen
                    (true, _) => tr!("Record").to_owned(),
                    // Translators: The verb, on a button: take a picture of the screen
                    (false, 0) => tr!("Capture").to_owned(),
                    (false, seconds) => tr!("Capture in {seconds} s", seconds),
                };
                props.push(val("label", name));
                // Without a window, there is nothing to press this for.
                flag_if(
                    &mut props,
                    "disabled",
                    is_missing || tool.mode == Mode::Window,
                );
                page.put("button", "do-take", &props);
            });
        });
    })
}

/// What is pressed there isn't for what is behind it.
fn panel(class: &str) -> [Prop; 3] {
    [
        val("class", format!("{PANEL} {class}")),
        val("events", "pointerdown, pointerup"),
        val("cursor", "default"),
    ]
}

/// The items of a menu
struct Items<'a>(&'a mut Page);

impl Items<'_> {
    fn line(&mut self, id: &str) {
        self.0.put("menu-item", id, &[val("type", "separator")]);
    }

    fn title(&mut self, id: &str, label: &str) {
        let props = [val("label", label), flag("disabled")];
        self.0.put("menu-item", id, &props);
    }

    fn choice(&mut self, id: &str, kind: &str, label: &str, is_chosen: bool) {
        let mut props = vec![val("label", label), val("type", kind)];
        flag_if(&mut props, "checked", is_chosen);
        self.0.put("menu-item", id, &props);
    }
}

pub fn options(seat: &str, records: bool, settings: &Settings, inputs: &[Input], page: &mut Page) {
    let mut props = vec![val("at", "do-options")];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("popup", "options", &props, |page| {
        let mut items = Items(page);
        items.title("title-save", tr!("Save To"));
        let own = settings.save_to.strip_prefix('/');
        let own = own.map(|path| path.rsplit('/').next().unwrap_or(path));
        for (name, label) in [
            ("desktop", tr!("Desktop")),
            ("documents", tr!("Documents")),
            ("pictures", tr!("Pictures")),
            ("clipboard", tr!("Clipboard")),
        ] {
            if name == "clipboard" && records {
                continue;
            }
            let is_chosen = settings.save_to == name;
            items.choice(&format!("save-{name}"), "radio", label, is_chosen);
        }
        if let Some(own) = own {
            items.choice("save-own", "radio", &cut(own, 40), true);
        }
        items.0.put(
            "menu-item",
            "save-other",
            &[val("label", tr!("Other Folder…"))],
        );
        items.line("line-timer");
        // Translators: Waits some seconds before the picture is taken
        items.title("title-timer", trc!("camera", "Timer"));
        for (seconds, label) in [
            (0, tr!("None")),
            (5, tr!("5 Seconds")),
            (10, tr!("10 Seconds")),
        ] {
            let is_chosen = settings.timer == seconds;
            items.choice(&format!("timer-{seconds}"), "radio", label, is_chosen);
        }
        if records {
            items.line("line-microphone");
            items.title("title-microphone", tr!("Microphone"));
            let chosen = settings.microphone.as_str();
            items.choice("microphone-none", "radio", tr!("None"), chosen == "none");
            let label = tr!("Default Microphone");
            items.choice("microphone-default", "radio", label, chosen == "default");
            for (i, input) in inputs.iter().enumerate() {
                let name = cut(&input.name, 50);
                let id = format!("microphone-{i}");
                items.choice(&id, "radio", &name, chosen == input.id);
            }
        }
        items.line("line-more");
        if records {
            let is_on = settings.has_computer;
            items.choice(
                "on-computer-sound",
                "checkbox",
                tr!("Record Computer Audio"),
                is_on,
            );
        }
        for (name, label, is_on) in [
            ("pointer", tr!("Show Pointer"), settings.has_pointer),
            ("shadow", tr!("Include Window Shadows"), settings.has_shadow),
            (
                "thumbnail",
                tr!("Show Floating Thumbnail"),
                settings.has_thumbnail,
            ),
        ] {
            items.choice(&format!("on-{name}"), "checkbox", label, is_on);
        }
    });
}

/// The seconds until it happens
pub fn countdown(seconds: u64, page: &mut Page) {
    let around = [
        val(
            "class",
            "absolute dir-auto left-0 bottom-24 w-full flex-row justify-center pointer-events-none",
        ),
        val("order", FRONT),
    ];
    page.put_with("view", "countdown", &around, |page| {
        let class = format!("{PANEL} flex-row items-center gap-4 px-4 py-3");
        page.view("countdown-panel", &class, |page| {
            let class = "text-3xl font-semibold text-fg tabular-nums";
            page.text("countdown-text", &seconds.to_string(), class);
            page.put("button", "do-cancel", &[val("label", tr!("Cancel"))]);
        });
    });
}

/// Gets all input while someone takes a color from the screen
pub fn colors(everywhere: Option<&Rect>, page: &mut Page) {
    let props = [
        val(
            "class",
            "absolute left-0 top-0 w-full h-full pointer-events-auto",
        ),
        val("order", FRONT),
        val("cursor", "crosshair"),
        val(
            "events",
            "keydown capture, pointerenter, pointerdown, pointermove, pointerup",
        ),
        flag("focus-over"),
    ];
    page.put_with("view", "colors", &props, |page| {
        let props = [
            val("class", "absolute left-0 top-0 w-1 h-1"),
            flag("focusable"),
        ];
        page.put("view", "colors-keys", &props);
        if let Some(all) = everywhere {
            page.view("colors-everywhere", &place(all), |_| ());
        }
    });
}

/// What is around the pointer, much larger, and the color below it
pub fn magnifier(at: Point, color: &str, image: &Image, screen: &Rect, page: &mut Page) {
    let side = f64::from(SIDE);
    // With its padding, and the line below the picture
    let Point { x, y } = beside(at, (side + 14.0, side + 38.0), screen);
    let class = format!(
        "absolute left-[{x:.0}px] top-[{y:.0}px] dir-auto rounded-lg border border-line bg-raised \
         shadow-xl p-1.5 flex-col gap-1.5 pointer-events-none"
    );
    page.patch_with("view", "colors", |page| {
        page.view("magnifier", &class, |page| {
            let class = format!("w-[{SIDE}px] h-[{SIDE}px] rounded-sm");
            let props = [val("class", class), image.prop("background-image")];
            page.put("view", "magnified", &props);
            page.view(
                "magnifier-row",
                "flex-row items-center gap-1.5 h-4",
                |page| {
                    let props = [
                        val("class", "w-4 h-4 shrink-0 rounded-sm border border-line"),
                        val("background-color", color),
                    ];
                    page.put("view", "magnifier-color", &props);
                    let class = "text-xs text-fg tabular-nums whitespace-nowrap";
                    page.text("magnifier-text", color, class);
                },
            );
        });
    });
}

/// Around what is recorded, but not on the video
pub fn outline(area: &Rect, page: &mut Page) {
    let around = Rect {
        x: area.x - 3.0,
        y: area.y - 3.0,
        width: area.width + 6.0,
        height: area.height + 6.0,
    };
    let class = format!(
        "{} border-2 border-danger rounded-sm pointer-events-none",
        place(&around)
    );
    page.put(
        "view",
        "outline",
        &[val("class", class), val("order", FRONT)],
    );
}

/// Where there is no menu bar, as a window fills the screen
pub fn dot(page: &mut Page) {
    let props = [
        val(
            "class",
            "absolute right-3 top-3 w-3 h-3 rounded-full bg-danger border border-white \
             pointer-events-none",
        ),
        val("order", FRONT),
    ];
    page.put("view", "dot", &props);
}

/// The small picture in the corner
pub fn corner(size: (u32, u32), image: Prop, is_video: bool, page: &mut Page) {
    let (width, height) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    // Very long or narrow ones aren't larger than others.
    let scale = (200.0 / width).min(150.0 / height);
    let (width, height) = ((width * scale).max(40.0), (height * scale).max(30.0));
    let class = format!(
        "absolute right-5 bottom-5 w-[{width:.0}px] h-[{height:.0}px] rounded-lg border \
         border-line bg-raised shadow-xl overflow-clip flex-row items-center justify-center \
         pointer-events-auto transition-transform duration-200 translate-x-0"
    );
    let props = [
        val("class", class),
        val("order", FRONT),
        val("enter", "translate-x-full"),
        val("cursor", "pointer"),
        val(
            "events",
            "pointerdown, pointermove, pointerup, pointerenter, pointerleave",
        ),
        image,
    ];
    page.put_with("view", "corner", &props, |page| {
        if is_video {
            let class = "p-2 rounded-full bg-black/50 pointer-events-none";
            page.view("corner-video", class, |page| {
                let icon = [
                    val("name", "sf:play.fill fd:media-playback-start"),
                    val("size", "20"),
                    val("class", "text-white"),
                ];
                page.put("icon", "corner-play", &icon);
            });
        }
    });
}

pub fn corner_menu(seat: &str, (x, y): (f64, f64), page: &mut Page) {
    let mut props = vec![val("x", x.to_string()), val("y", y.to_string())];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("popup", "corner-menu", &props, |page| {
        for (id, label) in [
            ("corner-open", tr!("Open")),
            ("corner-show", tr!("Show in Files")),
            ("corner-copy", tr!("Copy")),
            ("corner-share", tr!("Share…")),
        ] {
            page.put("menu-item", id, &[val("label", label)]);
        }
        page.put("menu-item", "corner-line", &[val("type", "separator")]);
        let delete = [val("label", tr!("Move to Trash")), flag("danger")];
        page.put("menu-item", "corner-delete", &delete);
    });
}

/// What the sign in the menu bar opens
pub fn sign_menu(is_paused: bool, page: &mut Page) {
    page.patch_with("tray-item", "sign", |page| {
        page.put_with("menu", "sign-menu", &[], |page| {
            let hold = if is_paused {
                tr!("Resume")
            } else {
                tr!("Pause")
            };
            for (id, label) in [("sign-stop", tr!("Stop Recording")), ("sign-pause", hold)] {
                page.put("menu-item", id, &[val("label", label)]);
            }
            page.put("menu-item", "sign-line", &[val("type", "separator")]);
            let delete = [val("label", tr!("Discard Recording")), flag("danger")];
            page.put("menu-item", "sign-discard", &delete);
        });
    });
}
