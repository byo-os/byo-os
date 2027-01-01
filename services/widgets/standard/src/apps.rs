//! What is going on in apps and daemons: what plays, what takes long, what was copied and so on.

use byo::tree::ObjectTree;
use byo_kit::dates;
use byo_kit::form;
use byo_kit::objects::{self, Object, is, local, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::plain;
use byo_kit::widgets::{Answers, Ask, Draw, Press, Provider, Question, Size, Timeline};
use byo_kit::{tr, trc, trn};

use crate::look::{self, rows};

pub struct Media;
pub struct Tasks;
pub struct Clipboard;
pub struct Shortcuts;
pub struct Capture;
pub struct Backup;
pub struct Wallpaper;

fn number(object: &Object, name: &str) -> f64 {
    text(object, name).parse().unwrap_or(0.0)
}

/// The one that plays, or else one that could go on
fn player(tree: &ObjectTree) -> Option<&Object> {
    let all = tree.objects_of_type("media-player");
    let of = |status: &str| all.iter().copied().find(|p| text(p, "status") == status);
    of("playing").or_else(|| of("paused"))
}

fn can(object: &Object, what: &str) -> bool {
    text(object, "can").split_whitespace().any(|c| c == what)
}

/// A round button of a player
fn control(page: &mut Page, action: &str, icon: &str, size: u32) {
    let side = size + 14;
    let class = format!(
        "w-[{side}px] h-[{side}px] shrink-0 rounded-full flex-row items-center justify-center bg-white/20"
    );
    page.action(action, (action, ""), &class, |page| {
        page.symbol(&format!("{action}-icon"), icon, size, "text-white");
    });
}

impl Provider for Media {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["media-player"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        let Some(player) = player(tree) else {
            return look::nothing(
                ask.now,
                "sf:music.note fd:audio-x-generic",
                tr!("Nothing Playing"),
                "",
            );
        };
        let title = match plain::line(text(player, "title"), 120) {
            title if title.is_empty() => plain::line(text(player, "app"), 120),
            title => title,
        };
        let artist = plain::line(text(player, "artist"), 120);
        let is_playing = text(player, "status") == "playing";
        let (length, position) = (number(player, "duration"), number(player, "position"));
        let is_small = ask.is(Size::Small);
        let class = "bg-linear-to-br from-[#ff6b7d] via-[#c93a8f] to-[#5a2fb0]";
        Timeline::new().at(ask.now, class, |page| {
            page.view("top", "w-full flex-row items-center gap-2.5", |page| {
                page.view("art", "w-11 h-11 shrink-0 rounded-lg bg-white/20 flex-row items-center justify-center shadow-sm", |page| {
                    let app = text(player, "app-id");
                    let icon = if app.is_empty() { "sf:music.note fd:audio-x-generic".into() } else { format!("app:{app} sf:music.note") };
                    page.symbol("art-icon", &icon, 34, "text-white");
                });
                if !is_small {
                    page.view("words", "flex-1 min-w-0 flex-col", |page| {
                        page.text("title", &title, "w-full truncate text-sm font-semibold text-white");
                        page.text("artist", &artist, "w-full truncate text-xs text-white/80");
                    });
                }
            });
            look::space(page, "gap");
            if is_small {
                page.text("title", &title, "w-full truncate text-xs font-semibold text-white");
                page.text("artist", &artist, "w-full mb-2 truncate text-[10px] text-white/80");
            } else if length > 0.0 {
                let rate = text(player, "rate").parse().unwrap_or(1.0_f64).max(0.1);
                let bar = "w-full h-1.5 mb-2.5 rounded-full bg-white/25 overflow-hidden";
                if is_playing {
                    // It goes on by itself, as nobody says so while it plays.
                    let since = ask.now - (position / 1000.0 / rate) as i64;
                    let until = since + (length / 1000.0 / rate) as i64;
                    let props = [
                        val("since", since.to_string()),
                        val("until", until.to_string()),
                        val("class", bar),
                        val("bar", "bg-white"),
                    ];
                    page.put("gauge", "position", &props);
                } else {
                    page.view("position", bar, |page| {
                        let class = format!("h-full w-[{:.1}%] rounded-full bg-white", position / length * 100.0);
                        page.view("position-full", &class, |_| ());
                    });
                }
            }
            page.view("buttons", "w-full flex-row items-center justify-center gap-3", |page| {
                if can(player, "previous") {
                    control(page, "previous", "sf:backward.fill fd:media-skip-backward", 16);
                }
                let icon = match is_playing {
                    true => "sf:pause.fill fd:media-playback-pause",
                    false => "sf:play.fill fd:media-playback-start",
                };
                control(page, "play-pause", icon, 20);
                if can(player, "next") {
                    control(page, "next", "sf:forward.fill fd:media-skip-forward", 16);
                }
            });
        })
    }

    fn press(&mut self, _: &Ask, press: &Press, tree: &ObjectTree, out: &SharedOut) {
        let what = match &*press.action {
            "play-pause" => "play-pause",
            "next" => "next",
            "previous" => "previous",
            _ => return,
        };
        if let Some(player) = player(tree) {
            out.batch(|em| em.event(what, 0, &player.id, &[]));
        }
    }
}

impl Provider for Tasks {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["task"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        const ICON: &str = "sf:checklist fd:view-list";
        let all = tree.objects_of_type("task");
        if all.is_empty() {
            return look::nothing(ask.now, ICON, tr!("No Tasks"), "app:byo-task-manager");
        }
        let count = if ask.is(Size::Large) { 7 } else { 3 };
        Timeline::new().at(ask.now, "", |page| {
            page.link(
                "all",
                "app:byo-task-manager",
                "w-full h-full flex-col",
                |page| {
                    look::title(
                        page,
                        ICON,
                        &trn!("{count} task", "{count} tasks", all.len()),
                        "text-fg-muted",
                    );
                    for (i, task) in all.iter().take(count).enumerate() {
                        let title = plain::line(text(task, "title"), 100);
                        let share = objects::share(task);
                        let id = format!("task-{i}");
                        page.view(&id, "w-full flex-col mt-2", |page| {
                            page.view(&format!("{id}-words"), "w-full flex-row gap-2", |page| {
                                let title = if title.is_empty() {
                                    text(task, "app-id")
                                } else {
                                    &title
                                };
                                page.text(
                                    &format!("{id}-title"),
                                    title,
                                    "flex-1 min-w-0 truncate text-xs font-medium text-fg",
                                );
                                let state = match text(task, "state") {
                                    "failed" => tr!("Failed").to_owned(),
                                    "done" => trc!("state", "Done").to_owned(),
                                    "paused" => tr!("Paused").to_owned(),
                                    _ => share
                                        .map(|s| format!("{:.0}%", s * 100.0))
                                        .unwrap_or_default(),
                                };
                                page.text(
                                    &format!("{id}-state"),
                                    &state,
                                    "shrink-0 text-xs text-fg-muted",
                                );
                            });
                            let props = [
                                val("value", format!("{:.3}", share.unwrap_or(0.0))),
                                val("max", "1"),
                                val("class", "w-full mt-1"),
                            ];
                            page.put("progress-bar", &format!("{id}-bar"), &props);
                        });
                    }
                },
            );
        })
    }
}

impl Provider for Clipboard {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["clipboard-history"]));
    }

    fn questions(&mut self, _: &Ask, _: &ObjectTree) -> Vec<Question> {
        vec![Question::new("entries", "clipboard:history", vec![])]
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, answers: &Answers) -> Timeline {
        let all = rows(
            answers.first().map_or(&[], |a| a),
            ["ids", "kinds", "titles"],
        );
        if all.is_empty() {
            let icon = "sf:doc.on.clipboard fd:edit-paste";
            return look::nothing(
                ask.now,
                icon,
                tr!("Nothing copied yet"),
                "app:byo-clipboard-history",
            );
        }
        let count = if ask.is(Size::Large) { 7 } else { 3 };
        Timeline::new().at(ask.now, "", |page| {
            page.view("all", "w-full h-full flex-col gap-1.5", |page| {
                for [id, kind, title] in all.iter().take(count) {
                    let (icon, color) = match &**kind {
                        "link" => ("sf:link fd:emblem-symbolic-link", "text-[#1f7be8]"),
                        "color" => ("sf:eyedropper fd:color-picker", "text-[#d83f9c]"),
                        "picture" => ("sf:photo fd:image-x-generic", "text-[#17a86b]"),
                        "files" => ("sf:doc fd:text-x-generic", "text-[#f0761b]"),
                        _ => ("sf:text.alignleft fd:text-x-generic", "text-fg-muted"),
                    };
                    let row = format!("row-{}", id.replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
                    let class = "w-full flex-1 min-h-0 flex-row items-center gap-2 px-2.5 rounded-lg bg-fg/10";
                    page.action(&row, ("copy", id), class, |page| {
                        page.symbol(&format!("{row}-icon"), icon, 16, color);
                        page.text(&format!("{row}-title"), &plain::line(title, 120), "flex-1 min-w-0 truncate text-xs font-medium text-fg");
                        page.symbol(&format!("{row}-copy"), "sf:doc.on.doc fd:edit-copy", 14, "text-fg-faint");
                    });
                }
            });
        })
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        if press.action == "copy" {
            let props = [val("id", &*press.value), val("seat", &*press.seat)];
            out.batch(|em| em.message("copy", "clipboard:history", &props));
        }
    }
}

/// What there is without any choice
const APPS: [&str; 8] = [
    "byo-explorer",
    "byo-browser",
    "byo-mailbox",
    "byo-notes",
    "byo-agenda",
    "byo-photos",
    "byo-terminal",
    "byo-preferences",
];

fn apps<'a>(
    ask: &'a Ask,
    tree: &'a ObjectTree,
    count: usize,
) -> Vec<(&'a str, Option<&'a Object>)> {
    let all = (0..count).map(|i| ask.config.or(&format!("app{i}"), APPS[i % APPS.len()]));
    let find = |id: &str| {
        tree.objects_of_type("application")
            .into_iter()
            .find(|a| local(&a.id) == id)
    };
    all.map(|id| (id, find(id))).collect()
}

impl Provider for Shortcuts {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["application"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        let (count, columns) = if ask.is(Size::Small) { (4, 2) } else { (8, 4) };
        let all = apps(ask, tree, count);
        Timeline::new().at(ask.now, "p-3", |page| {
            page.view("all", "w-full h-full flex-col justify-around", |page| {
                for (row, apps) in all.chunks(columns).enumerate() {
                    page.view(
                        &format!("row-{row}"),
                        "w-full flex-row justify-around",
                        |page| {
                            for (i, (id, app)) in apps.iter().enumerate() {
                                let place = format!("app-{}", row * columns + i);
                                let props = [
                                    val("open", format!("app:{id}")),
                                    val(
                                        "class",
                                        "w-12 h-12 rounded-xl flex-row items-center justify-center",
                                    ),
                                    val(
                                        "tooltip",
                                        app.map(|a| plain::line(text(a, "name"), 60))
                                            .unwrap_or_default(),
                                    ),
                                ];
                                page.put_with("view", &place, &props, |page| {
                                    page.symbol(
                                        &format!("{place}-icon"),
                                        &format!("app:{id}"),
                                        46,
                                        "",
                                    );
                                });
                            }
                        },
                    );
                }
            });
        })
    }

    fn settings(&mut self, ask: &Ask, tree: &ObjectTree, page: &mut Page) {
        let mut all: Vec<(String, &str)> = tree
            .objects_of_type("application")
            .into_iter()
            .filter(|a| !is(a, "hidden"))
            .map(|a| {
                (
                    plain::line(text(a, "name"), 60).replace('=', " "),
                    local(&a.id),
                )
            })
            .collect();
        all.sort_by_key(|(name, _)| name.to_lowercase());
        let all: Vec<String> = all
            .iter()
            .map(|(name, id)| format!("{id}={name}"))
            .collect();
        let count = if ask.is(Size::Small) { 4 } else { 8 };
        form::card("card", "", page, |page| {
            for i in 0..count {
                let id = format!("app{i}");
                form::row(
                    &format!("{id}-row"),
                    &tr!("App {number, number}", number = i + 1),
                    "",
                    page,
                    |page| {
                        form::select_as_wide(
                            &id,
                            &all.join("\n"),
                            ask.config.or(&id, APPS[i]),
                            "w-52",
                            page,
                        );
                    },
                );
            }
        });
    }
}

impl Provider for Capture {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["screen-recording"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        let is_on = !tree.objects_of_type("screen-recording").is_empty();
        let all = [
            (
                "screen",
                // Translators: Takes a picture of the whole screen
                tr!("Screen"),
                "sf:macwindow fd:view-fullscreen",
                "from-[#6aa9ff] to-[#2e6bea]",
            ),
            (
                "area",
                // Translators: Takes a picture of a selected part of the screen
                trc!("area", "Selection"),
                "sf:rectangle.dashed fd:select-rectangular",
                "from-[#74d680] to-[#219a52]",
            ),
            (
                "window",
                // Translators: Takes a picture of one window
                tr!("Window"),
                "sf:macwindow.on.rectangle fd:window-new",
                "from-[#b59bff] to-[#6b47dd]",
            ),
            (
                "record-screen",
                // Translators: A button that starts recording a video of the screen
                tr!("Record"),
                "sf:record.circle fd:media-record",
                "from-[#ff8a80] to-[#dd3a35]",
            ),
        ];
        let is_small = ask.is(Size::Small);
        Timeline::new().at(ask.now, "p-3", |page| {
            let rows = all.chunks(if is_small { 2 } else { 4 });
            page.view("all", "w-full h-full flex-col justify-around", |page| {
                for (row, tools) in rows.enumerate() {
                    page.view(&format!("row-{row}"), "w-full flex-row justify-around", |page| {
                        for (mode, label, icon, color) in tools {
                            page.view(&format!("{mode}-place"), "flex-1 min-w-0 flex-col items-center gap-1.5", |page| {
                                let side = if is_small { "w-11 h-11" } else { "w-14 h-14" };
                                let class = format!("{side} rounded-2xl shadow-sm flex-row items-center justify-center bg-linear-to-b {color}");
                                page.action(mode, ("show", mode), &class, |page| {
                                    page.symbol(&format!("{mode}-icon"), icon, 24, "text-white");
                                });
                                if !is_small {
                                    let label = if is_on && *mode == "record-screen" { tr!("Recording…") } else { label };
                                    page.text(&format!("{mode}-label"), label, "text-xs font-medium text-fg-muted");
                                }
                            });
                        }
                    });
                }
            });
        })
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        if press.action == "show" {
            out.batch(|em| em.message("show", "capture:capture", &[val("mode", &*press.value)]));
        }
    }
}

impl Provider for Backup {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["backup-place"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        const ICON: &str = "sf:clock.arrow.circlepath fd:document-revert";
        const APP: &str = "app:byo-backup-browser";
        let all = tree.objects_of_type("backup-place");
        let Some(place) = all.iter().max_by_key(|p| number(p, "last") as i64) else {
            return look::nothing(ask.now, ICON, tr!("Backups aren’t set up"), APP);
        };
        let (state, last) = (text(place, "state"), number(place, "last") as i64);
        let (class, title) = match state {
            "running" => (
                "bg-linear-to-br from-[#3aa0ff] to-[#2456dd]",
                tr!("Backing Up…"),
            ),
            "failed" => (
                "bg-linear-to-br from-[#ff7a6e] to-[#c22a26]",
                tr!("Backup Failed"),
            ),
            // Two weeks without one are worth a look.
            _ if ask.now - last > 14 * 86_400 => (
                "bg-linear-to-br from-[#ffb14a] to-[#e0701b]",
                tr!("Backup Is Old"),
            ),
            _ => (
                "bg-linear-to-br from-[#4fd08c] to-[#12835c]",
                tr!("Backed Up"),
            ),
        };
        let name = plain::line(text(place, "name"), 60);
        let when = match last {
            0 => tr!("Never").to_owned(),
            last => dates::moment(last, &ask.time()),
        };
        Timeline::new()
            .at(ask.now, class, |page| {
                page.link(
                    "all",
                    APP,
                    "w-full h-full flex-col justify-between",
                    |page| {
                        page.symbol("icon", ICON, 32, "text-white");
                        page.view("words", "w-full flex-col", |page| {
                            page.text(
                                "title",
                                title,
                                "w-full truncate text-sm font-semibold text-white",
                            );
                            page.text(
                                "when",
                                &format!("{when} · {name}"),
                                "w-full truncate text-xs text-white/85",
                            );
                            if state != "running" {
                                let button = "self-start mt-2 px-3 py-1 rounded-full bg-white/25";
                                page.action("start", ("start", ""), button, |page| {
                                    page.text(
                                        "start-label",
                                        tr!("Back Up Now"),
                                        "text-xs font-semibold text-white",
                                    );
                                });
                            }
                        });
                    },
                );
            })
            .reload(ask.now + 3600)
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        if press.action == "start" {
            out.batch(|em| em.message("start", "backup:backups", &[]));
        }
    }
}

impl Provider for Wallpaper {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["wallpaper"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        // Only those from the web have a picture that can be another one.
        let all = tree.objects_of_type("wallpaper").into_iter();
        let Some(now) = all.into_iter().find(|w| is(w, "picture")) else {
            let icon = "sf:photo.artframe fd:preferences-desktop-wallpaper";
            let words = tr!("Choose a source for wallpapers in Settings");
            return look::nothing(ask.now, icon, words, "app:byo-preferences");
        };
        let (title, by) = (
            plain::line(text(now, "title"), 120),
            plain::line(text(now, "by"), 120),
        );
        Timeline::new().at(ask.now, "p-0", |page| {
            let props = [
                val("path", text(now, "path")),
                val("width", format!("{:.0}", ask.width)),
                val("height", format!("{:.0}", ask.height)),
                byo_kit::out::flag("fill"),
                val("class", "absolute inset-0"),
            ];
            page.put("thumbnail", "picture", &props);
            let class = "absolute left-0 right-0 bottom-0 px-3 pt-6 pb-2.5 flex-row items-end gap-2 bg-linear-to-t from-black/70 to-transparent";
            page.view("bottom", class, |page| {
                page.view("words", "flex-1 min-w-0 flex-col", |page| {
                    page.text("title", &title, "w-full truncate text-xs font-semibold text-white");
                    page.text("by", &by, "w-full truncate text-[10px] text-white/80");
                });
                let button = "w-8 h-8 shrink-0 rounded-full bg-white/25 flex-row items-center justify-center";
                page.action("next", ("next", ""), button, |page| {
                    page.symbol("next-icon", "sf:arrow.clockwise fd:view-refresh", 16, "text-white");
                });
            });
        })
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        if press.action == "next" {
            out.batch(|em| em.request("next", 0, "wallpapers:all", &[]));
        }
    }
}
