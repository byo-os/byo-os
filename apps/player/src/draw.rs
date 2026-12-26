//! What the window looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};

use super::{APP, Engine, Player, SIZE, name_of, time};

/// How wide the list of files is
pub const LIST: f64 = 240.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("open", "Open…", "Ctrl+O"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Playback",
        &[
            ("play-pause", "Play or pause", "Space"),
            ("next", "Next", "Ctrl+Right"),
            ("previous", "Previous", "Ctrl+Left"),
            LINE,
            ("forward", "10 seconds forward", ""),
            ("back", "10 seconds back", ""),
            LINE,
            ("faster", "Faster", "Ctrl+Shift+Right"),
            ("slower", "Slower", "Ctrl+Shift+Left"),
            ("normal", "Normal speed", ""),
            LINE,
            ("repeat", "Repeat", "Ctrl+R"),
        ],
    ),
    (
        "View",
        &[
            ("full", "Full screen", "Ctrl+Shift+F"),
            ("size", "Actual size", "Ctrl+0"),
            ("list", "List", "Ctrl+L"),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", ""),
        val("app-id", APP),
        val("width", SIZE.0.to_string()),
        val("height", SIZE.1.to_string()),
        val("decorations", "overlay"),
        val("bar-height", "44"),
        val("min-width", "420"),
        val("min-height", "240"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        let class = "w-full h-full flex-row bg-black rounded-concentric overflow-clip";
        let props = [val("class", class), val("events", "keydown")];
        page.put_with("view", "body", &props, |page| {
            let stage = [
                val(
                    "class",
                    "relative flex-1 min-w-0 h-full overflow-clip rounded-l-concentric",
                ),
                val("events", "resize,pointermove,pointerleave,click,dblclick"),
            ];
            page.put("view", "stage", &stage);
            page.view("side", "hidden", |_| ());
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all<E: Engine>(player: &mut Player<E>, page: &mut Page) {
    let p = &player.playing;
    page.patch("app-window", "w", &[val("title", &*p.title)]);
    let mut parts = Vec::new();
    match (p.error.is_some(), player.has_video()) {
        (false, true) => parts.push(picture(player)),
        _ => parts.push(sound(player)),
    }
    if player.has_controls {
        parts.push(title(player));
        parts.push(controls(player));
    }
    player.screen.update("stage", parts, page);
    side(player, page);
    let menus = menus(player);
    player.menus.update_in("menu", "bar", menus, page);
}

/// The video, as large as fits
fn picture<E>(player: &Player<E>) -> Part {
    let (space, video) = (player.space, player.playing.video);
    let scale = (space.0 / video.0).min(space.1 / video.1);
    let (width, height) = ((video.0 * scale).round(), (video.1 * scale).round());
    Part::new("view", "picture", |id, page| {
        let mut props = vec![
            val("class", "absolute rounded-concentric"),
            val("left", ((space.0 - width) / 2.0).round().to_string()),
            val("top", ((space.1 - height) / 2.0).round().to_string()),
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("background-image", "$buf(video)"),
        ];
        props.extend((!player.playing.is_paused).then(|| flag("keep-awake")));
        if !player.has_controls {
            props.push(val("cursor", "none"));
        }
        page.put("view", id, &props);
    })
}

/// What is there without a video: a cover, and what plays
fn sound<E>(player: &Player<E>) -> Part {
    let p = &player.playing;
    Part::new("view", "sound", |id, page| {
        let round = if player.has_side() {
            "rounded-l-concentric"
        } else {
            "rounded-concentric"
        };
        let class = format!(
            "absolute inset-0 pb-24 pt-12 px-8 flex flex-col items-center justify-center gap-1 \
                     bg-surface {round}"
        );
        page.view(id, &class, |page| {
            let side = (player.space.1 - 250.0).clamp(80.0, 420.0);
            if p.is_cover && p.video.1 > 0.0 {
                let width = side * (p.video.0 / p.video.1).min(2.0);
                let props = [
                    val("class", "rounded-lg shadow-lg mb-4 shrink-0"),
                    val("width", format!("{width:.0}")),
                    val("height", format!("{side:.0}")),
                    val("background-image", "$buf(video)"),
                ];
                page.put("view", "cover", &props);
            } else {
                let class =
                    "rounded-2xl bg-control/40 mb-4 shrink-0 flex items-center justify-center";
                let side = side.min(200.0);
                let props = [
                    val("class", class),
                    val("width", format!("{side:.0}")),
                    val("height", format!("{side:.0}")),
                ];
                page.put_with("view", "cover", &props, |page| {
                    let icon = [
                        val("name", "fd:audio-x-generic sf:music.note"),
                        val("size", format!("{:.0}", side * 0.6)),
                    ];
                    page.put("icon", "cover-icon", &icon);
                });
            }
            let class = "text-lg font-semibold text-fg truncate max-w-full";
            page.text("sound-title", &p.title, class);
            let about = [&p.artist, &p.album];
            let about = about.into_iter().filter(|t| !t.is_empty());
            let about = about.map(String::as_str).collect::<Vec<_>>().join("  ·  ");
            let about = match &p.error {
                Some(error) => format!("It can’t be played: {error}"),
                None => about,
            };
            page.text(
                "sound-about",
                &about,
                "text-sm text-fg-muted truncate max-w-full",
            );
        });
    })
}

/// At the top, next to the buttons of the window
fn title<E: Engine>(player: &Player<E>) -> Part {
    let title = match player.has_video() {
        true => player.playing.title.clone(),
        false => String::new(),
    };
    Part::new("view", "top", |id, page| {
        let back = if player.has_video() {
            "bg-black/40"
        } else {
            ""
        };
        let class = format!(
            "absolute left-0 right-0 top-0 h-safe-top-or-11 px-safe-top-or-4 flex items-center rounded-concentric {back}"
        );
        page.view(id, &class, |page| {
            let class = "text-sm font-semibold text-white truncate flex-1 text-center";
            page.text("top-title", &title, class);
        });
    })
}

fn controls<E>(player: &Player<E>) -> Part {
    let p = &player.playing;
    let button = |page: &mut Page, name: &str, icon: &str, label: &str, size: u32| {
        let props = [
            val(
                "class",
                "w-9 h-9 rounded-full flex items-center justify-center shrink-0 hover:bg-hover \
                 active:bg-control",
            ),
            val("events", "pointerdown"),
            val("aria-label", label),
        ];
        page.put_with("view", &format!("do-{name}"), &props, |page| {
            let props = [val("name", icon), val("size", size.to_string())];
            page.put("icon", &format!("icon-{name}"), &props);
        });
    };
    Part::new("view", "bottom", |id, page| {
        let class = "absolute left-0 right-0 bottom-0 px-4 pb-safe-offset-4 flex flex-row justify-center \
                     pointer-events-none";
        page.view(id, class, |page| {
            let class = "w-full max-w-[640px] flex flex-col gap-1 px-6 pt-4 pb-2.5 rounded-2xl \
                         bg-raised/85 dark:bg-raised/90 contrast-more:bg-raised backdrop-blur-[8px] \
                         bubble dark:bubble-200 mirror-150 dark:mirror-200 film-60 dark:film-40 ripple shadow-xl \
                         pointer-events-auto";
            // What is pressed next to a button isn't for the video.
            let props = [val("class", class), val("events", "click,dblclick")];
            page.put_with("view", "panel", &props, |page| {
                page.view("line", "w-full flex flex-row items-center gap-3", |page| {
                    let class = "text-xs text-fg-muted w-12 shrink-0 tabular-nums";
                    page.text("time", &time(p.position), &format!("{class} text-right"));
                    let props = [
                        val("min", "0"),
                        val("max", format!("{:.2}", p.duration.max(0.1))),
                        val("step", "0.1"),
                        val("value", format!("{:.1}", p.position.min(p.duration))),
                        val("events", "input,change"),
                        flag("plain"),
                    ];
                    page.view("seek-box", "flex-1 min-w-0 flex flex-col", |page| {
                        page.put("slider", "seek", &props);
                    });
                    let left = p.duration - p.position;
                    page.text("left", &format!("−{}", time(left)), class);
                });
                page.view("buttons", "w-full flex flex-row items-center", |page| {
                    page.view("loud-box", "flex-1 basis-0 flex flex-row items-center gap-1", |page| {
                        let icon = match p.volume {
                            _ if p.is_mute => "sf:speaker.slash.fill fd:audio-volume-muted",
                            0.0 => "sf:speaker.fill fd:audio-volume-low",
                            _ => "sf:speaker.wave.2.fill fd:audio-volume-high",
                        };
                        button(page, "mute", icon, "Mute", 20);
                        let volume = if p.is_mute { 0.0 } else { p.volume.min(100.0) };
                        let props = [
                            val("min", "0"),
                            val("max", "100"),
                            val("value", format!("{volume:.0}")),
                            val("events", "input,change"),
                            flag("plain"),
                        ];
                        page.view("loud-line", "w-20 flex flex-col", |page| {
                            page.put("slider", "loud", &props);
                        });
                    });
                    button(page, "previous", "sf:backward.fill fd:media-skip-backward", "Previous", 22);
                    let is_paused = p.is_paused || player.is_over;
                    let (icon, label) = match is_paused {
                        true => ("sf:play.fill fd:media-playback-start", "Play"),
                        false => ("sf:pause.fill fd:media-playback-pause", "Pause"),
                    };
                    button(page, "play-pause", icon, label, 28);
                    button(page, "next", "sf:forward.fill fd:media-skip-forward", "Next", 22);
                    let class = "flex-1 basis-0 flex flex-row items-center justify-end gap-1";
                    page.view("more", class, |page| {
                        if p.speed != 1.0 {
                            let speed = format!("{}×", p.speed);
                            page.text("speed", &speed, "text-xs text-fg-muted mr-1");
                        }
                        if player.files.len() > 1 {
                            button(page, "list", "sf:list.bullet fd:view-list", "List", 20);
                        }
                        let icon = "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen";
                        button(page, "full", icon, "Full screen", 20);
                    });
                });
            });
        });
    })
}

/// The list of files, if there are several
fn side<E>(player: &mut Player<E>, page: &mut Page) {
    let is_shown = player.has_side();
    let class = match is_shown {
        true => format!(
            "w-[{LIST}px] h-full shrink-0 flex-col bg-surface border-l border-line-faint rounded-r-concentric pt-11"
        ),
        false => "hidden".to_owned(),
    };
    page.patch("view", "side", &[val("class", class)]);
    let round = if is_shown {
        "rounded-l-concentric"
    } else {
        "rounded-concentric"
    };
    let class = format!("relative flex-1 min-w-0 h-full overflow-clip {round}");
    page.patch("view", "stage", &[val("class", class)]);
    let props = [
        val("count", player.files.len().to_string()),
        val("selected", player.at.to_string()),
        val("item-height", "32"),
        val("class", "w-full flex-1 min-h-0"),
    ];
    if !std::mem::replace(&mut player.list, true) {
        page.patch_with("view", "side", |page| page.put("list-view", "list", &props));
    } else {
        page.patch("list-view", "list", &props[..2]);
    }
    let range = player.range.0..player.range.1.min(player.files.len());
    let items = range.map(|i| {
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex flex-row items-center px-3 gap-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let look = if i == player.at { "font-semibold" } else { "" };
                let class = format!("text-sm text-fg truncate flex-1 {look}");
                page.text(&format!("{id}-t"), &name_of(&player.files[i]), &class);
            });
        })
    });
    let items = items.collect();
    player.items.update_in("list-view", "list", items, page);
}

fn menus<E>(player: &Player<E>) -> Vec<Part> {
    let p = &player.playing;
    let mut all = Vec::new();
    for (title, items) in MENUS {
        all.push(Part::new(
            "menu-item",
            format!("title-{title}"),
            |id, page| {
                page.put_with("menu-item", id, &[val("label", title)], |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line-{title}-{i}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", *label)];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        let checked = match *name {
                            "repeat" => Some(p.repeats),
                            "full" => Some(player.is_full),
                            "list" => Some(player.has_list),
                            _ => None,
                        };
                        props.extend(checked.map(|_| val("type", "checkbox")));
                        props.extend(checked.filter(|c| *c).map(|_| flag("checked")));
                        page.put("menu-item", &format!("menu-{name}"), &props);
                    }
                });
            },
        ));
    }
    for (title, kind) in [("Sound", "audio"), ("Subtitles", "sub")] {
        let tracks = p.tracks.iter().filter(|t| t.kind == kind);
        let tracks: Vec<_> = tracks.collect();
        let part = Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", title)], |page| {
                if kind == "audio" {
                    for (name, label, keys) in [
                        ("louder", "Louder", "Up"),
                        ("quieter", "Quieter", "Down"),
                        ("mute", "Mute", "M"),
                    ] {
                        let mut props = vec![val("label", label), val("shortcut", keys)];
                        props.extend((name == "mute").then(|| val("type", "checkbox")));
                        props.extend((name == "mute" && p.is_mute).then(|| flag("checked")));
                        page.put("menu-item", &format!("menu-{name}"), &props);
                    }
                    if !tracks.is_empty() {
                        page.put("menu-item", "line-tracks", &[val("type", "separator")]);
                    }
                } else {
                    let mut props = vec![val("label", "None"), val("type", "radio")];
                    let is_none = !tracks.iter().any(|t| t.is_chosen);
                    props.extend(is_none.then(|| flag("checked")));
                    page.put("menu-item", "menu-no-subtitles", &props);
                }
                for track in &tracks {
                    let mut props = vec![val("label", &*track.label), val("type", "radio")];
                    props.extend(track.is_chosen.then(|| flag("checked")));
                    page.put("menu-item", &format!("menu-{kind}-{}", track.id), &props);
                }
            });
        });
        all.insert(all.len() - 1, part);
    }
    all
}
