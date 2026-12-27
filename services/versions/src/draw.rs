//! What the window looks like.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use byo::Prop;
use byo_kit::diff::{Diff, Kind};
use byo_kit::out::{clean, flag, val};
use byo_kit::page::{Page, Part, cut, flag_if, shorten};
use byo_kit::split::{self, Panes};
use jiff::{Timestamp, Zoned};

use crate::look::{Item, Loaded, MOST, Preview};
use crate::repo::Version;
use crate::state::{Change, State};
use crate::tools::Trouble;
use crate::window::{Stage, Window};

/// It belongs to Files, in the dock and so on.
pub const APP: &str = "org.byo.Explorer";

/// What the width of the sidebar is remembered as
const NAME: &str = "org.byo.Versions";

const ICON: &str = "sf:clock.arrow.circlepath fd:document-open-recent";

/// How much of a comparison is shown
const LINES: usize = 1500;
const LETTERS: usize = 150_000;

pub fn title(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    clean(&name.to_string_lossy(), 200).replace('\n', " ")
}

pub fn author(version: &Version) -> String {
    match version.author.trim() {
        "" => "an unknown author".to_owned(),
        name => cut(&clean(name, 200).replace('\n', " "), 40),
    }
}

/// When something was, in few words
pub fn time(seconds: i64, now: &Zoned) -> String {
    let time = Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH);
    let time = time.to_zoned(now.time_zone().clone());
    let day = time.date();
    let format = match () {
        () if day == now.date() => "today at %H:%M",
        () if now.date().yesterday().is_ok_and(|y| y == day) => "yesterday at %H:%M",
        () if day.year() == now.year() => "%b %-d at %H:%M",
        () => "%b %-d, %Y at %H:%M",
    };
    time.strftime(format).to_string()
}

/// The same at the start of a line
fn time_alone(seconds: i64, now: &Zoned) -> String {
    let text = time(seconds, now);
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

pub fn window_props(path: &Path, title: &str) -> Vec<Prop> {
    vec![
        val("title", format!("{title} – Versions")),
        val("path", path.to_string_lossy()),
    ]
}

pub fn window(path: &Path, title: &str, page: &mut Page) {
    let mut window = window_props(path, title);
    window.extend([
        val("app-id", APP),
        val("width", "920"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "360"),
    ]);
    let class =
        "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", "Versions");
                page.view("side-top", "w-full desktop:h-safe-top shrink-0", |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "46"),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                page.put("list-view", "list", &list);
                page.view("side-end", "w-full flex-col shrink-0", |_| ());
            };
            split::split(page, NAME, 300, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", NAME), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar", &bar);
                    page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
                });
            });
        });
    });
}

pub fn all(window: &mut Window, page: &mut Page) {
    let has_items = window.loaded().is_some_and(|l| !l.items.is_empty());
    let has_one = window.chosen.is_some() || !has_items;
    let is_narrow = window.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    let can_go_back = is_narrow && window.chosen.is_some() || window.from.is_some();
    split::allow_back(page, can_go_back);
    let bar = split::with_toggle(bar(window, can_go_back), panes);
    window.drawn.bar.update_in("toolbar", "bar", bar, page);
    list(window, page);
    let stage = stage(window);
    window.drawn.stage.update("stage", stage, page);
}

fn bar(window: &Window, can_go_back: bool) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if can_go_back {
        all.push(icon(
            "back",
            "sf:chevron.left fd:go-previous",
            "Back",
            false,
        ));
    }
    let path = val("path", window.path.to_string_lossy());
    let repository = window.loaded().map(|l| l.repo.name());
    let note = repository.map(|name| val("note", cut(&clean(&name, 200), 60)));
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "90"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let window = Some(val("window", "w"));
            let props: Vec<Prop> = [Some(path), note, window].into_iter().flatten().collect();
            page.put("document-title", "document", &props);
        });
    }));
    if window.loaded().is_some_and(|l| l.is_folder) {
        let can = match window.item() {
            Some(Item::Change(c)) => !matches!(c.state, State::Added | State::Untracked),
            _ => false,
        };
        all.push(icon("versions", ICON, "Browse Versions", !can));
        return all;
    }
    let can = window.can_restore();
    all.push(icon(
        "copy",
        "sf:doc.badge.plus fd:document-save-as",
        "Restore a Copy",
        !can,
    ));
    all.push(icon(
        "restore",
        "sf:arrow.uturn.backward fd:document-revert fd:edit-undo",
        "Restore",
        !can,
    ));
    all
}

// -- The list -------------------------------------------------------------------

fn list(window: &mut Window, page: &mut Page) {
    let loaded = window.loaded().cloned();
    let items = loaded.as_deref().map_or(&[][..], |l| &l.items[..]);
    let count = items.len();
    let chosen = window.chosen.map_or(String::new(), |i| i.to_string());
    let props = [val("count", count.to_string()), val("selected", chosen)];
    page.patch("list-view", "list", &props);
    // It says which ones it needs once it knows how many there are.
    let range = window.range.0.min(count)..window.range.1.min(count);
    let new = range.map(|i| item(i, &items[i], window.chosen == Some(i), &window.now));
    let new = new.collect();
    window.drawn.items.update_in("list-view", "list", new, page);
    let mut end = Vec::new();
    if loaded.is_some_and(|l| l.has_more) {
        end.push(Part::new("text", "more", |id, page| {
            let text = format!("Only the last {MOST} versions are shown.");
            page.text(id, &text, "w-full text-xs text-fg-muted px-4 py-2");
        }));
    }
    window.drawn.side.update("side-end", end, page);
}

fn item(index: usize, item: &Item, is_chosen: bool, now: &Zoned) -> Part {
    let (title, note) = match item {
        Item::Current => ("Current Version".to_owned(), "Not committed".to_owned()),
        Item::Version(version) => {
            let author = cut(&clean(&version.author, 200).replace('\n', " "), 40);
            let time = time_alone(version.time, now);
            let note = match author.trim() {
                "" => time,
                author => format!("{author} · {time}"),
            };
            (message(version), note)
        }
        Item::Change(change) => (title(&change.path), describe(change)),
    };
    let class = |text: &str, name: &str| {
        let selected = if is_chosen {
            format!(" {name}-selected")
        } else {
            String::new()
        };
        format!("{text} w-full truncate {name}{selected}")
    };
    Part::new("list-item", format!("item-{index}"), |id, page| {
        let props = [
            val("index", index.to_string()),
            val("class", "w-full h-full flex-col justify-center px-2"),
        ];
        page.put_with("list-item", id, &props, |page| {
            let of_title = class("text-sm", "skin-list-label");
            page.text(&format!("{id}-title"), &title, &of_title);
            let of_note = class("text-xs", "skin-list-detail-label");
            page.text(&format!("{id}-note"), &note, &of_note);
        });
    })
}

fn message(version: &Version) -> String {
    match version.title.trim() {
        "" => "No Description".to_owned(),
        text => clean(text, 200).replace('\n', " "),
    }
}

/// What happened to a file, and where it is
fn describe(change: &Change) -> String {
    let what = change.state.label();
    let parent = change
        .path
        .parent()
        .map(|p| p.to_string_lossy().into_owned());
    let place = match &change.from {
        Some(old) => Some(format!("from “{}”", shorten(&title(old), 30))),
        None => parent.filter(|p| !p.is_empty()).map(|p| shorten(&p, 40)),
    };
    match (place, change.from.is_some()) {
        (None, _) => what.to_owned(),
        (Some(place), true) => format!("{what} {place}"),
        (Some(place), false) => format!("{what} · {place}"),
    }
}

// -- What is chosen --------------------------------------------------------------

fn stage(window: &Window) -> Vec<Part> {
    let loaded = match &window.stage {
        Stage::Loading => return vec![empty("loading", "", "Loading…")],
        Stage::Trouble(trouble) => return vec![problem(window, trouble)],
        Stage::Ready(loaded) => loaded,
    };
    let Some(item) = window.item() else {
        return vec![nothing(loaded)];
    };
    let mut all = vec![head(window, item)];
    all.extend(window.note.as_ref().map(note));
    let Some(look) = &window.look else {
        all.push(empty("loading", "", "Loading…"));
        return all;
    };
    all.push(match (window.is_diff(), &look.diff, &look.preview) {
        (true, Some(diff), _) if diff.hunks.is_empty() => {
            empty("same", "", "No changes to the content")
        }
        (true, Some(diff), _) => changes(diff),
        (true, None, _) => empty("same", "", "The changes in this file can’t be shown."),
        (_, _, Preview::File(path, time)) => preview(path, time),
        (_, _, Preview::Gone) => empty("gone", "", "The file was deleted in this version."),
        (_, _, Preview::Folder) => empty("folder", "", "All items in this folder are new."),
        (_, _, Preview::Trouble(trouble)) => empty("trouble", "", &trouble.text()),
    });
    all
}

fn head(window: &Window, item: &Item) -> Part {
    let (title, detail) = match item {
        Item::Current => (
            "Current Version".to_owned(),
            "Changes since the last commit".to_owned(),
        ),
        Item::Version(version) => {
            let time = time_alone(version.time, &window.now);
            let id: String = version.id.chars().take(8).collect();
            let author = clean(&version.author, 200).replace('\n', " ");
            let all = [author.trim(), &*time, &*id];
            let all: Vec<&str> = all.into_iter().filter(|t| !t.is_empty()).collect();
            (message(version), all.join(" · "))
        }
        Item::Change(change) => {
            let title = title(&change.path);
            (title, describe(change))
        }
    };
    let mode = if window.is_diff() {
        "changes"
    } else {
        "preview"
    };
    Part::new("view", "head", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-3 px-5 pt-1 pb-3";
        page.view(id, class, |page| {
            page.view("head-text", "flex-1 min-w-0 flex-col", |page| {
                let class = "w-full text-base font-semibold text-fg truncate";
                page.text("head-title", &title, class);
                let class = "w-full text-xs text-fg-muted truncate";
                page.text("head-detail", &detail, class);
            });
            let props = [
                val("options", "preview=Preview\nchanges=Changes"),
                val("value", mode),
                val("class", "shrink-0"),
            ];
            page.put("segmented", "mode", &props);
        });
    })
}

fn note(done: &Result<String, String>) -> Part {
    let (text, color) = match done {
        Ok(text) => (text, "text-fg-muted"),
        Err(text) => (text, "text-danger"),
    };
    Part::new("text", "note", |id, page| {
        let class = format!("w-full shrink-0 text-sm px-5 pb-2 {color}");
        page.text(id, text, &class);
    })
}

fn preview(path: &Path, time: &str) -> Part {
    let props = [
        val("path", path.to_string_lossy()),
        val("modified", time),
        val("class", "w-full flex-1 min-h-0"),
        // In line with the heading
        val("inset", "20"),
    ];
    // It could be another kind of view for each file, so it is a new one.
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    let name = hash.finish();
    Part::new("view", format!("preview-{name:x}"), |id, page| {
        let class = "w-full flex-1 min-h-0 border-t border-line-faint";
        page.view(id, class, |page| {
            page.put("file-preview", &format!("{id}-file"), &props);
        });
    })
}

/// Lines from a file, which can have anything in them
fn plain(line: &str) -> String {
    let line = line.replace('\t', "    ");
    let is_odd =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    line.chars()
        .map(|c| if is_odd(c) { '\u{fffd}' } else { c })
        .collect()
}

fn changes(diff: &Diff) -> Part {
    Part::new("view", "changes", |id, page| {
        page.view(
            id,
            "w-full flex-1 min-h-0 flex-col border-t border-line-faint",
            |page| {
                page.scroll(
                    "lines",
                    "w-full flex-1 min-h-0",
                    "flex-col pt-2 pb-safe-or-3",
                    |page| {
                        draw_hunks(diff, page);
                    },
                );
            },
        );
    })
}

fn draw_hunks(diff: &Diff, page: &mut Page) {
    let count = format!("+{} −{}", diff.added, diff.removed);
    page.text("count", &count, "text-xs text-fg-muted px-5 pb-1");
    let (mut lines, mut letters) = (LINES, LETTERS);
    let mut left_out = 0;
    for (h, hunk) in diff.hunks.iter().enumerate() {
        if h > 0 && lines > 0 {
            let at = format!("Line {}", hunk.at.1);
            page.text(&format!("at-{h}"), &at, "text-xs text-fg-faint px-5 py-1");
        }
        for (r, run) in hunk.runs.iter().enumerate() {
            let (sign, class) = match run.kind {
                Kind::Same => (' ', "w-full flex-col px-5"),
                Kind::Old => ('−', "w-full flex-col px-5 bg-danger/15"),
                Kind::New => ('+', "w-full flex-col px-5 bg-success/15"),
            };
            let mut text = String::new();
            for line in &run.lines {
                let line = plain(line);
                if lines == 0 || line.len() > letters {
                    left_out += 1;
                    continue;
                }
                (lines, letters) = (lines - 1, letters - line.len());
                text += &format!("{sign} {line}\n");
            }
            if text.is_empty() {
                continue;
            }
            page.view(&format!("run-{h}-{r}"), class, |page| {
                let props = [
                    val("content", text.trim_end_matches('\n')),
                    val("class", "text-xs font-mono text-fg w-full break-words"),
                ];
                page.put("text", &format!("run-{h}-{r}-text"), &props);
            });
        }
    }
    if left_out > 0 {
        let text = match left_out {
            1 => "1 more line isn’t shown".to_owned(),
            more => format!("{more} more lines aren’t shown"),
        };
        page.text("left-out", &text, "text-xs text-fg-muted px-5 py-2");
    }
}

// -- Nothing to show --------------------------------------------------------------

fn empty(id: &str, title: &str, note: &str) -> Part {
    Part::new("view", format!("empty-{id}"), |id, page| {
        let class = "w-full flex-1 min-h-0 flex-col items-center justify-center gap-2 p-6";
        page.view(id, class, |page| {
            if !title.is_empty() {
                let class = "text-lg font-semibold text-fg text-center max-w-md";
                page.text(&format!("{id}-title"), title, class);
            }
            let class = "text-sm text-fg-muted text-center max-w-sm";
            page.text(&format!("{id}-note"), note, class);
        });
    })
}

fn nothing(loaded: &Loaded) -> Part {
    let name = shorten(&title(&loaded.path), 40);
    match (loaded.is_folder, loaded.items.is_empty()) {
        (_, false) => empty("none", "", "No Selection"),
        (true, _) => empty(
            "none",
            "No Changes",
            &format!("All changes in “{name}” are committed."),
        ),
        (false, _) => empty(
            "none",
            "No Versions",
            &format!("“{name}” hasn’t been committed yet."),
        ),
    }
}

fn problem(window: &Window, trouble: &Trouble) -> Part {
    let shown = window.installer.as_ref().map(|(_, i)| i.shown());
    let Some(shown) = shown.filter(|_| matches!(trouble, Trouble::Missing(_))) else {
        return empty("trouble", "Versions Aren’t Available", &trouble.text());
    };
    Part::new("view", "install", |id, page| {
        let class = "w-full flex-1 min-h-0 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| shown.draw("", page));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::TimeZone;

    #[test]
    fn times() {
        let now = Timestamp::from_second(1_777_800_000).unwrap();
        let now = now.to_zoned(TimeZone::UTC);
        assert_eq!(time(1_777_799_940, &now), "today at 09:19");
        assert_eq!(
            time_alone(1_777_799_940 - 86_400, &now),
            "Yesterday at 09:19"
        );
        assert_eq!(time(1_767_225_600, &now), "Jan 1 at 00:00");
        assert_eq!(time(0, &now), "Jan 1, 1970 at 00:00");
    }

    #[test]
    fn what_happened() {
        let mut change = Change::new("src/a.rs", State::Modified);
        assert_eq!(describe(&change), "Modified · src");
        (change.state, change.from) = (State::Renamed, Some("src/b.rs".into()));
        assert_eq!(describe(&change), "Renamed from “b.rs”");
        assert_eq!(describe(&Change::new("a", State::Untracked)), "Not tracked");
    }

    #[test]
    fn odd_lines() {
        assert_eq!(plain("a\tb\u{1b}[1m\u{202e}"), "a    b\u{fffd}[1m\u{fffd}");
    }
}
