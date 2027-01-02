//! What a `media-view` looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::tr;

use crate::view::{Engine, Stage, View, time};

/// With less space than this, there are only the most important controls.
const SMALL: (f64, f64) = (420.0, 240.0);
/// On a phone, there is less space at the sides, but enough above each other.
const UPRIGHT: (f64, f64) = (340.0, 400.0);

/// What everything is in
pub fn root<E: Engine>(view: &View<E>) -> Vec<Prop> {
    let settings = &view.settings;
    let events = match settings.has_controls {
        true => "resize,pointerdown,pointermove,pointerleave,click,dblclick",
        false => "resize",
    };
    let mut props = vec![
        val(
            "class",
            format!("relative overflow-clip {}", settings.class),
        ),
        val("events", events),
    ];
    props.extend_from_slice(&settings.layout);
    props
}

pub fn parts<E: Engine>(view: &View<E>) -> Vec<Part> {
    let settings = &view.settings;
    let (width, height) = view.space;
    let is_upright = width >= UPRIGHT.0 && height >= UPRIGHT.1;
    let is_small = (width < SMALL.0 || height < SMALL.1) && !is_upright;
    let mut parts = Vec::new();
    if let Some((_, props)) = view.player() {
        parts.push(Part::new("native-player", view.id("player"), |id, page| {
            page.put("native-player", id, &props);
        }));
    }
    if view.is_sound() {
        parts.push(sound(view, is_small));
    } else {
        parts.extend(view.has_still().then(|| still(view)));
        parts.extend(view.is_open().then(|| picture(view)));
    }
    if let Some(error) = &view.playing.error {
        parts.push(note(view, error));
    }
    let can_start = view.stage == Stage::Idle && !settings.path.is_empty();
    if settings.has_controls && can_start && view.playing.error.is_none() {
        parts.push(start(view));
    }
    if view.shows_controls {
        parts.extend(settings.shows_title.then(|| title(view)));
        if settings.has_controls && view.is_open() {
            parts.push(controls(view, is_small));
        }
    }
    parts.extend(settings.shows_title.then(|| bar(view)));
    let is_file = view.has_video() && settings.path.starts_with('/');
    if settings.shows_title && view.shows_controls && is_file {
        parts.push(document(view));
    }
    parts
}

/// What stands for the file is above that, as it can be dragged and has a menu. The window daemon draws it.
fn document<E: Engine>(view: &View<E>) -> Part {
    let (path, title) = (view.settings.path.clone(), view.playing.title.clone());
    let window = view.settings.window.clone();
    Part::new("view", view.id("document"), |id, page| {
        let class = "absolute left-0 right-0 top-0 h-safe-top-or-11 px-safe-top-or-4 flex items-center \
                     justify-center pointer-events-none";
        page.view(id, class, |page| {
            let props = [
                val("path", path),
                val("title", title),
                val("window", window),
                flag("on-dark"),
                val("class", "pointer-events-auto"),
            ];
            page.put("document-title", &view.id("title"), &props);
        });
    })
}

/// Next to the buttons of the window, also without a title. What happens there is for the window,
/// which can be moved with it. See `event` in `view.rs`.
fn bar<E: Engine>(view: &View<E>) -> Part {
    Part::new("view", view.id("bar"), |id, page| {
        let mut props = vec![val("class", "absolute left-0 right-0 top-0 h-safe-top")];
        if !view.shows_controls {
            props.push(val("cursor", "none"));
        }
        page.put("view", id, &props);
    })
}

/// How round the view is, for what fills it
fn corners<E: Engine>(view: &View<E>) -> String {
    let classes = view.settings.class.split_whitespace();
    let round = classes.filter(|c| c.starts_with("rounded"));
    round.collect::<Vec<_>>().join(" ")
}

/// What the app has put in
fn still<E: Engine>(view: &View<E>) -> Part {
    Part::new("view", view.id("still"), |id, page| {
        let class = "absolute inset-0 flex items-center justify-center";
        page.view(id, class, |page| page.slot("_", |_| ()));
    })
}

/// The video, as large as fits
fn picture<E: Engine>(view: &View<E>) -> Part {
    let (space, (width, height)) = (view.space, view.fitted());
    let player = view.player();
    // The platform draws its video by itself.
    let kind = if player.is_some() { "native" } else { "view" };
    Part::new(kind, view.id("picture"), |id, page| {
        let mut props = vec![
            val("class", format!("absolute {}", corners(view))),
            val("left", ((space.0 - width) / 2.0).round().to_string()),
            val("top", ((space.1 - height) / 2.0).round().to_string()),
            val("width", width.to_string()),
            val("height", height.to_string()),
        ];
        match player {
            Some((name, _)) => props.extend([val("widget", "video"), val("player", name)]),
            None => {
                let buffer = format!("$buf({})", view.id("video"));
                props.push(val("background-image", buffer));
            }
        }
        props.extend(view.is_playing().then(|| flag("keep-awake")));
        if !view.shows_controls {
            props.push(val("cursor", "none"));
        }
        page.put(kind, id, &props);
    })
}

/// What is there without a video: a cover, and what plays
fn sound<E: Engine>(view: &View<E>, is_small: bool) -> Part {
    let p = &view.playing;
    Part::new("view", view.id("sound"), |id, page| {
        // The controls are at the bottom, and may have a title at the top.
        let (space, taken) = match is_small {
            true => ("pt-2 pb-14 px-3 gap-0", 116.0),
            false => ("pb-24 pt-12 px-8 gap-1", 250.0),
        };
        let class = format!(
            "absolute inset-0 {space} flex flex-col items-center justify-center bg-surface {}",
            corners(view)
        );
        page.view(id, &class, |page| {
            let least = if is_small { 32.0 } else { 80.0 };
            let side = (view.space.1 - taken).clamp(least, 420.0);
            let margin = if is_small { "mb-1" } else { "mb-4" };
            if p.is_cover && p.video.1 > 0.0 {
                let width = side * (p.video.0 / p.video.1).min(2.0);
                let props = [
                    val("class", format!("rounded-lg shadow-lg {margin} shrink-0")),
                    val("width", format!("{width:.0}")),
                    val("height", format!("{side:.0}")),
                    val("background-image", format!("$buf({})", view.id("video"))),
                ];
                page.put("view", &view.id("cover"), &props);
            } else {
                let side = side.min(200.0);
                let round = if is_small {
                    "rounded-lg"
                } else {
                    "rounded-2xl"
                };
                let class = format!(
                    "{round} bg-control/40 {margin} shrink-0 flex items-center justify-center"
                );
                let props = [
                    val("class", class),
                    val("width", format!("{side:.0}")),
                    val("height", format!("{side:.0}")),
                ];
                page.put_with("view", &view.id("cover"), &props, |page| {
                    let icon = [
                        val("name", "fd:audio-x-generic sf:music.note"),
                        val("size", format!("{:.0}", side * 0.6)),
                    ];
                    page.put("icon", &view.id("cover-icon"), &icon);
                });
            }
            let size = if is_small { "text-sm" } else { "text-lg" };
            let class = format!("{size} font-semibold text-fg truncate max-w-full");
            page.text(&view.id("sound-title"), &p.title, &class);
            let about = [&p.artist, &p.album];
            let about = about.into_iter().filter(|t| !t.is_empty());
            let about = about.map(String::as_str).collect::<Vec<_>>().join("  ·  ");
            let size = if is_small { "text-xs" } else { "text-sm" };
            let class = format!("{size} text-fg-muted truncate max-w-full");
            page.text(&view.id("sound-about"), &about, &class);
        });
    })
}

/// Why it doesn't play
fn note<E: Engine>(view: &View<E>, error: &str) -> Part {
    Part::new("view", view.id("note"), |id, page| {
        let class = "absolute inset-0 p-4 pb-safe-offset-4 flex flex-col items-center justify-end";
        page.view(id, class, |page| {
            let class = "px-4 py-2 rounded-lg bg-raised shadow-lg max-w-full";
            page.view(&view.id("note-box"), class, |page| {
                page.text(&view.id("note-text"), error, "text-sm text-fg text-center");
            });
        });
    })
}

/// The sign that it can be played. All of the view does that.
fn start<E: Engine>(view: &View<E>) -> Part {
    Part::new("view", view.id("start"), |id, page| {
        let class = "absolute inset-0 flex items-center justify-center pointer-events-none";
        page.view(id, class, |page| {
            let class = "w-14 h-14 rounded-full flex items-center justify-center bg-raised/85 \
                         dark:bg-raised/90 contrast-more:bg-raised backdrop-blur-[8px] shadow-lg";
            page.view(&view.id("start-box"), class, |page| {
                let icon = [
                    val("name", "sf:play.fill fd:media-playback-start"),
                    val("size", "28"),
                ];
                page.put("icon", &view.id("start-icon"), &icon);
            });
        });
    })
}

/// At the top, next to the buttons of the window
fn title<E: Engine>(view: &View<E>) -> Part {
    let (title, back) = match view.has_video() {
        // Files have it above this.
        true if view.settings.path.starts_with('/') => (String::new(), "bg-black/40"),
        true => (view.playing.title.clone(), "bg-black/40"),
        false => (String::new(), ""),
    };
    Part::new("view", view.id("top"), |id, page| {
        let class = format!(
            "absolute left-0 right-0 top-0 h-safe-top-or-toolbar-sm px-safe-top-or-4 flex items-center \
             {back} {}",
            corners(view)
        );
        page.view(id, &class, |page| {
            let class = "text-sm font-semibold text-white truncate flex-1 text-center";
            page.text(&view.id("top-title"), &title, class);
        });
    })
}

fn button<E: Engine>(
    view: &View<E>,
    page: &mut Page,
    name: &str,
    icon: &str,
    label: &str,
    size: u32,
) {
    let props = [
        val(
            "class",
            "w-9 h-9 rounded-full flex items-center justify-center shrink-0 hover:bg-hover \
             active:bg-control",
        ),
        val("events", "pointerdown"),
        val("aria-label", label),
    ];
    page.put_with("view", &view.id(&format!("do-{name}")), &props, |page| {
        let props = [val("name", icon), val("size", size.to_string())];
        page.put("icon", &view.id(&format!("icon-{name}")), &props);
    });
}

fn play_button<E: Engine>(view: &View<E>, page: &mut Page, size: u32) {
    let (icon, label) = match view.is_playing() {
        true => ("sf:pause.fill fd:media-playback-pause", tr!("Pause")),
        false => ("sf:play.fill fd:media-playback-start", tr!("Play")),
    };
    button(view, page, "play-pause", icon, label, size);
}

fn mute_button<E: Engine>(view: &View<E>, page: &mut Page) {
    let icon = match view.playing.volume {
        _ if view.playing.is_mute => "sf:speaker.slash.fill fd:audio-volume-muted",
        0.0 => "sf:speaker.fill fd:audio-volume-low",
        _ => "sf:speaker.wave.2.fill fd:audio-volume-high",
    };
    button(view, page, "mute", icon, tr!("Mute"), 20);
}

fn full_button<E: Engine>(view: &View<E>, page: &mut Page) {
    if view.settings.has_button("full") {
        let icon = "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen";
        button(view, page, "full", icon, tr!("Full Screen"), 20);
    }
}

/// Where it is, and where one can go
fn time_line<E: Engine>(view: &View<E>, page: &mut Page) {
    let p = &view.playing;
    let props = [
        val("min", "0"),
        val("max", format!("{:.2}", p.duration.max(0.1))),
        val("step", "0.1"),
        val("value", format!("{:.1}", p.position.min(p.duration))),
        val("events", "input,change"),
        flag("plain"),
    ];
    let class = "flex-1 min-w-0 flex flex-col";
    page.view(&view.id("seek-box"), class, |page| {
        page.put("slider", &view.id("seek"), &props);
    });
}

fn controls<E: Engine>(view: &View<E>, is_small: bool) -> Part {
    Part::new("view", view.id("bottom"), |id, page| {
        let space = if is_small {
            "p-2"
        } else {
            "px-4 pb-safe-offset-4"
        };
        let class = format!(
            "absolute left-0 right-0 bottom-0 {space} flex flex-row justify-center \
             pointer-events-none"
        );
        page.view(id, &class, |page| {
            let inside = match is_small {
                true => "flex-row items-center gap-1 px-1 py-0.5 pr-3",
                false if view.space.0 < SMALL.0 => "flex-col gap-1 px-3 pt-3 pb-2",
                false => "flex-col gap-1 px-6 pt-4 pb-2.5",
            };
            let class = format!(
                "dir-ltr w-full max-w-[640px] flex {inside} rounded-2xl bg-raised/85 \
                 dark:bg-raised/90 contrast-more:bg-raised backdrop-blur-[8px] bubble \
                 dark:bubble-200 mirror-150 dark:mirror-200 film-60 dark:film-40 ripple \
                 shadow-xl pointer-events-auto"
            );
            // What is pressed next to a button isn't for the video.
            let events = val("events", "pointerdown,click,dblclick");
            let props = [val("class", class), events];
            page.put_with("view", &view.id("panel"), &props, |page| match is_small {
                true => few(view, page),
                false => all(view, page),
            });
        });
    })
}

/// What fits next to a time line
fn few<E: Engine>(view: &View<E>, page: &mut Page) {
    play_button(view, page, 20);
    time_line(view, page);
    let left = view.playing.duration - view.playing.position;
    let class = "text-xs text-fg-muted shrink-0 tabular-nums pl-2";
    page.text(&view.id("left"), &format!("−{}", time(left)), class);
    if view.space.0 >= 240.0 {
        mute_button(view, page);
        full_button(view, page);
    }
}

fn all<E: Engine>(view: &View<E>, page: &mut Page) {
    let p = &view.playing;
    let class = "w-full flex flex-row items-center gap-3";
    page.view(&view.id("line"), class, |page| {
        let class = "text-xs text-fg-muted w-12 shrink-0 tabular-nums";
        let id = view.id("time");
        page.text(&id, &time(p.position), &format!("{class} text-end"));
        time_line(view, page);
        let left = p.duration - p.position;
        page.text(&view.id("left"), &format!("−{}", time(left)), class);
    });
    let class = "w-full flex flex-row items-center";
    page.view(&view.id("buttons"), class, |page| {
        let class = "flex-1 basis-0 flex flex-row items-center gap-1";
        page.view(&view.id("loud-box"), class, |page| {
            mute_button(view, page);
            let volume = if p.is_mute { 0.0 } else { p.volume.min(100.0) };
            let props = [
                val("min", "0"),
                val("max", "100"),
                val("value", format!("{volume:.0}")),
                val("events", "input,change"),
                flag("plain"),
            ];
            // A phone has buttons for that.
            let class = match view.space.0 < SMALL.0 {
                true => "hidden",
                false => "w-20 flex flex-col",
            };
            page.view(&view.id("loud-line"), class, |page| {
                page.put("slider", &view.id("loud"), &props);
            });
        });
        let has = |name| view.settings.has_button(name);
        if has("previous") {
            let icon = "sf:backward.fill fd:media-skip-backward";
            button(view, page, "previous", icon, tr!("Previous"), 22);
        }
        play_button(view, page, 28);
        if has("next") {
            let icon = "sf:forward.fill fd:media-skip-forward";
            button(view, page, "next", icon, tr!("Next"), 22);
        }
        let class = "flex-1 basis-0 flex flex-row items-center justify-end gap-1";
        page.view(&view.id("more"), class, |page| {
            if p.speed != 1.0 {
                let speed = format!("{}×", byo_kit::formats::number(p.speed, 2));
                page.text(&view.id("speed"), &speed, "text-xs text-fg-muted mr-1");
            }
            if has("list") {
                button(
                    view,
                    page,
                    "list",
                    "sf:list.bullet fd:view-list",
                    tr!("Playlist"),
                    20,
                );
            }
            if has("share") {
                let icon = byo_kit::share::ICON;
                button(view, page, "share", icon, byo_kit::share::LABEL, 20);
            }
            full_button(view, page);
        });
    });
}
