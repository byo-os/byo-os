//! What the window looks like.

use byo_capture::sound::PERMISSION;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if, shorten};
use byo_kit::share;
use byo_kit::split::{self, Panes};
use jiff::tz::TimeZone;

use super::{APP, App, BARS, TYPES};
use crate::library::Recording;
use crate::wave::{Selection, exact_time, height, time};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 600.0;

/// How many bars there are while something is recorded. That is more than a window can show.
const LIVE_BARS: u64 = 400;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("record", "New Recording", "Ctrl+N"),
            LINE,
            ("export", "Export…", "Ctrl+Shift+E"),
            ("share", "Share…", ""),
            ("show", "Show in Files", "Ctrl+Shift+R"),
            LINE,
            ("delete", "Move to Trash", "Ctrl+Backspace"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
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
            ("copy", "Copy", "Ctrl+C"),
            LINE,
            ("rename", "Rename", "Ctrl+R"),
            ("cut", "Trim", "Ctrl+T"),
        ],
    ),
    (
        "Playback",
        &[
            ("play", "Play or Pause", "Space"),
            ("back", "Skip Back 10 Seconds", "Ctrl+Left"),
            ("forward", "Skip Forward 10 Seconds", "Ctrl+Right"),
            ("start", "Go to Start", "Ctrl+Up"),
        ],
    ),
    ("View", &[("toolbar", "Customize Toolbar…", "")]),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Audio Recorder"),
        val("app-id", APP),
        val("width", "820"),
        val("height", "520"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "340"),
        val("min-height", "380"),
    ];
    let body = [
        val(
            "class",
            "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip",
        ),
        val("events", "keydown,resize"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            // What plays, which has nothing to show
            let class = "absolute left-0 top-0 w-1 h-1 overflow-clip pointer-events-none";
            page.view("sound", class, |_| ());
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", "Audio Recorder");
                page.view("side-top", "w-full desktop:h-safe-top shrink-0", |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "48"),
                    flag("draggable"),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                // It opens the menu for what the list has chosen.
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    page.put("list-view", "list", &list);
                });
                let class = "w-full flex-col items-center gap-2 shrink-0 px-3 pt-3 pb-safe-or-3 \
                             border-t border-line-faint";
                page.view("side-record", class, |_| ());
            };
            split::split(page, APP, 260, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let stage = [val("class", "w-full flex-1 min-h-0"), val("events", "none")];
                    page.put("scroll-view", "stage", &stage);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_one = app.chosen.is_some() || app.live.is_some();
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    split::allow_back(page, app.live.is_none());
    let bar = split::with_toggle(bar(app), panes);
    app.bar.update_in("toolbar", "bar-top", bar, page);
    let side = side(app);
    app.side.update("side-record", side, page);
    list(app, page);
    stage(app, page);
    let menus = menus(app);
    app.menus.update_in("menu", "bar", menus, page);
}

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

fn bar(app: &App) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() && app.chosen.is_some() && app.live.is_none() {
        let name = "sf:chevron.left fd:go-previous";
        all.push(icon("return", name, "Back", false));
    }
    all.push(match app.current().filter(|_| app.live.is_none()) {
        Some(recording) => Part::new("toolbar-item", "title", |id, page| {
            let props = [
                val("label", "Title"),
                val("min-width", "90"),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", id, &props, |page| {
                let props = [
                    val("path", recording.path.to_string_lossy()),
                    val("title", &*recording.title),
                    val("window", "w"),
                ];
                page.put("document-title", "document", &props);
            });
        }),
        None => Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
    });
    let is_disabled = app.current().is_none() || app.live.is_some();
    for (name, icons, label) in [
        ("cut", "sf:scissors fd:edit-cut", "Trim"),
        ("show", "sf:folder fd:folder", "Show in Files"),
        (
            "export",
            "sf:arrow.up.doc fd:document-export fd:document-save-as",
            "Export",
        ),
        ("delete", "sf:trash fd:user-trash", "Move to Trash"),
    ] {
        all.push(icon(name, icons, label, is_disabled));
    }
    all.push(share::button("do-share", !is_disabled));
    all
}

/// Recording, and with what
fn side(app: &App) -> Vec<Part> {
    let is_live = app.live.is_some();
    let label = if is_live { "Stop" } else { "Record" };
    let is_done = app.live.as_ref().is_some_and(|l| l.is_done);
    // On a phone, it is where the thumb is, and looks as it does elsewhere.
    let round = Part::new("view", "do-record", |id, page| {
        let faint = if is_done { "opacity-40" } else { "" };
        let class = format!(
            "w-[72px] h-[72px] shrink-0 flex-row items-center justify-center rounded-full border-4 \
             border-line {faint}"
        );
        let props = [
            val("class", class),
            val("events", "click"),
            val("title", label),
        ];
        page.put_with("view", id, &props, |page| {
            let shape = match is_live {
                true => "w-7 h-7 rounded-md",
                false => "w-[56px] h-[56px] rounded-full",
            };
            let class = format!("{shape} bg-danger pointer-events-none");
            let turns = "width 160ms ease-out, height 160ms ease-out";
            let props = [val("class", class), val("transition", turns)];
            page.put("view", "record-dot", &props);
        });
    });
    let record = Part::new("button", "do-record", |id, page| {
        let mut props = vec![
            val("label", label),
            val("variant", "danger"),
            val("size", "xl"),
            val("class", "w-full"),
        ];
        flag_if(&mut props, "disabled", is_done);
        page.put("button", id, &props);
    });
    let mut options = String::from("default=Default microphone");
    for (i, input) in app.inputs.iter().enumerate() {
        // A line for each
        let name: String = input
            .name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        options += &format!("\n{i}={}", cut(&name, 60));
    }
    let chosen = app
        .inputs
        .iter()
        .position(|i| i.id == app.settings.get("input"));
    let chosen = chosen.map_or("default".to_owned(), |i| i.to_string());
    let select = |id: &'static str, options: &str, value: &str| {
        let mut props = vec![
            val("options", options),
            val("value", value),
            val("class", "w-full"),
        ];
        flag_if(&mut props, "disabled", app.live.is_some());
        Part::new("select", id, |id, page| page.put("select", id, &props))
    };
    let qualities = "voice=Speech (mono, 16-bit)\nmusic=Music (stereo, 24-bit)";
    let input = select("input", &options, &chosen);
    let quality = select("quality", qualities, app.settings.get("quality"));
    match device::is_phone("w") {
        true => vec![input, quality, round],
        false => vec![record, input, quality],
    }
}

fn date(recording: &Recording) -> String {
    let date = jiff::Timestamp::try_from(recording.date);
    let date = date.map(|d| d.to_zoned(TimeZone::system()));
    date.map_or(String::new(), |d| {
        d.strftime("%-d %B %Y, %H:%M").to_string()
    })
}

fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    match megabytes {
        ..0.95 => format!("{:.0} KB", (bytes as f64 / 1000.0).ceil()),
        ..1000.0 => format!("{megabytes:.1} MB"),
        _ => format!("{:.1} GB", megabytes / 1000.0),
    }
}

fn list(app: &mut App, page: &mut Page) {
    let count = app.recordings.len();
    let at = app
        .recordings
        .iter()
        .position(|r| Some(&r.path) == app.chosen.as_ref());
    let props = [
        val("count", count.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    let range = app.range.0.min(count)..app.range.1.min(count);
    let items = range.map(|i| {
        let recording = &app.recordings[i];
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-col justify-center px-side-item";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let class = "text-sm font-medium text-fg truncate w-full";
                page.text(&format!("{id}-title"), &recording.title, class);
                page.view(
                    &format!("{id}-more"),
                    "w-full flex-row justify-between gap-2",
                    |page| {
                        let class = "text-xs text-fg-muted truncate";
                        page.text(&format!("{id}-date"), &date(recording), class);
                        let class = "text-xs text-fg-muted shrink-0";
                        page.text(&format!("{id}-time"), &time(recording.seconds), class);
                    },
                );
            });
        })
    });
    let items = items.collect();
    page.patch("list-view", "list", &props);
    app.items.update_in("list-view", "list", items, page);
}

fn stage(app: &mut App, page: &mut Page) {
    let (name, rows) = match (&app.live, app.current()) {
        (Some(_), _) => ("live", live(app)),
        (None, Some(recording)) => ("details", details(app, recording)),
        (None, None) => ("empty", empty(app)),
    };
    if !app.stage.has(name) {
        app.rows.clear();
        app.wave.clear();
    }
    let place = Part::new("view", name, |id, page| {
        let class = match id {
            "empty" => "w-full h-full flex-col items-center justify-center gap-3 p-6",
            _ => {
                "w-full min-h-full self-start shrink-0 flex-col justify-center items-center gap-4 \
                 px-6 pb-safe-offset-8"
            }
        };
        page.view(id, class, |_| ());
    });
    app.stage
        .update_in("scroll-view", "stage", vec![place], page);
    app.rows.update(name, rows, page);
    if name == "details" {
        let wave = wave(app);
        app.wave.update("wave", wave, page);
    }
}

/// What went wrong, until someone has read it
fn problem(app: &App) -> Option<Part> {
    (!app.problem.is_empty()).then(|| {
        Part::new("view", "problem", |id, page| {
            let class = "w-full max-w-xl flex-row items-center gap-3 px-3 py-2 rounded-card \
                         border border-line bg-raised";
            page.view(id, class, |page| {
                let icon = [
                    val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                    val("size", "20"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "problem-icon", &icon);
                page.text(
                    "problem-text",
                    &app.problem,
                    "flex-1 min-w-0 text-sm text-fg",
                );
                let hide = [val("label", "OK"), val("size", "sm")];
                page.put("button", "do-hide-problem", &hide);
            });
        })
    })
}

fn empty(app: &App) -> Vec<Part> {
    let mut rows: Vec<_> = problem(app).into_iter().collect();
    rows.push(Part::new("icon", "empty-icon", |id, page| {
        let props = [
            val("name", "sf:waveform fd:audio-input-microphone"),
            val("size", "64"),
            val("class", "opacity-60"),
        ];
        page.put("icon", id, &props);
    }));
    let (title, note) = match app.recordings.is_empty() {
        true => (
            "No Recordings",
            match device::is_phone("w") {
                true => "Press the red button to start. Your recording is saved as you go.",
                false => "Choose Record to start. Your recording is saved as you go.",
            },
        ),
        false => ("No Recording Selected", ""),
    };
    let class = "text-lg font-semibold text-fg text-center";
    rows.push(text("empty-title", title, class));
    if !note.is_empty() {
        let class = "text-sm text-fg-muted text-center max-w-sm";
        rows.push(text("empty-note", note, class));
    }
    rows
}

fn live(app: &App) -> Vec<Part> {
    let Some(live) = &app.live else {
        return Vec::new();
    };
    let mut rows: Vec<_> = problem(app).into_iter().collect();
    let state = if live.is_done {
        "Saving…"
    } else if !live.has_begun {
        "Waiting for the microphone…"
    } else if live.is_paused {
        "Paused"
    } else {
        "Recording"
    };
    rows.push(text("live-state", state, "text-sm text-fg-muted"));
    // It changes all the time, see `heard`.
    let class = "text-4xl font-semibold text-fg tabular-nums";
    rows.push(text("live-time", "0:00.0", class));
    rows.push(Part::new("view", "live-wave", |id, page| {
        let class =
            "w-full h-32 shrink-0 flex-row items-center justify-end gap-[2px] overflow-clip";
        page.view(id, class, |_| ());
    }));
    rows.push(Part::new("view", "live-level", |id, page| {
        let class = "w-full max-w-sm h-1.5 shrink-0 flex-row rounded-full bg-control overflow-clip";
        page.view(id, class, |page| {
            page.view("live-peak", &level_class(0.0), |_| ());
        });
    }));
    if live.is_silent {
        let text = match cfg!(target_os = "macos") {
            true => format!("No sound from the microphone. {PERMISSION}"),
            false => "No sound from the microphone. It may be muted, or another one may be \
                      selected."
                .to_owned(),
        };
        rows.push(self::text(
            "live-silent",
            &text,
            "text-sm text-danger text-center max-w-md",
        ));
    }
    let is_disabled = !live.has_begun || live.is_done;
    let hold = if live.is_paused { "Resume" } else { "Pause" };
    rows.push(Part::new("view", "live-buttons", |id, page| {
        page.view(id, "flex-row gap-3", |page| {
            button("pause", hold, "default", is_disabled).draw(page);
            // Another one is next to the list, which isn't there in narrow windows.
            let mut props = vec![val("label", "Done"), val("variant", "primary")];
            flag_if(&mut props, "disabled", live.is_done);
            page.put("button", "do-done", &props);
        });
    }));
    rows
}

fn level_class(peak: f32) -> String {
    let color = match peak {
        ..0.7 => "bg-success",
        ..0.98 => "bg-warning",
        _ => "bg-danger",
    };
    format!(
        "h-full rounded-full {color} w-[{:.0}%]",
        height(peak) * 100.0
    )
}

/// More was recorded: `first` is the number of the first of these bars.
pub fn heard(first: u64, bars: &[f32], seconds: f64, page: &mut Page) {
    let last = first + bars.len() as u64;
    // Those that aren't seen any more
    let gone = first.saturating_sub(LIVE_BARS)..last.saturating_sub(LIVE_BARS);
    for i in gone {
        page.remove("view", &format!("heard-{i}"));
    }
    page.patch_with("view", "live-wave", |page| {
        for (i, peak) in (first..)
            .zip(bars)
            .skip(bars.len().saturating_sub(LIVE_BARS as usize))
        {
            let height = (height(*peak) * 100.0).max(2.0);
            let class = format!("w-[3px] h-[{height:.0}%] shrink-0 rounded-full bg-danger");
            page.view(&format!("heard-{i}"), &class, |_| ());
        }
    });
    let time = exact_time(seconds);
    page.patch("text", "live-time", &[val("content", time)]);
    let peak = bars.iter().copied().fold(0.0, f32::max);
    page.patch("view", "live-peak", &[val("class", level_class(peak))]);
}

fn details(app: &App, recording: &Recording) -> Vec<Part> {
    let mut rows: Vec<_> = problem(app).into_iter().collect();
    let field = format!("title-{}", app.playing.number);
    rows.push(Part::new("text-field", field, |id, page| {
        let props = [
            val("value", &*recording.title),
            val("spelling", "off"),
            val("events", "change"),
            val("class", "w-full max-w-md shrink-0"),
            val("text-class", "text-lg font-semibold"),
        ];
        page.put("text-field", id, &props);
    }));
    let about = [
        date(recording),
        time(recording.seconds),
        size(recording.bytes),
    ];
    let class = "text-xs text-fg-muted text-center";
    rows.push(text("about", &about.join(" · "), class));
    rows.push(Part::new("view", "wave", |id, page| {
        let props = [
            val(
                "class",
                "relative w-full h-32 shrink-0 flex-row items-center gap-[1px] overflow-clip",
            ),
            val("events", "pointerdown, pointermove, pointerup, resize"),
            val("cursor", "text"),
        ];
        page.put_with("view", id, &props, |_| ());
    }));
    let (left, right) = match app.selection {
        Some(s) => (exact_time(s.start), exact_time(s.end)),
        None => (
            exact_time(app.playing.position),
            exact_time(recording.seconds),
        ),
    };
    rows.push(Part::new("view", "times", |id, page| {
        page.view(id, "w-full flex-row justify-between", |page| {
            let class = "text-xs text-fg-muted tabular-nums";
            page.text("time-left", &left, class);
            page.text("time-right", &right, class);
        });
    }));
    if app.playing.error.is_empty() {
        rows.push(player(app));
    } else {
        rows.push(text("error", &app.playing.error, "text-sm text-danger"));
    }
    if let Some(selection) = &app.selection {
        rows.push(cutting(app, selection));
    }
    rows
}

fn player(app: &App) -> Part {
    let (icon, label) = match app.playing.is_playing {
        true => ("sf:pause.fill fd:media-playback-pause", "Pause"),
        false => ("sf:play.fill fd:media-playback-start", "Play"),
    };
    Part::new("button-group", "player", |id, page| {
        page.put_with("button-group", id, &[], |page| {
            for (name, icon, label) in [
                (
                    "back",
                    "sf:gobackward.10 fd:media-seek-backward",
                    "Skip Back 10 Seconds",
                ),
                ("play", icon, label),
                (
                    "forward",
                    "sf:goforward.10 fd:media-seek-forward",
                    "Skip Forward 10 Seconds",
                ),
            ] {
                let props = [val("icon", icon), val("label", label)];
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    })
}

fn cutting(app: &App, selection: &Selection) -> Part {
    let is_all = selection.is_all();
    Part::new("view", "cutting", |id, page| {
        let class = "w-full flex-row flex-wrap items-center justify-center gap-3";
        page.view(id, class, |page| {
            let note = match is_all {
                true => "Drag the handles to select the part to keep.".to_owned(),
                false => format!("{} stay.", exact_time(selection.end - selection.start)),
            };
            page.text("cutting-note", &note, "text-sm text-fg-muted");
            button("cut-cancel", "Cancel", "default", app.is_cutting).draw(page);
            let label = if app.is_cutting {
                "Trimming…"
            } else {
                "Trim"
            };
            button("cut-done", label, "primary", is_all || app.is_cutting).draw(page);
        });
    })
}

/// How far the line moves on by itself, in seconds. It is a bit more than the time between two events, so
/// that it never has to wait for one.
const AHEAD: f64 = 0.65;

/// What the wave is made of
fn wave(app: &App) -> Vec<Part> {
    let length = app.current().map_or(0.0, |r| r.seconds).max(0.001);
    let place = |at: f64| (at / length * 100.0).clamp(0.0, 100.0);
    let now = app.playing.position;
    // We only hear where it is about twice a second. The compositor goes on from there until the next time.
    let (is_moving, next) = match app.playing.is_playing && !app.playing.has_jumped {
        true => (true, (now + AHEAD).min(length)),
        false => (false, now),
    };
    let mut all = Vec::with_capacity(BARS + 3);
    for i in 0..BARS {
        let peak = app.peaks.get(i).copied().unwrap_or(0.0);
        let at = (i as f64 + 0.5) / BARS as f64 * length;
        let color = match app.selection {
            Some(s) if at < s.start || at > s.end => "bg-fg/15",
            _ if at <= next => "bg-accent",
            _ => "bg-fg/40",
        };
        let height = (height(peak) * 100.0).max(2.0);
        let class =
            format!("flex-1 min-w-0 h-[{height:.0}%] rounded-full {color} pointer-events-none");
        let mut props = vec![val("class", class)];
        if is_moving && at > now && at <= next {
            let wait = (at - now) * 1000.0;
            let turns = format!("background-color 60ms linear {wait:.0}ms");
            props.push(val("transition", turns));
        }
        all.push(Part::new("view", format!("bar-{i}"), |id, page| {
            page.put("view", id, &props);
        }));
    }
    let line = |id: &str, at: f64, look: &str| {
        let class = format!(
            "absolute top-0 left-[{:.2}%] h-full {look} pointer-events-none",
            place(at)
        );
        Part::new("view", id, |id, page| page.view(id, &class, |_| ()))
    };
    if let Some(s) = app.selection {
        all.push(line("cut-start", s.start, "w-1 rounded-full bg-warning"));
        // It is inside of the edge.
        let look = "w-1 -ml-1 rounded-full bg-warning";
        all.push(line("cut-end", s.end, look));
    }
    let class = "absolute top-0 h-full w-px bg-accent pointer-events-none";
    let mut props = vec![
        val("class", class),
        val("left", format!("{:.3}%", place(next))),
    ];
    if is_moving {
        let time = (next - now) * 1000.0;
        props.push(val("transition", format!("left {time:.0}ms linear")));
    }
    all.push(Part::new("view", "head", |id, page| {
        page.put("view", id, &props);
    }));
    all
}

/// What is under the pointer while someone drags a recording
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let mut props = vec![
        val("types", TYPES.join(",")),
        val("actions", "copy"),
        val("name", format!("{title}.wav")),
        val("x", "10"),
        val("y", "10"),
    ];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("drag", id, &props, |page| {
        let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                     border-line shadow-lg";
        page.view(&format!("{id}-box"), class, |page| {
            let icon = [
                val("name", "mime:audio/x-wav mime:audio/x-generic"),
                val("size", "18"),
            ];
            page.put("icon", &format!("{id}-icon"), &icon);
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-name"), &shorten(title, 30), class);
        });
    });
}

fn menus(app: &App) -> Vec<Part> {
    let has_one = app.current().is_some() && app.live.is_none();
    let is_possible = |name: &str| match name {
        "settings" | "record" | "close" | "toolbar" => true,
        "play" => has_one || app.live.is_some(),
        "undo" | "redo" => app.can_undo(name),
        _ => has_one,
    };
    let label = |name: &str, label: &'static str| match name {
        "record" if app.live.is_some() => "Stop Recording",
        "undo" | "redo" => app.history.label(name),
        _ => label,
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
                    let standard = match *name {
                        "cut" => "trim",
                        name => name,
                    };
                    props.extend(byo_kit::bar::standard(title, standard));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
