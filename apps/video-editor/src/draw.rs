//! What the window looks like.

use std::mem::take;

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if, shorten};
use byo_kit::{device, share};

use super::{APP, App, Held, Sheet};
use crate::export::{self, CODECS, CONTAINERS, Container, PRESETS, Preset, SOUNDS, SoundKind};
use crate::geometry::{HANDLES, Handle, Rect, Turn, fit};
use crate::media::{Media, name_of};
use crate::pictures::{self, Wanted};
use crate::preview::Slot;
use crate::project::{Clip, LOUDEST};
use crate::time::Time;
use crate::timeline::{BAR, GAP, MARGIN, PICTURES, PIECE, RULER, SOUND, TRACK, WAVE, bars};
use crate::tools::MISSING;

/// Narrower windows show either the picture or what there is to change about it.
pub const NARROW: f64 = 640.0;

/// What is free around a picture while it is cropped, for the handles
const EDGE: f64 = 14.0;
/// The bar for scrolling, below everything else on the timeline
const SCROLL: f64 = 8.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 5] = [
    (
        "File",
        &[
            ("new", "New Project", "Ctrl+N"),
            ("open", "Open Project…", "Ctrl+O"),
            ("save", "Save Project", "Ctrl+S"),
            ("save-as", "Save Project As…", "Ctrl+Shift+S"),
            LINE,
            ("add", "Add Videos or Audio…", "Ctrl+I"),
            LINE,
            ("export", "Export…", "Ctrl+E"),
            ("export-sound", "Export Audio Only…", "Ctrl+Shift+E"),
            ("share", "Share Last Export…", ""),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("split", "Split at Playhead", "Ctrl+B"),
            ("begin-here", "Trim Start to Playhead", "I"),
            ("end-here", "Trim End to Playhead", "O"),
            ("duplicate", "Duplicate", "Ctrl+D"),
            ("delete", "Delete", "Delete"),
        ],
    ),
    (
        "Clip",
        &[
            ("crop", "Crop", "Ctrl+Shift+C"),
            ("left", "Rotate Left", "Ctrl+L"),
            ("right", "Rotate Right", "Ctrl+R"),
            ("mirror", "Flip Horizontally", "Ctrl+Shift+H"),
            ("flip", "Flip Vertically", "Ctrl+Shift+V"),
            LINE,
            ("mute", "Mute", "M"),
            ("find", "Locate Missing File…", ""),
            LINE,
            ("sound", "Add Audio…", ""),
            ("no-sound", "Remove Added Audio", ""),
            ("own-sound", "Original Audio", ""),
        ],
    ),
    (
        "Playback",
        &[
            ("play", "Play or Pause", "Space"),
            ("backwards", "Rewind", "J"),
            ("pause", "Pause", "K"),
            ("faster", "Fast Forward", "L"),
            LINE,
            ("frame-back", "Previous Frame", "Left"),
            ("frame", "Next Frame", "Right"),
            ("previous", "Previous Cut", "Up"),
            ("next", "Next Cut", "Down"),
            ("start", "Go to Start", "Home"),
            ("end", "Go to End", "End"),
        ],
    ),
    (
        "View",
        &[
            ("larger", "Zoom In", "Ctrl++"),
            ("smaller", "Zoom Out", "Ctrl+-"),
            ("all", "Zoom to Fit", "Ctrl+0"),
            LINE,
            ("details", "Show Details", "Ctrl+Shift+D"),
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

/// Proportions to choose from, by name
const RATIOS: [(&str, &str); 6] = [
    ("free", "Free"),
    ("original", "Original"),
    ("16:9", "16:9 (widescreen)"),
    ("9:16", "9:16 (portrait)"),
    ("1:1", "1:1 (square)"),
    ("4:3", "4:3"),
];

/// What is there now, in the places where something changes
#[derive(Default)]
pub struct Drawn {
    bar: Parts,
    stage: Parts,
    details: Parts,
    notes: Parts,
    controls: Parts,
    marks: Parts,
    rail: Parts,
    menus: Parts,
    sheet: Parts,
    buttons: Parts,
}

impl Drawn {
    pub fn forget_sheet(&mut self) {
        self.sheet.clear();
        self.buttons.clear();
    }
}

// -- Where things are -------------------------------------------------------------------------

/// Width to height, for a name of them. Nothing if someone is free to choose.
pub fn ratio(name: &str, size: (f64, f64)) -> Option<f64> {
    if name == "original" {
        return Some(size.0 / size.1.max(1.0));
    }
    let (w, h) = name.split_once(':')?;
    let (w, h): (f64, f64) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0.0 && h > 0.0).then(|| w / h)
}

/// Where the whole picture is while it is cropped
pub fn crop_place(size: (f64, f64), space: (f64, f64)) -> Rect {
    let side = |s: f64| (s - 2.0 * EDGE).max(1.0);
    let place = fit(size, (side(space.0), side(space.1)));
    Rect {
        x: place.x + EDGE,
        y: place.y + EDGE,
        ..place
    }
}

/// What of a frame is at a place: a handle, or all of it
pub fn handle_at(frame: Rect, (x, y): (f64, f64), reach: f64) -> Option<Handle> {
    let place = |side: i8, start: f64, length: f64| start + length * f64::from(side + 1) / 2.0;
    let off = |h: &Handle| {
        let dx = place(h.0, frame.x, frame.w) - x;
        let dy = place(h.1, frame.y, frame.h) - y;
        dx.hypot(dy)
    };
    let closest = HANDLES
        .into_iter()
        .min_by(|a, b| off(a).total_cmp(&off(b)))?;
    if off(&closest) <= reach {
        return Some(closest);
    }
    let is_inside = x >= frame.x - reach
        && x <= frame.x + frame.w + reach
        && y >= frame.y - reach
        && y <= frame.y + frame.h + reach;
    // All of a side can be dragged, not only the handle in the middle.
    let near = |at: f64, start: f64, length: f64| {
        if (at - start).abs() <= reach / 2.0 {
            -1
        } else if (at - start - length).abs() <= reach / 2.0 {
            1
        } else {
            0
        }
    };
    is_inside.then(|| (near(x, frame.x, frame.w), near(y, frame.y, frame.h)))
}

/// Where the parts of a clip are that show it cropped and turned, from the outside to the inside
#[derive(Debug, Clone, Copy, PartialEq)]
struct Places {
    /// What is seen, in the stage
    window: Rect,
    /// The part of the picture that is seen before it is turned, in that
    part: Rect,
    /// The whole picture, in that
    whole: Rect,
}

fn places(window: Rect, part: Rect, turn: Turn, size: (f64, f64)) -> Places {
    let shown = turn.size((part.w, part.h));
    let scale = window.w / shown.0.max(1.0);
    let (w, h) = (part.w * scale, part.h * scale);
    // It turns around its middle.
    let inside = Rect::new((window.w - w) / 2.0, (window.h - h) / 2.0, w, h);
    let whole = Rect::new(-part.x, -part.y, size.0, size.1).times(scale);
    Places {
        window,
        part: inside,
        whole,
    }
}

fn at(rect: Rect) -> [Prop; 4] {
    let pixels = |name: &str, value: f64| val(name, format!("{value:.2}"));
    [
        pixels("left", rect.x),
        pixels("top", rect.y),
        pixels("width", rect.w),
        pixels("height", rect.h),
    ]
}

fn view_at(id: &str, class: &str, rect: Rect, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let mut props = vec![val("class", class)];
    props.extend(at(rect));
    page.put_with("view", id, &props, inside);
}

// -- The window -------------------------------------------------------------------------------

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Video Editor"),
        val("app-id", APP),
        val("width", "1080"),
        val("height", "700"),
        // What it can do is in its menus.
        val("menus", "bar"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "460"),
    ];
    let body = [
        val(
            "class",
            "relative w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
        ),
        val("events", "keydown, resize, dragover capture"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.view("middle", "w-full flex-1 min-h-0 flex-row", |page| {
                let stage = [
                    val("class", "relative flex-1 min-w-0 h-full overflow-clip"),
                    val("events", "resize"),
                ];
                page.put_with("view", "stage", &stage, |_| ());
                page.scroll("details", "hidden", "", |_| ());
            });
            page.view("notes", "w-full flex-col shrink-0", |_| ());
            page.view("bottom", "hidden", bottom);
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// The timeline and what is above it
fn bottom(page: &mut Page) {
    let class = "w-full shrink-0 flex-row items-center gap-3 px-3 py-2";
    page.view("controls", class, |page| {
        page.view(
            "time",
            "flex-1 min-w-0 flex-row gap-1.5 items-baseline",
            |page| {
                let class = "text-sm font-medium text-fg tabular-nums";
                page.text("time-now", "0:00.00", class);
                let class = "text-xs text-fg-muted tabular-nums";
                page.text("time-all", "", class);
            },
        );
    });
    let timeline = [
        val(
            "class",
            "relative w-full shrink-0 overflow-clip bg-raised border-t border-line-faint",
        ),
        val(
            "events",
            "resize, pointerdown, pointermove, pointerup, pointercancel, scroll, pinch, \
             dragover capture",
        ),
    ];
    page.put_with("view", "timeline", &timeline, |page| {
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        page.view("marks", class, |_| ());
        page.view("rail", "absolute left-0 top-0 w-full h-full", |_| ());
        let class = "absolute top-0 w-[2px] -ml-px h-full bg-accent pointer-events-none";
        page.view("head", class, |page| {
            let class = "absolute top-0 -left-[4px] w-[10px] h-[10px] rounded-full bg-accent";
            page.view("knob", class, |_| ());
        });
        page.view("scrolled", "hidden", |_| ());
    });
}

/// Bring everything to how it is now.
pub fn all(app: &mut App, page: &mut Page) {
    let mut drawn = take(&mut app.parts);
    app.pictures.begin();
    let title = match &app.file {
        Some(file) => file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        None if app.project.is_empty() => "Video Editor".to_owned(),
        None => "New Project".to_owned(),
    };
    let path = app.file.as_ref().map(|f| f.to_string_lossy());
    let path = val("path", path.unwrap_or_default());
    page.patch("app-window", "w", &[val("title", title), path]);
    drawn.bar.update_in("toolbar", "bar-top", bar(app), page);
    drawn.menus.update_in("menu", "bar", menus(app), page);
    middle(app, &mut drawn, page);
    drawn.notes.update("notes", notes(app), page);
    lower(app, &mut drawn, page);
    match app.sheet {
        Some(Sheet::Export) => {
            drawn.sheet.update("sheet-rows", export_rows(app), page);
            let buttons = export_buttons(app);
            drawn.buttons.update("sheet-buttons", buttons, page);
        }
        Some(Sheet::Unsaved) | None => {}
    }
    app.parts = drawn;
    moved(app, page);
}

/// What changes all the time while it plays
pub fn moved(app: &App, page: &mut Page) {
    let length = app.project.length();
    let position = app.preview.position;
    page.patch("text", "time-now", &[val("content", position.show())]);
    let x = app.timeline.x(position, length) - app.timeline.offset;
    page.patch("view", "head", &[val("left", format!("{x:.1}"))]);
    if let Some((slot, clip)) = seen(app) {
        let start = app.project.start(clip.id).unwrap_or_default();
        let strength = clip.strength(position - start);
        let volume = [val("volume", volume(clip.volume, strength))];
        page.patch("media-view", &format!("media-{}", slot.number), &volume);
        if has_fade(app, clip) {
            let dark = format!("{:.3}", 1.0 - strength);
            page.patch("view", "fade", &[val("opacity", dark)]);
        }
    }
    if let Some(track) = &app.preview.track {
        let plays = app.preview.is_track_heard().to_string();
        page.patch(
            "media-view",
            &format!("media-{}", track.number),
            &[val("playing", plays)],
        );
    }
}

/// What the media daemon gets, which plays nothing louder than it is
fn volume(percent: i64, strength: f64) -> String {
    format!("{:.3}", (percent as f64 / 100.0 * strength).clamp(0.0, 1.0))
}

/// The clip that is seen, and what plays it
fn seen(app: &App) -> Option<(&Slot, &Clip)> {
    let slot = app.preview.now.as_ref()?;
    Some((slot, app.project.get(slot.clip)?))
}

fn is_cropped(app: &App, clip: &Clip) -> bool {
    app.cropping.as_ref().is_some_and(|c| c.clip == clip.id)
}

fn has_fade(app: &App, clip: &Clip) -> bool {
    let has_picture = app.media(clip).is_some_and(|m| m.video.is_some());
    has_picture && !is_cropped(app, clip) && (clip.fade_in.0 > 0 || clip.fade_out.0 > 0)
}

// -- Small things -----------------------------------------------------------------------------

fn button(name: &str, label: &str, variant: &str, is_disabled: bool) -> Part {
    let mut props = vec![val("label", label), val("variant", variant)];
    flag_if(&mut props, "disabled", is_disabled);
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

/// A choice: names and labels
fn options<'a>(all: impl IntoIterator<Item = (String, &'a str)>) -> String {
    let line = |(name, label): (String, &str)| {
        // A line for each
        let label: String = label
            .chars()
            .map(|c| if c.is_control() || c == '=' { ' ' } else { c })
            .collect();
        format!("{name}={label}")
    };
    all.into_iter().map(line).collect::<Vec<_>>().join("\n")
}

/// A label with something next to it
fn row(id: &str, label: &str, page: &mut Page, control: impl FnOnce(&mut Page)) {
    let class = "w-full flex-row items-center gap-2 shrink-0";
    page.view(&format!("row-{id}"), class, |page| {
        let class = "w-24 shrink-0 text-sm text-fg-muted";
        page.text(&format!("label-{id}"), label, class);
        control(page);
    });
}

fn select(id: &str, label: &str, options: &str, value: &str) -> Part {
    Part::new("view", format!("row-{id}"), |_, page| {
        row(id, label, page, |page| {
            let props = [
                val("options", options),
                val("value", value),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", id, &props);
        });
    })
}

fn switch(id: &str, label: &str, is_on: bool) -> Part {
    let mut props = vec![
        val("label", label),
        val("checked", is_on.to_string()),
        val("class", "w-full shrink-0"),
    ];
    // Something that is on or off for this app only
    props.push(val("size", "sm"));
    Part::new("switch", id, |id, page| page.put("switch", id, &props))
}

fn slider(
    id: &str,
    label: &str,
    (min, max, step): (i64, i64, i64),
    value: i64,
    says: &str,
) -> Part {
    Part::new("view", format!("row-{id}"), |_, page| {
        row(id, label, page, |page| {
            let props = [
                val("min", min.to_string()),
                val("max", max.to_string()),
                val("step", step.to_string()),
                val("value", value.to_string()),
                val("label", label),
                flag("plain"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("slider", id, &props);
            let class = "w-11 shrink-0 text-xs text-fg-muted text-right tabular-nums";
            page.text(&format!("says-{id}"), says, class);
        });
    })
}

/// A size of a file, for people
pub fn size(bytes: f64) -> String {
    let megabytes = bytes / 1e6;
    match megabytes {
        ..0.95 => format!("{:.0} KB", (bytes / 1000.0).ceil()),
        ..100.0 => format!("{megabytes:.1} MB"),
        ..1000.0 => format!("{megabytes:.0} MB"),
        _ => format!("{:.1} GB", megabytes / 1000.0),
    }
}

// -- The toolbar and the menus -------------------------------------------------------------------

/// Whether something can be done now
fn is_possible(app: &App, name: &str) -> bool {
    let has_clips = !app.project.is_empty();
    let clip = app.current().and_then(|id| app.project.get(id));
    let has_picture = clip.is_some_and(|c| app.media(c).is_some_and(|m| m.video.is_some()));
    match name {
        "undo" => app.history.can_undo() || app.cropping.is_some(),
        "redo" => app.history.can_redo(),
        "crop" | "left" | "right" | "mirror" | "flip" => has_picture,
        "find" => app
            .project
            .paths()
            .iter()
            .any(|p| !app.library.contains_key(p)),
        "no-sound" => app.project.sound.is_some(),
        "export" | "export-sound" => has_clips && app.running.is_none() && app.reading == 0,
        "share" | "share-it" => app.exported.is_some(),
        "all" | "smaller" => has_clips && !app.timeline.is_whole(app.project.length()),
        "new" | "open" | "add" | "close" | "details" | "toolbar" => true,
        _ => has_clips,
    }
}

fn bar(app: &App) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, is_selected: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "selected", is_selected);
        flag_if(&mut props, "disabled", !is_possible(app, name));
        // What one needs for each video stays longer than what is only sometimes useful.
        let priority = match name {
            "export" => Some("2"),
            "split" | "details" => Some("1"),
            "redo" | "crop" => Some("-1"),
            _ => None,
        };
        props.extend(
            priority
                .filter(|_| app.is_narrow())
                .map(|p| val("priority", p)),
        );
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let space = match &app.file {
        Some(file) => Part::new("toolbar-item", "title", |id, page| {
            let props = [
                val("label", "Title"),
                val("min-width", "90"),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", id, &props, |page| {
                let path = val("path", file.to_string_lossy());
                page.put("document-title", "document", &[path, val("window", "w")]);
            });
        }),
        None => Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
    };
    if app.is_narrow() && app.project.is_empty() && app.file.is_none() {
        // There is nothing to change yet, and hardly space for what one can do now.
        let add = icon("add", "sf:plus fd:list-add", "Add Videos or Audio", false);
        return vec![space, add];
    }
    let details = "sf:slider.horizontal.3 fd:preferences-other";
    vec![
        space,
        icon("add", "sf:plus fd:list-add", "Add Videos or Audio", false),
        icon(
            "undo",
            "sf:arrow.uturn.backward fd:edit-undo",
            "Undo",
            false,
        ),
        icon("redo", "sf:arrow.uturn.forward fd:edit-redo", "Redo", false),
        icon(
            "split",
            "sf:scissors fd:edit-cut",
            "Split at Playhead",
            false,
        ),
        icon("delete", "sf:trash fd:edit-delete", "Delete Clip", false),
        icon(
            "crop",
            "sf:crop fd:transform-crop",
            "Crop",
            app.cropping.is_some(),
        ),
        icon("details", details, "Details", app.has_details),
        icon(
            "export",
            "sf:arrow.up.doc fd:document-export fd:document-save-as",
            "Export",
            false,
        ),
        share::button("do-share", is_possible(app, "share")),
    ]
}

fn menus(app: &App) -> Vec<Part> {
    let clip = app.current().and_then(|id| app.project.get(id));
    let checked = |name: &str| match name {
        "mute" => Some(clip.is_some_and(|c| c.is_mute)),
        "own-sound" => Some(app.project.has_own_sound),
        "details" => Some(app.has_details),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    if let Some(is_on) = checked(name) {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !is_possible(app, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

// -- The picture ---------------------------------------------------------------------------------

fn middle(app: &App, drawn: &mut Drawn, page: &mut Page) {
    let has_details = !app.project.is_empty() && (app.has_details || app.cropping.is_some());
    // The frame of a crop is on the picture, so both have to be there.
    let (middle, stage, details) = match (app.is_narrow(), has_details, app.cropping.is_some()) {
        (true, _, true) => (
            "w-full flex-1 min-h-0 flex-col",
            "relative w-full flex-1 min-h-0 overflow-clip",
            "w-full h-[190px] shrink-0 border-t border-line-faint",
        ),
        (true, true, false) => (
            "w-full flex-1 min-h-0 flex-row",
            "hidden",
            "flex-1 min-w-0 h-full",
        ),
        (false, true, _) => (
            "w-full flex-1 min-h-0 flex-row",
            "relative flex-1 min-w-0 h-full overflow-clip",
            "w-[290px] h-full shrink-0 border-l border-line-faint",
        ),
        (_, false, _) => (
            "w-full flex-1 min-h-0 flex-row",
            "relative flex-1 min-w-0 h-full overflow-clip",
            "hidden",
        ),
    };
    page.patch("view", "middle", &[val("class", middle)]);
    page.patch("view", "stage", &[val("class", stage)]);
    let inside = match app.is_narrow() && app.cropping.is_some() {
        true => "flex-col gap-3 p-3",
        false => "flex-col gap-3 p-4",
    };
    page.patch_scroll("details", details, inside);
    drawn.stage.update("stage", self::stage(app), page);
    let rows = match (has_details, app.cropping.is_some()) {
        (false, _) => Vec::new(),
        (true, true) => crop_rows(app),
        (true, false) => detail_rows(app),
    };
    drawn.details.update("details", rows, page);
}

/// Where the video is that all clips are parts of
fn canvas(app: &App) -> Rect {
    let (w, h) = app.project.canvas(&app.library);
    fit((f64::from(w), f64::from(h)), app.space)
}

fn stage(app: &App) -> Vec<Part> {
    if app.project.is_empty() {
        return vec![empty(app)];
    }
    let mut all = Vec::new();
    let has_picture = app.project.has_picture(&app.library);
    if has_picture && app.cropping.is_none() {
        let canvas = canvas(app);
        // What isn't filled is black in the result, too.
        all.push(Part::new("view", "canvas", |id, page| {
            let class = "absolute bg-black pointer-events-none";
            view_at(id, class, canvas, page, |_| ());
        }));
    }
    let slots = [(&app.preview.now, true), (&app.preview.next, false)];
    let mut slots: Vec<_> = slots
        .into_iter()
        .filter_map(|(slot, is_now)| Some((slot.as_ref()?, is_now)))
        .collect();
    slots.sort_by_key(|(slot, _)| slot.number);
    for (slot, is_now) in slots {
        all.push(film(app, slot, is_now));
    }
    all.extend(added(app));
    if let Some((_, clip)) = seen(app)
        && has_fade(app, clip)
        && let Some(size) = app.media(clip).and_then(Media::size)
    {
        let window = window_of(app, clip, size);
        all.push(Part::new("view", "fade", |id, page| {
            let class = "absolute bg-black pointer-events-none";
            view_at(id, class, window, page, |_| ());
        }));
    }
    all.extend(frame(app));
    all.extend(instead(app, has_picture));
    all
}

/// Where a clip is in the stage
fn window_of(app: &App, clip: &Clip, size: (f64, f64)) -> Rect {
    if is_cropped(app, clip) {
        return crop_place(clip.turn.size(size), app.space);
    }
    let canvas = canvas(app);
    let inside = fit(clip.shown(size), (canvas.w, canvas.h));
    Rect {
        x: canvas.x + inside.x,
        y: canvas.y + inside.y,
        ..inside
    }
}

/// What plays a clip, cropped and turned as in the result
fn film(app: &App, slot: &Slot, is_now: bool) -> Part {
    let number = slot.number;
    let clip = app.project.get(slot.clip);
    let size = clip.and_then(|c| app.media(c)?.size());
    let mut media = vec![
        val("path", slot.path.to_string_lossy()),
        val("position", format!("{:.4}", slot.begin.seconds())),
        val("events", "state,position"),
        val("playing", (is_now && app.preview.is_running()).to_string()),
        val("class", "w-full h-full"),
    ];
    if let Some(clip) = clip {
        media.push(val("speed", format!("{:.4}", app.preview.speed(clip))));
        media.push(val("volume", volume(clip.volume, 1.0)));
        flag_if(
            &mut media,
            "muted",
            clip.is_mute || !app.project.has_own_sound,
        );
    }
    let hidden = if is_now { "" } else { "invisible" };
    Part::new("view", format!("film-{number}"), |id, page| {
        let play = |page: &mut Page| page.put("media-view", &format!("media-{number}"), &media);
        let (Some(clip), Some(size)) = (clip, size) else {
            // There is only something to hear, or it isn't needed now.
            let class = "absolute left-0 top-0 w-1 h-1 overflow-clip invisible";
            return page.view(id, class, |page| {
                page.view(&format!("turned-{number}"), "w-full h-full", |page| {
                    page.view(&format!("moved-{number}"), "w-full h-full", play);
                });
            });
        };
        let part = match is_cropped(app, clip) {
            true => Rect::whole(size),
            false => clip.part(size),
        };
        let places = places(window_of(app, clip, size), part, clip.turn, size);
        let class = format!("absolute overflow-clip pointer-events-none {hidden}");
        view_at(id, class.trim_end(), places.window, page, |page| {
            let mut turned = vec![val("class", "absolute overflow-clip")];
            turned.extend(at(places.part));
            let degrees = u32::from(clip.turn.quarters) * 90;
            turned.push(val("rotate", degrees.to_string()));
            let mirrored = if clip.turn.is_mirrored { "-1" } else { "1" };
            turned.push(val("scale-x", mirrored));
            page.put_with("view", &format!("turned-{number}"), &turned, |page| {
                let id = format!("moved-{number}");
                view_at(&id, "absolute", places.whole, page, play);
            });
        });
    })
}

/// The sound that was added, which has nothing to show
fn added(app: &App) -> Option<Part> {
    let track = app.preview.track.as_ref()?;
    let loud = app.project.sound.as_ref().map_or(100, |s| s.volume);
    // It goes as fast as everything else while someone looks for something.
    let pace = seen(app).map_or(1.0, |(_, clip)| {
        app.preview.speed(clip) * 100.0 / clip.speed as f64
    });
    let media = [
        val("path", track.path.to_string_lossy()),
        val("events", "state,position"),
        val("playing", app.preview.is_track_heard().to_string()),
        val("speed", format!("{pace:.4}")),
        val("volume", volume(loud, 1.0)),
        val("class", "w-full h-full"),
    ];
    Some(Part::new("view", "added", |id, page| {
        let class = "absolute left-0 top-0 w-1 h-1 overflow-clip invisible";
        page.view(id, class, |page| {
            page.put("media-view", &format!("media-{}", track.number), &media);
        });
    }))
}

/// The frame of a crop, with its handles, and what is dark around it
fn frame(app: &App) -> Option<Part> {
    let cropping = app.cropping.as_ref()?;
    let size = app.crop_size()?;
    let place = crop_place(size, app.space);
    let scale = place.w / size.0.max(1.0);
    let frame = cropping.frame.times(scale);
    let (right, bottom) = (frame.x + frame.w, frame.y + frame.h);
    let outside = [
        Rect::new(0.0, 0.0, place.w, frame.y),
        Rect::new(0.0, bottom, place.w, place.h - bottom),
        Rect::new(0.0, frame.y, frame.x, frame.h),
        Rect::new(right, frame.y, place.w - right, frame.h),
    ];
    Some(Part::new("view", "crop", |id, page| {
        let events = "pointerdown, pointermove, pointerup, pointercancel";
        let mut props = vec![
            val("class", "absolute"),
            val("events", events),
            val("cursor", "move"),
        ];
        props.extend(at(place));
        page.put_with("view", id, &props, |page| {
            for (i, rect) in outside.into_iter().enumerate() {
                let rect = Rect {
                    w: rect.w.max(0.0),
                    h: rect.h.max(0.0),
                    ..rect
                };
                let class = "absolute bg-black/60";
                view_at(&format!("outside-{i}"), class, rect, page, |_| ());
            }
            let class = "absolute border-2 border-white";
            view_at("frame", class, frame, page, |page| {
                // Thirds, to have what matters where they cross
                for (i, look) in [
                    "left-[33.33%] top-0 w-px h-full",
                    "left-[66.66%] top-0 w-px h-full",
                    "top-[33.33%] left-0 h-px w-full",
                    "top-[66.66%] left-0 h-px w-full",
                ]
                .into_iter()
                .enumerate()
                {
                    let class = format!("absolute bg-white/40 {look}");
                    page.view(&format!("third-{i}"), &class, |_| ());
                }
            });
            for (i, (across, down)) in HANDLES.into_iter().enumerate() {
                let middle = |side: i8, start: f64, length: f64| {
                    start + length * f64::from(side + 1) / 2.0 - 6.0
                };
                let rect = Rect::new(
                    middle(across, frame.x, frame.w),
                    middle(down, frame.y, frame.h),
                    12.0,
                    12.0,
                );
                let cursor = match (across, down) {
                    (0, _) => "ns-resize",
                    (_, 0) => "ew-resize",
                    (a, b) if a == b => "nwse-resize",
                    _ => "nesw-resize",
                };
                let class = "absolute rounded-full bg-white border border-black/40";
                let mut props = vec![val("class", class), val("cursor", cursor)];
                props.extend(at(rect));
                page.put_with("view", &format!("handle-{i}"), &props, |_| ());
            }
        });
    }))
}

/// What is there if there is no picture, or none can be shown
fn instead(app: &App, has_picture: bool) -> Option<Part> {
    let (_, clip, _) = app.project.at(app.preview.position)?;
    let error = app.preview.now.as_ref().map_or("", |s| &*s.error);
    let is_missing = app.media(clip).is_none();
    let has_none = app.media(clip).is_some_and(|m| m.video.is_none());
    let (icon, title, note) = if is_missing && app.reading == 0 {
        let title = format!("“{}” can’t be found", shorten(&name_of(&clip.path), 40));
        let note = "The file may have been moved, renamed or deleted, or can’t be read.".to_owned();
        ("sf:questionmark.folder fd:dialog-question", title, note)
    } else if !error.is_empty() {
        let title = "Preview unavailable".to_owned();
        let note = format!("{} You may still be able to export it.", ended(error));
        ("sf:exclamationmark.triangle fd:dialog-warning", title, note)
    } else if has_none && has_picture {
        let title = "Audio only".to_owned();
        let note = "The picture is black here.".to_owned();
        ("sf:music.note fd:audio-x-generic", title, note)
    } else if has_none {
        let title = cut(&name_of(&clip.path), 60);
        ("sf:music.note fd:audio-x-generic", title, String::new())
    } else {
        return None;
    };
    // It is on what is black, or on the window.
    let on_black = has_picture && app.cropping.is_none();
    let (color, muted) = match on_black {
        true => ("text-white", "text-white/70"),
        false => ("text-fg", "text-fg-muted"),
    };
    Some(Part::new("view", "instead", |id, page| {
        let class =
            "absolute left-0 top-0 w-full h-full flex-col items-center justify-center gap-2 p-6";
        page.view(id, class, |page| {
            let props = [val("name", icon), val("size", "48"), val("class", color)];
            page.put("icon", "instead-icon", &props);
            let class = format!("text-base font-semibold text-center {color}");
            page.text("instead-title", &title, &class);
            if !note.is_empty() {
                let class = format!("text-sm text-center max-w-sm {muted}");
                page.text("instead-note", &note, &class);
            }
            if is_missing {
                button("find", "Locate…", "default", false).draw(page);
            }
        });
    }))
}

/// With a full stop, as something comes after it
fn ended(text: &str) -> String {
    let text = text.trim_end();
    match text.ends_with(['.', '!', '?']) {
        true => text.to_owned(),
        false => format!("{text}."),
    }
}

fn empty(app: &App) -> Part {
    let is_reading = app.reading > 0;
    let is_wanted = app.drop_at.is_some();
    Part::new("view", "empty", |id, page| {
        let class = "absolute left-0 top-0 w-full h-full p-4";
        page.view(id, class, |page| {
            let look = if is_wanted { "bg-selected" } else { "" };
            let class = format!(
                "w-full h-full flex-col items-center justify-center gap-3 rounded-card {look}"
            );
            page.view("empty-box", class.trim_end(), |page| {
                let icon = [
                    val("name", "sf:film fd:video-x-generic"),
                    val("size", "64"),
                    val("class", "opacity-60"),
                ];
                page.put("icon", "empty-icon", &icon);
                let title = if is_reading {
                    "Opening…"
                } else if device::is_phone("w") {
                    "No Videos"
                } else {
                    "Drop videos here"
                };
                let class = "text-lg font-semibold text-fg text-center";
                page.text("empty-title", title, class);
                let note = "Cut, combine and crop videos, and convert them to other formats. \
                            The original files aren’t changed.";
                let class = "text-sm text-fg-muted text-center max-w-sm";
                page.text("empty-note", note, class);
                page.view(
                    "empty-buttons",
                    "flex-row flex-wrap justify-center gap-2",
                    |page| {
                        let props = [val("label", "Add Videos…"), val("variant", "primary")];
                        page.put("button", "do-add-first", &props);
                        button("open", "Open Project…", "default", false).draw(page);
                    },
                );
            });
        });
    })
}

// -- What there is to change -------------------------------------------------------------------

fn crop_rows(app: &App) -> Vec<Part> {
    let Some((cropping, size)) = app.cropping.as_ref().zip(app.crop_size()) else {
        return Vec::new();
    };
    let ratios = options(RATIOS.map(|(name, label)| (name.to_owned(), label)));
    let frame = cropping.frame.rounded(size);
    let pixels = format!("{:.0} × {:.0} pixels", frame.w, frame.h);
    let mut rows = vec![
        text(
            "details-title",
            "Crop",
            "text-sm font-semibold text-fg shrink-0",
        ),
        select("ratio", "Aspect ratio", &ratios, &cropping.ratio),
        text(
            "crop-size",
            &pixels,
            "text-xs text-fg-muted tabular-nums shrink-0",
        ),
    ];
    rows.push(Part::new("view", "crop-buttons", |id, page| {
        page.view(id, "w-full flex-row flex-wrap gap-2 shrink-0", |page| {
            button("crop-done", "Done", "primary", false).draw(page);
            button("crop-cancel", "Cancel", "default", false).draw(page);
            button("crop-reset", "Reset", "default", false).draw(page);
            if app.project.clips.len() > 1 {
                button("crop-all", "Apply to All Clips", "default", false).draw(page);
            }
        });
    }));
    rows
}

fn title(id: &str, label: &str) -> Part {
    let class = "text-sm font-semibold text-fg truncate w-full shrink-0";
    text(id, label, class)
}

fn note(id: &str, label: &str) -> Part {
    let class = "text-xs text-fg-muted w-full break-words shrink-0";
    text(id, label, class)
}

fn detail_rows(app: &App) -> Vec<Part> {
    let clip = app.current().and_then(|id| app.project.get(id));
    let mut rows = clip.map_or(Vec::new(), |clip| clip_rows(app, clip));
    rows.push(Part::new("view", "details-line", |id, page| {
        page.view(id, "w-full h-px bg-line-faint shrink-0 my-1", |_| ());
    }));
    rows.extend(sound_rows(app));
    rows
}

fn about(app: &App, clip: &Clip) -> String {
    let mut about = vec![clip.length().show()];
    let media = app.media(clip);
    if let Some(video) = media.and_then(|m| m.video.as_ref()) {
        let (w, h) = clip.shown((f64::from(video.size.0), f64::from(video.size.1)));
        about.push(format!("{w:.0} × {h:.0}"));
        about.push(format!("{} fps", video.rate.show()));
    }
    about.join(" · ")
}

fn clip_rows(app: &App, clip: &Clip) -> Vec<Part> {
    let media = app.media(clip);
    let has_picture = media.is_some_and(|m| m.video.is_some());
    let audios = media.map_or(&[][..], |m| &m.audios[..]);
    let mut rows = vec![
        title("details-title", &name_of(&clip.path)),
        note("details-about", &about(app, clip)),
    ];
    if has_picture {
        rows.push(Part::new("view", "turns", |id, page| {
            page.view(
                id,
                "w-full flex-row flex-wrap items-center gap-2 shrink-0",
                |page| {
                    page.put_with("button-group", "turn", &[], |page| {
                        for (name, icon, label) in [
                            (
                                "left",
                                "sf:rotate.left fd:object-rotate-left",
                                "Rotate Left",
                            ),
                            (
                                "right",
                                "sf:rotate.right fd:object-rotate-right",
                                "Rotate Right",
                            ),
                            (
                                "mirror",
                                "sf:arrow.left.and.right.righttriangle.left.righttriangle.right \
                             fd:object-flip-horizontal",
                                "Flip Horizontally",
                            ),
                            (
                                "flip",
                                "sf:arrow.up.and.down.righttriangle.up.righttriangle.down \
                             fd:object-flip-vertical",
                                "Flip Vertically",
                            ),
                        ] {
                            let props = [val("icon", icon), val("label", label)];
                            page.put("button", &format!("do-{name}"), &props);
                        }
                    });
                    let label = if clip.crop.is_some() {
                        "Change Crop…"
                    } else {
                        "Crop…"
                    };
                    // The one in the toolbar has the usual name.
                    page.put("button", "do-crop-here", &[val("label", label)]);
                },
            );
        }));
    }
    rows.push(speed(clip));
    if !audios.is_empty() {
        rows.push(switch("mute", "Clip audio", !clip.is_mute));
    }
    if !audios.is_empty() && !clip.is_mute {
        let says = format!("{}%", clip.volume);
        let range = (0, LOUDEST.min(200).max(clip.volume), 5);
        rows.push(slider("volume", "Volume", range, clip.volume, &says));
        if clip.volume > 100 {
            let text = "Volume above 100% can only be heard in the exported file.";
            rows.push(note("loud-note", text));
        }
    }
    if audios.len() > 1 {
        let tracks = audios
            .iter()
            .enumerate()
            .map(|(i, a)| (i.to_string(), &*a.label));
        rows.push(select(
            "track",
            "Audio track",
            &options(tracks),
            &clip.track.to_string(),
        ));
    }
    rows.push(fade("fade-in", "Fade in", clip.fade_in, clip));
    rows.push(fade("fade-out", "Fade out", clip.fade_out, clip));
    rows
}

fn speed(clip: &Clip) -> Part {
    let mut speeds = vec![25, 50, 75, 100, 125, 150, 200, 300, 400];
    if !speeds.contains(&clip.speed) {
        speeds.push(clip.speed);
        speeds.sort_unstable();
    }
    let label = |s: i64| match s {
        100 => "Normal".to_owned(),
        _ => format!("{} ×", s as f64 / 100.0),
    };
    let labels: Vec<_> = speeds.iter().map(|s| (s.to_string(), label(*s))).collect();
    let all = labels.iter().map(|(s, label)| (s.clone(), &**label));
    select("speed", "Speed", &options(all), &clip.speed.to_string())
}

fn fade(id: &str, label: &str, length: Time, clip: &Clip) -> Part {
    let most = clip.length().seconds().min(10.0);
    Part::new("view", format!("row-{id}"), |_, page| {
        row(id, label, page, |page| {
            let props = [
                val("min", "0"),
                val("max", format!("{most:.1}")),
                val("step", "0.5"),
                val("value", format!("{:.1}", length.seconds())),
                val("unit", " s"),
            ];
            page.put("stepper", id, &props);
        });
    })
}

fn sound_rows(app: &App) -> Vec<Part> {
    let mut rows = vec![
        title("sound-title", "Project audio"),
        switch("own-sound", "Original Audio", app.project.has_own_sound),
    ];
    if let Some(sound) = &app.project.sound {
        rows.push(note("sound-name", &name_of(&sound.path)));
        let says = format!("{}%", sound.volume);
        let range = (0, LOUDEST.min(200).max(sound.volume), 5);
        rows.push(slider("added-volume", "Volume", range, sound.volume, &says));
    }
    let is_there = app.project.sound.is_some();
    let can_save = is_possible(app, "export-sound");
    rows.push(Part::new("view", "sound-buttons", |id, page| {
        page.view(id, "w-full flex-row flex-wrap gap-2 shrink-0", |page| {
            let label = if is_there {
                "Replace…"
            } else {
                "Add Audio…"
            };
            button("sound", label, "default", false).draw(page);
            if is_there {
                button("no-sound", "Remove", "default", false).draw(page);
            }
            button("export-sound", "Export Audio…", "default", !can_save).draw(page);
        });
    }));
    rows
}

// -- Messages ------------------------------------------------------------------------------------

/// A line above the timeline that says something
fn message(id: &'static str, icon: &str, words: &str, buttons: Vec<Part>) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full flex-row items-center gap-3 px-3 py-2 shrink-0 bg-raised border-t \
                     border-line-faint";
        page.view(id, class, |page| {
            let icon = [
                val("name", icon),
                val("size", "20"),
                val("class", "shrink-0"),
            ];
            page.put("icon", &format!("{id}-icon"), &icon);
            let class = "flex-1 min-w-0 text-sm text-fg break-words";
            page.text(&format!("{id}-text"), words, class);
            buttons.into_iter().for_each(|b| b.draw(page));
        });
    })
}

fn notes(app: &App) -> Vec<Part> {
    const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";
    let mut all = Vec::new();
    if app.abilities == Some(Err(MISSING.to_owned())) {
        let shown = app.installer.shown();
        all.push(Part::new("view", "no-ffmpeg", |id, page| {
            let class = "w-full flex-col items-center gap-2 p-4 shrink-0 bg-raised border-t \
                         border-line-faint";
            page.view(id, class, |page| shown.draw("", page));
        }));
    } else if let Some(Err(e)) = &app.abilities {
        let again = button("look-again", "Try Again", "default", false);
        all.push(message("no-ffmpeg", WARNING, e, vec![again]));
    }
    if !app.problem.is_empty() {
        let hide = button("hide-problem", "OK", "default", false);
        all.push(message("problem", WARNING, &app.problem, vec![hide]));
    }
    if app.reading > 0 && !app.project.is_empty() {
        let icon = "sf:hourglass fd:content-loading";
        all.push(message("reading", icon, "Reading files…", Vec::new()));
    }
    all.extend(progress(app));
    if let Some(finished) = &app.finished {
        let name = shorten(&name_of(&finished.path), 50);
        let words = format!("Exported “{name}” ({})", size(finished.bytes as f64));
        let buttons = vec![
            button("watch", "Play", "default", false),
            button("show", "Show in Files", "default", false),
            button("share-it", share::LABEL, "default", false),
            button("hide-finished", "OK", "default", false),
        ];
        let icon = "sf:checkmark.circle fd:emblem-default";
        all.push(message("finished", icon, &words, buttons));
    }
    all
}

fn progress(app: &App) -> Option<Part> {
    let running = app.running.as_ref()?;
    let label = format!("Exporting “{}”", shorten(&name_of(&running.to), 40));
    Some(Part::new("view", "progress", |id, page| {
        let class = "w-full flex-row items-center gap-3 px-3 py-2 shrink-0 bg-raised border-t \
                     border-line-faint";
        page.view(id, class, |page| {
            let mut props = vec![
                val("label", label),
                val("detail", format!("{:.0}%", running.share * 100.0)),
                val("class", "flex-1 min-w-0"),
            ];
            // Until something is known, it only moves.
            if running.share > 0.0 {
                props.push(val("value", format!("{:.3}", running.share)));
            }
            props.extend(running.is_paused.then(|| val("state", "paused")));
            page.put("progress-bar", "progress-bar", &props);
            match running.is_paused {
                true => button("go-on", "Resume", "default", false).draw(page),
                false => button("hold", "Pause", "default", false).draw(page),
            }
            button("cancel", "Cancel", "default", false).draw(page);
        });
    }))
}

// -- The timeline ---------------------------------------------------------------------------------

fn lower(app: &mut App, drawn: &mut Drawn, page: &mut Page) {
    if app.project.is_empty() {
        page.patch("view", "bottom", &[val("class", "hidden")]);
        drawn.rail.update("rail", Vec::new(), page);
        app.queue.set(Vec::new());
        return;
    }
    let length = app.project.length();
    page.patch(
        "view",
        "bottom",
        &[val("class", "w-full flex-col shrink-0 pb-safe")],
    );
    let all = format!("/ {}", length.show());
    page.patch("text", "time-all", &[val("content", all)]);
    drawn.controls.update("controls", controls(app), page);
    let sound = if app.project.sound.is_some() {
        SOUND + GAP
    } else {
        0.0
    };
    let height = RULER + TRACK + GAP + sound + SCROLL;
    page.patch("view", "timeline", &[val("height", height.to_string())]);
    let left = [val("left", format!("{:.1}", -app.timeline.offset))];
    page.patch("view", "marks", &left);
    page.patch("view", "rail", &left);
    drawn.marks.update("marks", marks(app), page);
    let mut wanted = Vec::new();
    let rail = rail(app, &mut wanted);
    drawn.rail.update("rail", rail, page);
    app.queue.set(wanted);
    let bar = match app.timeline.bar(length) {
        Some((from, size)) => format!(
            "absolute bottom-[2px] left-[{:.2}%] w-[{:.2}%] h-[4px] rounded-full bg-fg/30 \
             pointer-events-none",
            from * 100.0,
            size * 100.0
        ),
        None => "hidden".to_owned(),
    };
    page.patch("view", "scrolled", &[val("class", bar)]);
}

/// Buttons to play, and to show more or less of the timeline
fn controls(app: &App) -> Vec<Part> {
    let play = match app.preview.is_playing {
        true => ("play", "sf:pause.fill fd:media-playback-pause", "Pause"),
        false => ("play", "sf:play.fill fd:media-playback-start", "Play"),
    };
    let group = |id: &'static str, all: Vec<(&str, &str, &str)>| {
        Part::new("button-group", id, |id, page| {
            page.put_with("button-group", id, &[val("class", "shrink-0")], |page| {
                for (name, icon, label) in all {
                    let props = [val("icon", icon), val("label", label)];
                    page.put("button", &format!("do-{name}"), &props);
                }
            });
        })
    };
    let playing = vec![
        (
            "previous",
            "sf:backward.end.fill fd:media-skip-backward",
            "Previous Cut",
        ),
        play,
        (
            "next",
            "sf:forward.end.fill fd:media-skip-forward",
            "Next Cut",
        ),
    ];
    let zooming = vec![
        (
            "smaller",
            "sf:minus.magnifyingglass fd:zoom-out",
            "Zoom Out",
        ),
        ("larger", "sf:plus.magnifyingglass fd:zoom-in", "Zoom In"),
    ];
    // How fast it goes, if someone looks for something
    let shuttle = app.preview.shuttle;
    let shuttle = match shuttle {
        0 | 1 => String::new(),
        _ => format!("{shuttle} ×"),
    };
    vec![
        group("playing", playing),
        Part::new("view", "zoom-side", |id, page| {
            let class = "flex-1 min-w-0 flex-row items-center justify-end gap-3";
            page.view(id, class, |page| {
                let class = "text-xs text-fg-muted tabular-nums";
                page.text("shuttle", &shuttle, class);
                group("zooming", zooming).draw(page);
            });
        }),
    ]
}

fn marks(app: &App) -> Vec<Part> {
    let marks = app.timeline.marks(app.project.length());
    let marks = marks.into_iter().enumerate().map(|(i, (label, x))| {
        Part::new("view", format!("mark-{i}"), |id, page| {
            let class = "absolute top-0 h-[22px] flex-row items-center pl-1 border-l border-line";
            let props = [val("class", class), val("left", format!("{x:.1}"))];
            page.put_with("view", id, &props, |page| {
                let class = "text-[10px] text-fg-muted whitespace-nowrap tabular-nums";
                page.text(&format!("{id}-text"), &label, class);
            });
        })
    });
    marks.collect()
}

/// The clips, the sound that was added, and where something would be dropped
fn rail(app: &mut App, wanted: &mut Vec<Wanted>) -> Vec<Part> {
    let length = app.project.length();
    let timeline = app.timeline;
    let mut all = Vec::new();
    let clips: Vec<(Time, Clip)> = app
        .project
        .starts()
        .map(|(start, clip)| (start, clip.clone()))
        .collect();
    let mut last = MARGIN;
    let mut line = None;
    for (i, (start, clip)) in clips.iter().enumerate() {
        let left = timeline.x(*start, length);
        let right = timeline.x(*start + clip.length(), length);
        if app.drop_at == Some(i) {
            line = Some(left);
        }
        last = right;
        let is_seen = right >= timeline.offset && left <= timeline.offset + timeline.width;
        if is_seen {
            all.push(piece(app, *start, clip, (left, right), wanted));
        }
    }
    all.extend(sound_piece(app));
    if app.drop_at.is_some() {
        let x = line.unwrap_or(last) - 2.0;
        all.push(Part::new("view", "drop-line", |id, page| {
            let class = "absolute rounded-full bg-accent pointer-events-none";
            let place = Rect::new(x, RULER - 3.0, 4.0, TRACK + 6.0);
            view_at(id, class, place, page, |_| ());
        }));
    }
    all
}

fn piece(
    app: &mut App,
    start: Time,
    clip: &Clip,
    (left, right): (f64, f64),
    wanted: &mut Vec<Wanted>,
) -> Part {
    let length = app.project.length();
    let scale = app.timeline.scale(length);
    let mut film: Vec<(f64, Option<Prop>)> = Vec::new();
    let mut film_width = 0.0;
    if let Some(media) = app.library.get(&clip.path).filter(|m| m.video.is_some()) {
        film_width = pictures::width(media);
        let seen = app
            .timeline
            .pictures(clip, start, length, (media, film_width));
        for (time, x) in seen {
            if !app.pictures.has(&clip.path, time) {
                wanted.push((clip.path.clone(), time));
            }
            // Until it is there, one that is close to it is better than none.
            let image = app.pictures.get(&clip.path, time);
            film.push((x, image.map(|i| i.prop("background-image"))));
        }
    }
    let is_missing = !app.library.contains_key(&clip.path);
    let is_chosen = app.chosen == Some(clip.id);
    let is_moved = matches!(app.held, Some(Held::Clip(id, _, Some(_))) if id == clip.id);
    let is_silent = clip.is_mute || !app.project.has_own_sound;
    let peaks = app.peaks.get(&(clip.path.clone(), clip.track));
    let has_film = !film.is_empty();
    // A hair between them, so that one can see where they were cut.
    let width = (right - left - 1.0).max(1.0);
    let id = clip.id;
    Part::new("view", format!("clip-{id}"), |view, page| {
        let look = match (is_chosen, is_moved) {
            (_, true) => "opacity-50",
            (true, _) => "ring-2 ring-accent",
            _ => "",
        };
        let color = if is_missing {
            "bg-danger/20"
        } else {
            "bg-control"
        };
        let class = format!("absolute rounded-[4px] overflow-clip {color} {look}");
        let place = Rect::new(left, RULER, width, TRACK);
        view_at(view, class.trim_end(), place, page, |page| {
            for (i, (x, image)) in film.into_iter().enumerate() {
                let mut props = vec![val("class", "absolute")];
                props.extend(at(Rect::new(x, 0.0, film_width, PICTURES)));
                props.extend(image);
                page.put("view", &format!("film-{id}-{i}"), &props);
            }
            let (top, height) = match has_film {
                true => (PICTURES, WAVE),
                false => (0.0, TRACK),
            };
            if let Some(peaks) = peaks {
                let color = if is_silent {
                    "bg-fg/15"
                } else {
                    "bg-accent/70"
                };
                let pieces = app.timeline.pieces(left, width);
                waves(
                    &format!("{id}"),
                    clip,
                    peaks,
                    pieces,
                    scale,
                    (top, height, color),
                    page,
                );
            }
            if width > 40.0 {
                name(&view.replace("clip", "name"), &name_of(&clip.path), page);
            }
            for (end, x) in [("start", 0.0), ("end", width - 5.0)] {
                let look = if is_chosen { "bg-accent" } else { "" };
                let class = format!("absolute {look}");
                let mut props = vec![val("class", class.trim_end()), val("cursor", "ew-resize")];
                props.extend(at(Rect::new(x, 0.0, 5.0, TRACK)));
                page.put("view", &format!("{end}-of-{id}"), &props);
            }
        });
    })
}

fn name(id: &str, name: &str, page: &mut Page) {
    // It is on pictures, whatever color they have.
    let class = "absolute left-[8px] top-[3px] max-w-[70%] px-1 rounded-[3px] bg-black/60 \
                 overflow-clip pointer-events-none";
    page.view(id, class, |page| {
        let class = "text-[10px] text-white truncate";
        page.text(&format!("{id}-text"), &shorten(name, 40), class);
    });
}

/// Bars that say how loud it is
fn waves(
    id: &str,
    clip: &Clip,
    peaks: &[u8],
    pieces: std::ops::Range<i64>,
    scale: f64,
    (top, height, color): (f64, f64, &str),
    page: &mut Page,
) {
    for n in pieces {
        let bars = bars(clip, peaks, n, scale);
        let place = Rect::new(n as f64 * PIECE, top, PIECE, height);
        let class = "absolute flex-row items-center pointer-events-none";
        view_at(&format!("wave-{id}-{n}"), class, place, page, |page| {
            for (i, bar) in bars.into_iter().enumerate() {
                let props = [
                    val("class", format!("shrink-0 mr-px rounded-full {color}")),
                    val("width", (BAR - 1.0).to_string()),
                    val("height", format!("{:.1}", (bar * (height - 4.0)).max(1.0))),
                ];
                page.put("view", &format!("bar-{id}-{n}-{i}"), &props);
            }
        });
    }
}

fn sound_piece(app: &App) -> Option<Part> {
    let sound = app.project.sound.as_ref()?;
    let length = app.project.length();
    let media = app.library.get(&sound.path);
    let heard = media.map_or(length, |m| m.length.min(length));
    // As if it was a clip, for the wave form
    let mut clip = Clip::new(0, &sound.path, heard);
    clip.volume = sound.volume;
    let scale = app.timeline.scale(length);
    let left = app.timeline.x(Time::ZERO, length);
    let width = (heard.seconds() * scale).max(1.0);
    let peaks = app.peaks.get(&(sound.path.clone(), 0));
    let color = if media.is_none() {
        "bg-danger/20"
    } else {
        "bg-control"
    };
    Some(Part::new("view", "sound", |id, page| {
        let class = format!("absolute rounded-[4px] overflow-clip {color}");
        let place = Rect::new(left, RULER + TRACK + GAP, width, SOUND);
        view_at(id, &class, place, page, |page| {
            if let Some(peaks) = peaks {
                let pieces = app.timeline.pieces(left, width);
                let look = (0.0, SOUND, "bg-success/70");
                waves("sound", &clip, peaks, pieces, scale, look, page);
            }
            name("sound-label", &name_of(&sound.path), page);
        });
    }))
}

// -- Sheets ------------------------------------------------------------------------------------------

/// The size of the one for the export
pub const SHEET: (f64, f64) = (460.0, 560.0);

pub fn sheet(page: &mut Page) {
    let window = [
        val("title", "Export"),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", SHEET.0.to_string()),
        val("height", SHEET.1.to_string()),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        let body = [
            val("class", byo_kit::page::SHEET),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, |page| {
            let class = byo_kit::page::SHEET_TITLE;
            page.text("sheet-title", "Export", class);
            // It goes over the padding around it, so that its bar is at the edge.
            let class = "flex-1 min-h-0 -mx-dialog";
            page.scroll("sheet-rows", class, "flex-col gap-3 px-dialog", |_| ());
            let class = "w-full shrink-0 flex-row items-center justify-end gap-buttons";
            page.view("sheet-buttons", class, |_| ());
        });
    });
}

pub fn unsaved(page: &mut Page) {
    Alert::new("Do you want to save this project?")
        .text(
            "Your edits will be lost if you don’t save them. The original videos aren’t \
             changed.",
        )
        .danger("leave", "Don’t Save")
        .button("go", "Save…")
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("unsaved", page);
}

fn export_buttons(app: &App) -> Vec<Part> {
    let is_blocked = app.obstacle().is_some();
    let size = export::estimate(&app.project, &app.library, &app.options);
    let words = match is_blocked {
        true => String::new(),
        false => format!("About {}", self::size(size)),
    };
    let button = |name: &str, label: &str, variant: &str, is_disabled: bool| {
        let mut props = vec![val("label", label), val("variant", variant)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("sheet-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    vec![
        text("estimate", &words, "flex-1 min-w-0 text-sm text-fg-muted"),
        button("no", "Cancel", "default", false),
        button("go", "Export…", "primary", is_blocked),
    ]
}

fn export_rows(app: &App) -> Vec<Part> {
    let options = &app.options;
    let has_picture = app.project.has_picture(&app.library);
    let presets = PRESETS
        .iter()
        .filter(|p| has_picture || p.0 == Preset::Sound)
        .map(|(_, name, label)| (name.to_string(), *label));
    let presets = self::options(presets);
    let mut rows = vec![Part::new("radio-group", "x-preset", |id, page| {
        let props = [
            val("options", &*presets),
            val("value", options.preset.name()),
            val("class", "w-full shrink-0"),
        ];
        page.put("radio-group", id, &props);
    })];
    rows.push(note("result", &result(app)));
    if let Some(why) = app.obstacle() {
        rows.push(text(
            "obstacle",
            &why,
            "text-sm text-danger w-full break-words shrink-0",
        ));
    } else if options.preset == Preset::Copy
        && let Ok(copied) = export::copied(&app.project, &app.library)
    {
        let class = "text-sm text-fg w-full break-words shrink-0";
        rows.push(text("copy-note", &export::note(&copied), class));
    }
    if is_paler(app) {
        let words = "Some clips are HDR, which this version of ffmpeg can’t convert well (no zscale). \
                     Colors will look paler.";
        rows.push(note("hdr-note", words));
    }
    if options.preset == Preset::Copy {
        return rows;
    }
    let is_detailed = app.is_detailed;
    rows.push(Part::new("button", "sheet-more", |id, page| {
        let (label, icon) = match is_detailed {
            true => ("Fewer Options", "sf:chevron.up fd:go-up"),
            false => ("More Options", "sf:chevron.down fd:go-down"),
        };
        let props = [
            val("label", label),
            val("icon", icon),
            val("variant", "ghost"),
            val("class", "shrink-0 self-start"),
        ];
        page.put("button", id, &props);
    }));
    if is_detailed {
        rows.extend(match options.preset {
            Preset::Sound => sound_options(app),
            Preset::Gif => picture_options(app, &[240, 360, 480, 720], &[8, 10, 12, 15, 25]),
            _ => video_options(app),
        });
    }
    rows
}

fn is_paler(app: &App) -> bool {
    let has_hdr = app.project.clips.iter().any(|c| {
        let video = app.media(c).and_then(|m| m.video.as_ref());
        video.is_some_and(|v| v.is_hdr)
    });
    let can = matches!(&app.abilities, Some(Ok(a)) if a.has_tone_mapping());
    has_hdr && !can && !matches!(app.options.preset, Preset::Copy | Preset::Sound)
}

/// What the file will be, in a line
fn result(app: &App) -> String {
    let options = &app.options;
    let ending = export::ending(&app.project, &app.library, options).to_uppercase();
    let length = app.project.length().show();
    if matches!(options.preset, Preset::Sound | Preset::Copy) {
        return format!("{ending} · {length}");
    }
    let ((w, h), rate) = export::output(&app.project, &app.library, options);
    format!("{ending} · {length} · {w} × {h} · {} fps", rate.show())
}

fn bits(app: &App) -> Part {
    let all = [64, 96, 128, 160, 192, 256, 320].map(|b| (b.to_string(), format!("{b} kbit/s")));
    let all = options(all.iter().map(|(b, label)| (b.clone(), &**label)));
    select(
        "x-bits",
        "Audio bit rate",
        &all,
        &app.options.sound_bits.to_string(),
    )
}

fn sound_options(app: &App) -> Vec<Part> {
    let can_stay = export::same_sound(&app.project, &app.library).is_ok();
    let kinds = SOUNDS.iter().filter(|s| s.0 != SoundKind::Same || can_stay);
    let kinds = options(kinds.map(|s| (s.1.to_owned(), s.2)));
    let kind = app.options.sound;
    let mut rows = vec![select("x-sound", "Format", &kinds, kind.name())];
    if kind.has_loss() {
        rows.push(bits(app));
    }
    rows
}

fn picture_options(app: &App, sides: &[u32], rates: &[i64]) -> Vec<Part> {
    let options = &app.options;
    let (w, h) = app.project.canvas(&app.library);
    let mut choices = vec![("0".to_owned(), "Original".to_owned())];
    let smaller = sides
        .iter()
        .filter(|s| **s < w.min(h) || options.side == Some(**s));
    choices.extend(smaller.map(|s| (s.to_string(), format!("{s}p"))));
    let names = |all: &[(String, String)]| {
        self::options(all.iter().map(|(name, label)| (name.clone(), &**label)))
    };
    let side = options.side.unwrap_or(0).to_string();
    let mut rows = vec![select("x-side", "Resolution", &names(&choices), &side)];
    let mut choices = vec![("0".to_owned(), "Original".to_owned())];
    choices.extend(rates.iter().map(|r| (r.to_string(), format!("{r} fps"))));
    let rate = options.rate.map_or(0, |r| r.value().round() as i64);
    rows.push(select(
        "x-rate",
        "Frame rate",
        &names(&choices),
        &rate.to_string(),
    ));
    rows
}

fn video_options(app: &App) -> Vec<Part> {
    let options = &app.options;
    let containers = CONTAINERS.iter().map(|c| (c.1.to_owned(), c.2));
    let can = |codec: &crate::export::Codec| match &app.abilities {
        Some(Ok(abilities)) => codec.is_there(abilities),
        _ => true,
    };
    let codecs = CODECS.iter().filter(|c| can(&c.0));
    let codecs = self::options(codecs.map(|c| (c.1.to_owned(), c.2)));
    let is_sized = options.megabytes.is_some();
    let mut rows = vec![
        select(
            "x-container",
            "Format",
            &self::options(containers),
            options.container.name(),
        ),
        select("x-codec", "Codec", &codecs, options.codec.name()),
        Part::new("view", "row-x-mode", |_, page| {
            row("x-mode", "Target", page, |page| {
                let props = [
                    val("options", "quality=Quality\nsize=File size"),
                    val("value", if is_sized { "size" } else { "quality" }),
                    val("class", "flex-1 min-w-0"),
                ];
                page.put("segmented", "x-mode", &props);
            });
        }),
    ];
    match options.megabytes {
        Some(megabytes) => rows.push(Part::new("view", "row-x-size", |_, page| {
            row("x-size", "File size", page, |page| {
                let props = [
                    val("min", "1"),
                    val("max", "1000000"),
                    val("value", megabytes.to_string()),
                    val("unit", " MB"),
                ];
                page.put("stepper", "x-size", &props);
            });
        })),
        None => {
            let says = options.quality.to_string();
            rows.push(slider(
                "x-quality",
                "Quality",
                (0, 100, 1),
                options.quality,
                &says,
            ));
        }
    }
    rows.extend(picture_options(
        app,
        &[480, 720, 1080, 1440, 2160],
        &[24, 25, 30, 50, 60],
    ));
    rows.push(bits(app));
    if !is_sized {
        rows.push(switch(
            "x-hardware",
            "Use hardware encoding if available",
            options.uses_hardware,
        ));
        rows.push(note(
            "hardware-note",
            "Much faster, but the file is slightly larger.",
        ));
    }
    if options.container == Container::Webm {
        rows.push(note("webm-note", "WebM uses Opus audio."));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proportions() {
        assert_eq!(ratio("free", (4.0, 2.0)), None);
        assert_eq!(ratio("original", (4.0, 2.0)), Some(2.0));
        assert_eq!(ratio("9:16", (4.0, 2.0)), Some(0.5625));
        assert_eq!(ratio("x:0", (4.0, 2.0)), None);
        for (name, _) in RATIOS {
            assert_eq!(ratio(name, (4.0, 2.0)).is_none(), name == "free");
        }
    }

    #[test]
    fn handles() {
        let frame = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert_eq!(handle_at(frame, (103.0, 98.0), 10.0), Some((-1, -1)));
        assert_eq!(handle_at(frame, (300.0, 150.0), 10.0), Some((1, 0)));
        assert_eq!(handle_at(frame, (130.0, 202.0), 10.0), Some((0, 1)));
        assert_eq!(handle_at(frame, (200.0, 150.0), 10.0), Some((0, 0)));
        assert_eq!(handle_at(frame, (20.0, 150.0), 10.0), None);
    }

    #[test]
    fn a_turned_crop_fills_its_place() {
        // The right half of a wide picture, standing on its side
        let turn = Turn {
            quarters: 1,
            is_mirrored: false,
        };
        let part = Rect::new(100.0, 0.0, 100.0, 50.0);
        let window = Rect::new(10.0, 0.0, 100.0, 200.0);
        let all = places(window, part, turn, (200.0, 50.0));
        // 200 wide and 100 high, around the middle of the window
        assert_eq!(all.part, Rect::new(-50.0, 50.0, 200.0, 100.0));
        assert_eq!(all.whole, Rect::new(-200.0, 0.0, 400.0, 100.0));
    }

    #[test]
    fn sizes() {
        assert_eq!(size(900.0), "1 KB");
        assert_eq!(size(2_340_000.0), "2.3 MB");
        assert_eq!(size(234_000_000.0), "234 MB");
        assert_eq!(size(2_340_000_000.0), "2.3 GB");
        assert_eq!(options([("a".to_owned(), "x=\ny")]), "a=x  y");
    }
}
