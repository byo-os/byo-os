//! The menu bar, and the menus that open somewhere.

use byo::Prop;
use byo_kit::context;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc_later, trn};

use crate::downloads::State;
use crate::play::{Now, SLEEPS, SPEEDS, Sleep, What};
use crate::{App, Row, words};

/// A name, a label and keys for each item. A dash is a line.
type Entry = (&'static str, &'static str, &'static str);
const LINE: Entry = ("-", "", "");

pub const MENUS: [(&str, &[Entry]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("follow", tr_later!("Follow a Podcast…"), "Ctrl+N"),
            ("free-books", tr_later!("Find Free Audiobooks…"), ""),
            ("open", tr_later!("Open Audiobook…"), "Ctrl+O"),
            LINE,
            ("import", tr_later!("Import Podcasts…"), ""),
            ("export", tr_later!("Export Podcasts…"), ""),
            LINE,
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Playback"),
        &[
            ("play", tr_later!("Play"), "Space"),
            ("back", tr_later!("Skip Back 15 Seconds"), "Ctrl+Left"),
            (
                "forward",
                tr_later!("Skip Forward 30 Seconds"),
                "Ctrl+Right",
            ),
            LINE,
            ("previous", tr_later!("Previous Chapter"), "Ctrl+Shift+Left"),
            (
                "next",
                tr_later!("Next Chapter or Episode"),
                "Ctrl+Shift+Right",
            ),
            LINE,
            ("slower", tr_later!("Slower"), "Ctrl+["),
            ("faster", tr_later!("Faster"), "Ctrl+]"),
            ("speed", tr_later!("Speed"), ""),
            ("sleep", tr_later!("Sleep Timer"), ""),
            LINE,
            ("bookmark", tr_later!("Add Bookmark"), "Ctrl+D"),
            ("now", tr_later!("Go to Current Item"), "Ctrl+L"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            // Translators: The newest episodes
            ("latest", tr_later!("Latest"), "Ctrl+1"),
            ("queue", tr_later!("Up Next"), "Ctrl+2"),
            ("shows", tr_later!("Podcasts"), "Ctrl+3"),
            ("books", tr_later!("Audiobooks"), "Ctrl+4"),
            ("downloads", tr_later!("Downloads"), "Ctrl+5"),
            LINE,
            ("hide-played", tr_later!("Hide Played Episodes"), ""),
            ("refresh", tr_later!("Refresh"), "Ctrl+R"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Enter Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let now = app.now.as_ref();
    match name {
        "play" => now.is_some() || app.last().is_some(),
        "back" | "forward" | "previous" | "slower" | "faster" | "speed" | "sleep" | "now" => {
            now.is_some()
        }
        "next" => now.is_some() && app.has_next(),
        "bookmark" => matches!(now.map(|n| &n.what), Some(What::Book(_))),
        "sleep-part" => now.and_then(Now::part).is_some(),
        "export" => !app.library.shows().is_empty(),
        "refresh" => !app.library.shows().is_empty() || !app.books.all.is_empty(),
        "share" => app.subject().is_some_and(|row| app.link_of(&row).is_some()),
        _ => !name.starts_with("speed-") && !name.starts_with("sleep-") || now.is_some(),
    }
}

fn separator(id: &str, page: &mut Page) {
    page.put("menu-item", id, &[val("type", "separator")]);
}

pub fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, entry) in all.iter().enumerate() {
                        if entry.0 == "-" {
                            separator(&format!("line-{title}-{i}"), page);
                        } else {
                            item(app, title, entry, page);
                        }
                    }
                },
            );
        })
    });
    menus.collect()
}

fn item(app: &App, title: &str, (name, label, keys): &Entry, page: &mut Page) {
    let label = match *name {
        "play" if app.now.as_ref().is_some_and(Now::is_playing) => tr!("Pause"),
        "full" if app.is_full => tr!("Exit Full Screen"),
        _ => tr_now!(label),
    };
    let mut props = vec![val("label", label)];
    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
    props.extend(byo_kit::bar::standard(title, name));
    if *name == "hide-played" {
        props.push(val("type", "checkbox"));
        flag_if(&mut props, "checked", app.settings.is(name));
    }
    flag_if(&mut props, "disabled", !can(app, name));
    let id = format!("menu-{name}");
    match *name {
        "speed" | "sleep" => page.put_with("menu-item", &id, &props, |page| {
            entries_of(app, name, "menu", page);
        }),
        _ => page.put("menu-item", &id, &props),
    }
}

/// How fast it is, or when it stops by itself
fn entries_of(app: &App, which: &str, start: &str, page: &mut Page) {
    let mut entry = |name: String, label: String, is_on: bool| {
        let mut props = vec![val("label", label), val("type", "radio")];
        flag_if(&mut props, "checked", is_on);
        flag_if(&mut props, "disabled", !can(app, &name));
        page.put("menu-item", &format!("{start}-{name}"), &props);
    };
    if which == "speed" {
        let now = app.speed();
        for (i, speed) in SPEEDS.into_iter().enumerate() {
            let is_on = (speed - now).abs() < 0.01;
            entry(format!("speed-{i}"), words::speed(speed), is_on);
        }
        return;
    }
    let sleep = app.sleep;
    entry("sleep-off".into(), tr!("Off").into(), sleep.is_none());
    for minutes in SLEEPS {
        let is_on = matches!(sleep, Some(Sleep::At(_, m)) if m == minutes);
        entry(
            format!("sleep-{minutes}"),
            trn!("{count} Minute", "{count} Minutes", minutes),
            is_on,
        );
    }
    let is_part = matches!(sleep, Some(Sleep::Part(_)));
    entry("sleep-part".into(), tr!("End of Chapter").into(), is_part);
    let end = match app.now.as_ref().map(|n| &n.what) {
        Some(What::Book(_)) => tr!("End of Book"),
        _ => tr!("End of Episode"),
    };
    entry("sleep-end".into(), end.into(), sleep == Some(Sleep::End));
}

/// The same below a button
pub fn choices(app: &App, which: &str, at: &str, seat: &str, page: &mut Page) {
    let mut props = vec![val("at", at)];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("popup", "popup", &props, |page| {
        entries_of(app, which, "pop", page)
    });
}

/// What can be done with an episode, as `(name, label)`
pub fn of_episode(app: &App, id: &str) -> Vec<(&'static str, &'static str)> {
    let mark = app.library.mark(id);
    let is_queued = app.library.queue().iter().any(|i| i == id);
    let mut all = vec![("play-next", tr!("Play Next"))];
    all.push(match is_queued {
        true => ("remove-queue", tr!("Remove from Up Next")),
        false => ("add-queue", tr!("Add to Up Next")),
    });
    all.push(("-", ""));
    all.push(match (mark.file.is_empty(), app.downloads.of(id)) {
        (false, _) => ("remove-download", tr!("Remove Download")),
        (true, Some(_)) => ("remove-download", tr!("Cancel Download")),
        (true, None) => ("download", tr!("Download")),
    });
    all.push(match mark.is_played {
        true => ("played", tr!("Mark as Unplayed")),
        false => ("played", tr!("Mark as Played")),
    });
    all
}

/// The menu of the right button on something in a list
pub fn context(app: &App, row: &Row, event: &[Prop], page: &mut Page) {
    let play = |what: What| match app.now.as_ref() {
        Some(now) if now.what == what && now.is_playing() => tr!("Pause"),
        _ => tr!("Play"),
    };
    let line = ("-", "");
    let mut all = Vec::new();
    match row {
        Row::Episode(id) => {
            all.push(("play", play(What::Episode(id.clone()))));
            all.extend(of_episode(app, id));
            all.extend([
                line,
                ("show", tr!("Go to Podcast")),
                ("website", tr!("Open Website")),
                ("share", tr!("Share…")),
            ]);
        }
        Row::Show(_) => all.extend([
            ("refresh", tr!("Refresh")),
            ("all-played", tr!("Mark All as Played")),
            line,
            ("website", tr!("Open Website")),
            ("share", tr!("Share…")),
            line,
            ("unfollow", tr!("Unfollow…")),
        ]),
        Row::Book(path) => {
            all.push(("play", play(What::Book(path.clone()))));
            all.push(match app.books.mark(path).is_finished {
                true => ("played", tr!("Mark as Unfinished")),
                false => ("played", tr!("Mark as Finished")),
            });
            if app.books.is_other(path) {
                all.extend([line, ("remove-book", tr!("Remove from Audiobooks"))]);
            }
        }
        Row::Download(number) => {
            all.push(match app.downloads.find(*number).map(|d| &d.state) {
                Some(State::Paused) => ("resume", tr!("Resume")),
                Some(State::Failed(_)) => ("resume", tr!("Try Again")),
                _ => ("pause", tr!("Pause")),
            });
            all.push(("cancel", tr!("Cancel Download")));
        }
    }
    let has_link = app.link_of(row).is_some();
    let names = all.iter().map(|(name, _)| match *name {
        "-" => "-".to_owned(),
        name => format!("on-{name}"),
    });
    let names: Vec<_> = names.collect();
    let items = names.iter().zip(&all).map(|(id, (name, label))| {
        let can = has_link || !matches!(*name, "website" | "share");
        (id.as_str(), *label, can)
    });
    let items: Vec<context::Item> = items.collect();
    context::open("popup", event, &items, page);
}

/// Something to press that is only an icon. `name` says what it does, and `label` that for those who can't see it.
pub fn icon_button(id: &str, icon: &str, label: &str, size: u32, is_on: bool, page: &mut Page) {
    // For fingers, more than what one sees counts.
    let class =
        "w-8 h-8 phone:w-11 phone:h-11 shrink-0 flex-row items-center justify-center rounded-full";
    let class = match is_on {
        true => format!("{class} hover:bg-hover active:bg-control"),
        false => format!("{class} opacity-40"),
    };
    let mut props = vec![val("class", class), val("aria-label", label)];
    if is_on {
        props.extend([
            val("events", "click"),
            val("focusable", "controls"),
            val("title", label),
        ]);
    } else {
        props.push(flag("disabled"));
    }
    page.put_with("view", id, &props, |page| {
        let props = [
            val("name", icon),
            val("size", size.to_string()),
            val("class", "pointer-events-none"),
        ];
        page.put("icon", &format!("{id}-icon"), &props);
    });
}
