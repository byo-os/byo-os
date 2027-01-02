//! What is on the pages. All IDs on one begin with its number, as there are two at a time.

use std::path::PathBuf;

use byo_feeds::Item;
use byo_feeds::transcript::Line;
use byo_kit::empty::Empty;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{form, formats};
use byo_kit::{tr, trc, trn};

use crate::books::{self, Book};
use crate::downloads::State;
use crate::draw::{BOOKS, Numbers, Pane};
use crate::library::{Show, id_of};
use crate::menus::{self, icon_button};
use crate::notes::{self, Kind};
use crate::play::{self, What};
use crate::{App, Row, Tab, View, words};

const PODCASTS: &str = "sf:mic fd:audio-input-microphone";
const DOWNLOADS: &str = "sf:arrow.down.circle fd:folder-download";
const PLAY: &str = "sf:play.fill fd:media-playback-start";
const PAUSE: &str = "sf:pause.fill fd:media-playback-pause";

/// The content of a page that scrolls as a whole
const SCROLLED: &str = "flex-col items-center px-5 pt-5 pb-safe-offset-5";
const COLUMN: &str = "w-full max-w-2xl flex-col gap-5 flex-1";

/// Something with that many paragraphs isn't for reading in here.
const MOST_PARAGRAPHS: usize = 1000;
/// About as many characters of a transcript are together.
const PASSAGE: usize = 400;

/// A name for a podcast, also before its feed was there
pub fn name(show: &Show) -> &str {
    match show.title.is_empty() {
        true => byo_feeds::address::short(&show.url),
        false => &show.title,
    }
}

fn title_of(item: &Item) -> String {
    match item.title.is_empty() {
        true => cut(&item.excerpt(80), 80),
        false => item.title.clone(),
    }
}

pub fn title(app: &App, view: &View) -> String {
    match view {
        // Translators: The newest episodes
        View::Latest => tr!("Latest").into(),
        View::Queue => tr!("Up Next").into(),
        View::Shows => tr!("Podcasts").into(),
        View::Books => tr!("Audiobooks").into(),
        View::Downloads => tr!("Downloads").into(),
        View::Show(number) => app
            .library
            .show(*number)
            .map_or(tr!("Podcast"), name)
            .to_owned(),
        View::Episode(_) => tr!("Episode").into(),
        View::Book(_) => tr!("Audiobook").into(),
        View::Follow => tr!("Follow a Podcast").into(),
        View::FreeBooks => tr!("Free Audiobooks").into(),
    }
}

/// The type of the list on it, if it has one
pub fn kind(view: &View) -> Option<&'static str> {
    match view {
        View::Latest | View::Downloads | View::Show(_) => Some("list-view"),
        View::Shows | View::Books => Some("grid-view"),
        _ => None,
    }
}

/// What is in that list
pub fn list(app: &App, view: &View) -> Vec<Row> {
    let hides = app.settings.is("hide-played");
    let is_shown = |id: &String| !hides || !app.library.mark(id).is_played;
    match view {
        View::Latest => {
            let all = app.library.latest().iter().filter(|id| is_shown(id));
            all.cloned().map(Row::Episode).collect()
        }
        View::Show(number) => {
            let items = app
                .library
                .show(*number)
                .map(|s| &s.items[..])
                .unwrap_or_default();
            let all = items.iter().map(|i| id_of(*number, &i.id));
            all.filter(is_shown).map(Row::Episode).collect()
        }
        View::Downloads => {
            let coming = app.downloads.all.iter().map(|d| Row::Download(d.number));
            coming
                .chain(app.library.downloaded().into_iter().map(Row::Episode))
                .collect()
        }
        View::Shows => {
            let all = app.library.shows().iter();
            all.map(|s| Row::Show(s.number)).collect()
        }
        View::Books => {
            let all = app.books.all.iter();
            all.map(|b| Row::Book(b.path.clone())).collect()
        }
        _ => Vec::new(),
    }
}

// -- Pieces -------------------------------------------------------------------------

/// A square picture. `version` is something that is different when the picture is.
pub fn cover(
    id: &str,
    (path, version): (Option<PathBuf>, &str),
    size: u32,
    icon: &str,
    page: &mut Page,
) {
    let round = match size {
        0..32 => "rounded-sm",
        32..80 => "rounded-md",
        _ => "rounded-lg",
    };
    let class = format!(
        "w-[{size}px] h-[{size}px] shrink-0 flex-row items-center justify-center {round} overflow-clip \
         bg-control/40 pointer-events-none"
    );
    page.view(id, &class, |page| {
        let Some(path) = path else {
            let props = [
                val("name", icon),
                val("size", (size * 45 / 100).to_string()),
                val("class", "opacity-50"),
            ];
            return page.put("icon", &format!("{id}-icon"), &props);
        };
        let props = [
            val("path", path.to_string_lossy()),
            val("size", size.to_string()),
            val("modified", version),
            flag("fill"),
        ];
        page.put("thumbnail", &format!("{id}-picture"), &props);
    });
}

fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    page.put("button", id, &props);
}

/// An empty page of the pane `p`
fn nothing(p: &str, icon: &str, nothing: Empty, page: &mut Page) {
    nothing.icon(icon).draw(&format!("{p}-nothing"), page);
}

/// How much of something is left, or how long it is
fn length(position: f64, duration: f64) -> Option<String> {
    let rest = duration - position;
    match duration > 0.0 {
        true if position > 0.0 && rest > 0.0 => {
            Some(tr!("{duration} left", duration = words::length(rest)))
        }
        true => Some(words::length(duration)),
        false => None,
    }
}

/// When an episode is from, and how long it is
fn details(app: &App, id: &str, item: &Item) -> String {
    let mark = app.library.mark(id);
    let day = item
        .time()
        .map(|t| words::day(t.as_second(), app.now_at, &app.zone));
    let length = match mark.is_played {
        // Translators: The state of an episode
        true => Some(tr!("Played").to_owned()),
        false => length(mark.position, app.library.duration(id)),
    };
    let all: Vec<_> = day.into_iter().chain(length).collect();
    all.join(" · ")
}

fn is_playing(app: &App, what: &What) -> bool {
    app.now_playing()
        .is_some_and(|n| n.what == *what && n.is_playing())
}

/// How far a download is, in words
fn progress(app: &App, number: u64) -> (String, Option<f64>, &'static str) {
    let Some(download) = app.downloads.find(number) else {
        return (String::new(), None, "");
    };
    let count = download.files.len();
    let how_much = match (count, download.total) {
        (1, 0) => formats::bytes(download.done),
        (1, total) => formats::part(download.done, total),
        (count, _) => trn!(
            "{number} of {count} file",
            "{number} of {count} files",
            count,
            number = download.at
        ),
    };
    match &download.state {
        // Translators: The state of a download that hasn’t begun yet
        State::Waiting => (tr!("Waiting").into(), download.share(), ""),
        State::Running => (how_much, download.share(), ""),
        State::Paused => (
            tr!("Paused · {progress}", progress = how_much),
            download.share(),
            "paused",
        ),
        State::Failed(trouble) => (
            trouble.clone(),
            Some(download.share().unwrap_or(0.0)),
            "error",
        ),
    }
}

// -- Lists ----------------------------------------------------------------------------

/// The list, whose items come on their own
fn put_list(app: &App, pane: &Pane, page: &mut Page) {
    let p = format!("p{}", pane.serial);
    let at = pane.selected.as_ref();
    let at = at.and_then(|row| pane.list.iter().position(|r| r == row));
    let mut props = vec![
        val("count", pane.list.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
        val("tap", "open"),
        val("class", "w-full flex-1 min-h-0"),
        flag("refreshes"),
    ];
    flag_if(&mut props, "refreshing", !app.busy.is_empty());
    let kind = kind(&pane.view).unwrap_or("list-view");
    if kind == "grid-view" {
        props.extend([val("item-width", "152"), val("item-height", "200")]);
    } else {
        props.push(val("item-height", "60"));
        // All of this is in the menu of an episode, too.
        if pane.view != View::Downloads {
            props.extend([
                val(
                    "swipe",
                    format!(
                        "add-queue={},sf:list.bullet fd:view-list",
                        trc!("button", "Up Next")
                    ),
                ),
                val(
                    "swipe-start",
                    // Translators: Marks an episode as played
                    format!(
                        "played={},sf:checkmark fd:emblem-default",
                        trc!("button", "Played")
                    ),
                ),
            ]);
        }
    }
    let around = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        val("events", "pointerdown"),
    ];
    page.put_with("view", &format!("{p}-around"), &around, |page| {
        page.put(kind, &format!("{p}-list"), &props);
    });
}

pub fn row(app: &App, pane: &Pane, i: usize) -> Part {
    let id = format!("p{}-i-{i}", pane.serial);
    let row = &pane.list[i];
    let is_selected = pane.selected.as_ref() == Some(row);
    Part::new("list-item", id, |id, page| match row {
        Row::Episode(episode) => episode_row(app, pane, episode, (id, i), is_selected, page),
        Row::Download(number) => download_row(app, *number, (id, i), is_selected, page),
        Row::Show(number) => {
            let Some(show) = app.library.show(*number) else {
                return page.put("list-item", id, &[val("index", i.to_string())]);
            };
            let detail = match (app.library.count_new(show), app.busy.contains(number)) {
                (_, true) if show.checked == 0 => tr!("Loading…").to_owned(),
                (0, _) if !show.trouble.is_empty() => show.trouble.clone(),
                (0, _) => show.author.clone(),
                (count, _) => trn!("{count} new", "{count} new", count),
            };
            let picture = (app.show_cover(show), &*show.cover);
            tile(
                (id, i),
                picture,
                PODCASTS,
                [name(show), &detail],
                is_selected,
                page,
            );
        }
        Row::Book(path) => {
            let Some(book) = app.books.find(path) else {
                return page.put("list-item", id, &[val("index", i.to_string())]);
            };
            let detail = match app.books.mark(path) {
                // Translators: Someone has listened to all of it
                mark if mark.is_finished => tr!("Finished").to_owned(),
                _ => book.author.clone(),
            };
            let picture = (book.cover.clone(), "");
            tile(
                (id, i),
                picture,
                BOOKS,
                [&book.title, &detail],
                is_selected,
                page,
            );
        }
    })
}

/// The class of a text in a list, which can be dark if it is selected
fn label(look: &str, is_detail: bool, is_selected: bool) -> String {
    let skin = match is_detail {
        true => lists::detail(is_selected),
        false => lists::label(is_selected),
    };
    format!("{look} {skin} truncate max-w-full")
}

/// A cover with a name in a grid
fn tile(
    (id, i): (&str, usize),
    picture: (Option<PathBuf>, &str),
    icon: &str,
    [title, detail]: [&str; 2],
    is_selected: bool,
    page: &mut Page,
) {
    let class = "w-full h-full flex-col items-center gap-0.5 p-2";
    let props = [val("index", i.to_string()), val("class", class)];
    page.put_with("list-item", id, &props, |page| {
        cover(&format!("{id}-cover"), picture, 136, icon, page);
        let class = label("text-sm pt-1", false, is_selected);
        page.text(&format!("{id}-title"), title, &class);
        let class = label("text-xs", true, is_selected);
        page.text(&format!("{id}-detail"), detail, &class);
    });
}

fn in_row((id, i): (&str, usize), page: &mut Page, content: impl FnOnce(&mut Page)) {
    let class = "w-full h-full flex-row items-center gap-3 px-2";
    let props = [val("index", i.to_string()), val("class", class)];
    page.put_with("list-item", id, &props, content);
}

fn episode_row(
    app: &App,
    pane: &Pane,
    episode: &str,
    (id, i): (&str, usize),
    is_selected: bool,
    page: &mut Page,
) {
    let Some((show, item)) = app.library.find(episode) else {
        return page.put("list-item", id, &[val("index", i.to_string())]);
    };
    let is_own = matches!(pane.view, View::Show(_));
    let mut detail = details(app, episode, item);
    if !is_own {
        detail = format!("{} · {detail}", name(show));
    }
    let is_new = app.library.is_new(show, item);
    let has_file = !app.library.mark(episode).file.is_empty();
    in_row((id, i), page, |page| {
        let class = match is_new {
            true => "w-2 h-2 shrink-0 rounded-full bg-accent",
            false => "w-2 h-2 shrink-0",
        };
        page.view(&format!("{id}-new"), class, |_| ());
        if !is_own {
            let picture = (app.show_cover(show), &*show.cover);
            cover(&format!("{id}-cover"), picture, 40, PODCASTS, page);
        }
        page.view(
            &format!("{id}-names"),
            "flex-1 min-w-0 flex-col gap-0.5",
            |page| {
                let class = label("text-sm font-medium", false, is_selected);
                page.text(&format!("{id}-title"), &title_of(item), &class);
                page.text(
                    &format!("{id}-detail"),
                    &detail,
                    &label("text-xs", true, is_selected),
                );
            },
        );
        if has_file && pane.view != View::Downloads {
            let props = [
                val("name", DOWNLOADS),
                val("size", "14"),
                val("class", "shrink-0 opacity-60"),
                val("aria-label", tr!("Downloaded")),
            ];
            page.put("icon", &format!("{id}-file"), &props);
        }
        let (icon, what) = match is_playing(app, &What::Episode(episode.to_owned())) {
            true => (PAUSE, tr!("Pause")),
            false => (PLAY, tr!("Play")),
        };
        icon_button(&format!("{id}-play"), icon, what, 16, true, page);
    });
}

fn download_row(
    app: &App,
    number: u64,
    (id, i): (&str, usize),
    is_selected: bool,
    page: &mut Page,
) {
    let Some(download) = app.downloads.find(number) else {
        return page.put("list-item", id, &[val("index", i.to_string())]);
    };
    let (text, share, state) = progress(app, number);
    let (icon, what) = match state {
        "" => ("sf:pause fd:media-playback-pause", tr!("Pause")),
        "paused" => (DOWNLOADS, tr!("Resume")),
        _ => ("sf:arrow.clockwise fd:view-refresh", tr!("Try Again")),
    };
    in_row((id, i), page, |page| {
        page.view(
            &format!("{id}-names"),
            "flex-1 min-w-0 flex-col gap-1",
            |page| {
                let class = label("text-sm", false, is_selected);
                page.text(&format!("{id}-title"), &download.title, &class);
                let mut props = vec![val("class", "w-full")];
                props.extend(share.map(|s| val("value", format!("{s:.3}"))));
                props.extend((!state.is_empty()).then(|| val("state", state)));
                page.put("progress-bar", &format!("{id}-progress"), &props);
                page.text(
                    &format!("{id}-detail"),
                    &text,
                    &label("text-xs", true, is_selected),
                );
            },
        );
        icon_button(&format!("{id}-go"), icon, what, 16, true, page);
    });
}

// -- Pages ----------------------------------------------------------------------------

/// All of a page but the items of its list
pub fn draw(app: &App, pane: &Pane, numbers: &mut Numbers) -> Part {
    let p = format!("p{}", pane.serial);
    Part::new("view", format!("{p}-page"), |id, page| {
        page.view(id, "w-full h-full flex-col", |page| match &pane.view {
            View::Latest | View::Shows | View::Books | View::Downloads => {
                if pane.view == View::Books {
                    free_books_row(&p, page);
                }
                match pane.list.is_empty() {
                    true => empty(app, &p, &pane.view, page),
                    false => put_list(app, pane, page),
                }
            }
            View::Show(number) => {
                if let Some(show) = app.library.show(*number) {
                    show_head(app, &p, show, page);
                }
                match pane.list.is_empty() {
                    true => {
                        let empty = if app.busy.contains(number) {
                            Empty::busy(tr!("Loading…"))
                        } else {
                            Empty::new(tr!("No Episodes"))
                        };
                        nothing(&p, PODCASTS, empty, page);
                    }
                    false => put_list(app, pane, page),
                }
            }
            view => {
                let scroll = format!("{p}-sheet");
                page.scroll(&scroll, "w-full h-full", SCROLLED, |page| {
                    page.view(&format!("{p}-all"), COLUMN, |page| match view {
                        View::Queue => queue(app, &p, numbers, page),
                        View::Episode(episode) => self::episode(app, &p, episode, page),
                        View::Book(path) => book(app, &p, path, page),
                        _ => find(app, &p, *view == View::FreeBooks, page),
                    });
                });
            }
        });
    })
}

fn empty(app: &App, p: &str, view: &View, page: &mut Page) {
    let has_shows = !app.library.shows().is_empty();
    match view {
        View::Books => {
            let folder = app.books_folder();
            let folder = folder.file_name().unwrap_or_default().to_string_lossy();
            let more = tr!(
                "Put audiobooks into the folder “{folder}”, or open them from elsewhere.",
                folder
            );
            let empty = if app.is_scanning {
                Empty::busy(tr!("Loading…"))
            } else {
                Empty::new(tr!("No Audiobooks")).note(more)
            };
            let empty = empty.button(&format!("{p}-do-open"), tr!("Open Audiobook…"), "primary");
            nothing(p, BOOKS, empty, page);
        }
        View::Downloads => nothing(p, DOWNLOADS, Empty::new(tr!("No Downloads")), page),
        View::Latest if has_shows => {
            let empty = if app.busy.is_empty() {
                Empty::new(tr!("No Episodes"))
            } else {
                Empty::busy(tr!("Loading…"))
            };
            nothing(p, PODCASTS, empty, page);
        }
        _ => {
            let empty = Empty::new(tr!("No Podcasts"))
                .note(tr!("New episodes of the podcasts you follow appear here."))
                .button(
                    &format!("{p}-do-follow"),
                    tr!("Follow a Podcast"),
                    "primary",
                );
            nothing(p, PODCASTS, empty, page);
        }
    }
}

fn free_books_row(p: &str, page: &mut Page) {
    let class = "w-full shrink-0 flex-row justify-end px-4 pt-3";
    page.view(&format!("{p}-free"), class, |page| {
        button(
            &format!("{p}-do-free-books"),
            tr!("Find Free Audiobooks"),
            "",
            page,
        );
    });
}

fn show_head(app: &App, p: &str, show: &Show, page: &mut Page) {
    let class = "w-full shrink-0 flex-row gap-4 px-5 py-4 border-b border-line-faint";
    page.view(&format!("{p}-head"), class, |page| {
        let picture = (app.show_cover(show), &*show.cover);
        cover(&format!("{p}-cover"), picture, 96, PODCASTS, page);
        page.view(
            &format!("{p}-names"),
            "flex-1 min-w-0 flex-col gap-1",
            |page| {
                let class = "text-lg font-semibold text-fg truncate w-full";
                page.text(&format!("{p}-name"), name(show), class);
                if !show.author.is_empty() {
                    let class = "text-sm text-fg-muted truncate w-full";
                    page.text(&format!("{p}-author"), &show.author, class);
                }
                // Many begin with a whole page.
                let about = cut(
                    &show.about.split_whitespace().collect::<Vec<_>>().join(" "),
                    160,
                );
                if !about.is_empty() {
                    page.text(
                        &format!("{p}-about"),
                        &about,
                        "text-xs text-fg-muted w-full",
                    );
                }
                if !show.trouble.is_empty() {
                    page.text(
                        &format!("{p}-trouble"),
                        &show.trouble,
                        "text-xs text-danger w-full",
                    );
                }
                let class = "w-full flex-row flex-wrap items-center gap-buttons pt-1";
                page.view(&format!("{p}-actions"), class, |page| {
                    if !show.home.is_empty() {
                        button(&format!("{p}-do-on-website"), tr!("Open Website"), "", page);
                    }
                    button(&format!("{p}-do-on-unfollow"), tr!("Unfollow…"), "", page);
                });
            },
        );
    });
}

fn queue(app: &App, p: &str, numbers: &mut Numbers, page: &mut Page) {
    let queue = app.library.queue();
    let all = queue
        .iter()
        .filter_map(|id| Some((id, app.library.find(id)?)));
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        let more = tr!("Add episodes from their menu. They play one after the other.");
        let icon = "sf:list.bullet fd:view-list";
        return nothing(p, icon, Empty::new(tr!("Nothing Up Next")).note(more), page);
    }
    let ids = all
        .iter()
        .map(|(id, _)| format!("{p}-q-{}", numbers.of(id)));
    let ids: Vec<_> = ids.collect();
    form::card_in_order(&format!("{p}-queue"), tr!("Up Next"), &ids, page, |page| {
        for (row, (id, (show, item))) in ids.iter().zip(&all) {
            let title = title_of(item);
            let note = format!("{} · {}", name(show), details(app, id, item));
            let texts = ("", &*title, &*note);
            form::movable_row(row, form::Moves::Yes, texts, page, |page| {
                let props = [
                    val("label", tr!("Play")),
                    val("size", "sm"),
                    val("class", "shrink-0"),
                ];
                page.put("button", &format!("{row}-play"), &props);
                form::remove(&format!("{row}-remove"), &title, false, page);
            });
        }
    });
    page.view(
        &format!("{p}-end"),
        "w-full shrink-0 flex-row justify-end",
        |page| {
            button(&format!("{p}-do-clear"), tr!("Clear"), "", page);
        },
    );
}

/// The picture and names at the top of an episode or book, with its buttons
fn head(
    p: &str,
    (picture, icon): ((Option<PathBuf>, &str), &str),
    [title, by, detail]: [&str; 3],
    page: &mut Page,
    actions: impl FnOnce(&mut Page),
) {
    page.view(
        &format!("{p}-head"),
        "w-full shrink-0 flex-row gap-4",
        |page| {
            cover(&format!("{p}-cover"), picture, 112, icon, page);
            page.view(
                &format!("{p}-names"),
                "flex-1 min-w-0 flex-col gap-1",
                |page| {
                    page.text(
                        &format!("{p}-name"),
                        title,
                        "text-lg font-semibold text-fg w-full",
                    );
                    if !by.is_empty() {
                        page.text(
                            &format!("{p}-by"),
                            by,
                            "text-sm text-fg-muted truncate w-full",
                        );
                    }
                    if !detail.is_empty() {
                        page.text(
                            &format!("{p}-detail"),
                            detail,
                            "text-xs text-fg-muted w-full",
                        );
                    }
                },
            );
        },
    );
    let class = "w-full shrink-0 flex-row flex-wrap items-center gap-buttons";
    page.view(&format!("{p}-actions"), class, actions);
}

fn play_button(app: &App, p: &str, what: &What, is_begun: bool, page: &mut Page) {
    let label = match is_playing(app, what) {
        true => tr!("Pause"),
        false if is_begun || app.is_now(what) => tr!("Resume"),
        false => tr!("Play"),
    };
    button(&format!("{p}-do-on-play"), label, "primary", page);
}

fn episode(app: &App, p: &str, id: &str, page: &mut Page) {
    let Some((show, item)) = app.library.find(id) else {
        let empty = Empty::new(tr!("This episode is no longer available"));
        return nothing(p, PODCASTS, empty, page);
    };
    let what = What::Episode(id.to_owned());
    let mark = app.library.mark(id);
    let picture = (app.show_cover(show), &*show.cover);
    let (title, detail) = (title_of(item), details(app, id, item));
    let texts = [&*title, name(show), &*detail];
    head(p, (picture, PODCASTS), texts, page, |page| {
        let is_begun = mark.position > 0.0 && !mark.is_played;
        play_button(app, p, &what, is_begun, page);
        for (name, label) in menus::of_episode(app, id) {
            // The menu of the right button has all of them.
            if !matches!(name, "-" | "play-next") {
                button(&format!("{p}-do-on-{name}"), label, "", page);
            }
        }
        button(&format!("{p}-do-on-show"), tr!("Go to Podcast"), "", page);
    });
    if let Some(download) = app.downloads.of(id) {
        let (text, share, state) = progress(app, download.number);
        let mut props = vec![
            val("label", tr!("Download")),
            val("detail", text),
            val("class", "w-full shrink-0"),
        ];
        props.extend(share.map(|s| val("value", format!("{s:.3}"))));
        props.extend((!state.is_empty()).then(|| val("state", state)));
        page.put("progress-bar", &format!("{p}-progress"), &props);
    }
    let parts = parts(app, &what);
    let has_parts = !parts.is_empty() || app.waits_for_chapters(&id.to_owned());
    let mut tabs = vec![format!("notes={}", trc!("episode", "Notes"))];
    tabs.extend(has_parts.then(|| format!("chapters={}", tr!("Chapters"))));
    tabs.extend(
        item.transcript()
            .map(|_| format!("transcript={}", tr!("Transcript"))),
    );
    if tabs.len() > 1 {
        let props = [
            val("options", tabs.join("\n")),
            val(
                "value",
                match app.tab {
                    Tab::Notes => "notes",
                    Tab::Chapters => "chapters",
                    Tab::Transcript => "transcript",
                },
            ),
            // Translators: A label for what is shown about an episode, such as its chapters
            val("aria-label", trc!("label", "Show")),
            val("events", "change"),
            val("class", "shrink-0 self-start"),
        ];
        page.put("segmented", &format!("{p}-tab"), &props);
    }
    match app.tab {
        Tab::Notes => show_notes(p, item, page),
        Tab::Chapters if parts.is_empty() => {
            let (id, is_waiting) = (format!("{p}-wait"), app.waits_for_chapters(&id.to_owned()));
            match is_waiting {
                true => page.busy(&id, tr!("Loading…"), "text-sm text-fg-muted"),
                false => page.text(&id, tr!("No Chapters"), "text-sm text-fg-muted"),
            }
        }
        Tab::Chapters => chapters(app, p, &what, &parts, page),
        Tab::Transcript => show_transcript(app, p, id, page),
    }
}

/// The notes. Nothing of their HTML is shown but the text, and links open in the browser.
fn show_notes(p: &str, item: &Item, page: &mut Page) {
    let around = [
        val("class", "w-full flex-col gap-3"),
        val("events", "click"),
    ];
    page.put_with("view", &format!("{p}-notes"), &around, |page| {
        let all = notes::read(item.html());
        for (i, paragraph) in all.iter().take(MOST_PARAGRAPHS).enumerate() {
            let (class, text) = match paragraph.kind {
                Kind::Text => ("text-sm text-fg w-full", &paragraph.text),
                Kind::Heading => (
                    "text-base font-semibold text-fg w-full pt-1",
                    &paragraph.text,
                ),
                Kind::Entry => ("text-sm text-fg w-full ps-5", &paragraph.text),
            };
            let links = paragraph.links.iter();
            let links =
                links.map(|(at, _)| format!("{}-{} text-accent underline", at.start, at.end));
            let mut props = vec![val("content", &**text), val("class", class)];
            let links: Vec<_> = links.collect();
            if !links.is_empty() {
                props.extend([val("spans", links.join(", ")), val("cursor", "pointer")]);
            }
            page.put("text", &format!("{p}-note-{i}"), &props);
        }
        if all.is_empty() {
            page.text(
                &format!("{p}-no-notes"),
                tr!("No Notes"),
                "text-sm text-fg-muted",
            );
        }
    });
}

/// The chapters of something, as far as they are known
pub fn parts(app: &App, what: &What) -> Vec<play::Part> {
    if let Some(now) = app.now_playing().filter(|n| n.what == *what) {
        return now.parts.clone();
    }
    match what {
        What::Episode(id) => app.chapters_of(id),
        What::Book(path) => match app.books.find(path).map(|b| &b.files[..]) {
            // What is in a single file is known once it is played.
            None | Some([_]) => Vec::new(),
            Some(files) => books::parts(files),
        },
    }
}

fn chapters(app: &App, p: &str, what: &What, parts: &[play::Part], page: &mut Page) {
    let now = app.now_playing().filter(|n| n.what == *what);
    let current = now.and_then(play::Now::part);
    let durations = match what {
        What::Book(path) => app.books.mark(path).durations,
        What::Episode(_) => Default::default(),
    };
    // Those that are files begin at 0, each.
    let is_files = parts.iter().any(|part| part.file > 0);
    page.view(&format!("{p}-parts"), "w-full flex-col", |page| {
        for (i, part) in parts.iter().enumerate() {
            let id = format!("{p}-part-{i}");
            let time = match is_files {
                true => durations
                    .get(&part.file)
                    .map_or(String::new(), |d| words::clock(*d)),
                false => words::clock(part.start),
            };
            let title = match part.title.is_empty() {
                true => tr!("Chapter {number}", number = i + 1),
                false => part.title.clone(),
            };
            let look = match current == Some(i) {
                true => "text-accent font-medium",
                false => "text-fg",
            };
            line(&id, [&title, &time], look, page);
        }
    });
}

/// Something to press that goes to a time
fn line(id: &str, [text, time]: [&str; 2], look: &str, page: &mut Page) {
    let props = [
        val(
            "class",
            "w-full min-h-8 phone:min-h-11 shrink-0 flex-row items-center gap-3 px-2 py-1 rounded-md hover:bg-hover",
        ),
        val("events", "click"),
        val("focusable", "controls"),
    ];
    page.put_with("view", id, &props, |page| {
        let class = format!("flex-1 min-w-0 text-sm {look} pointer-events-none");
        page.text(&format!("{id}-text"), text, &class);
        let class = "shrink-0 text-xs text-fg-muted tabular-nums pointer-events-none";
        page.text(&format!("{id}-time"), time, class);
    });
}

/// The transcript, with a few sentences together
pub fn transcript(app: &App, id: &str) -> Vec<Line> {
    let Some(Some(Ok(lines))) = app.transcripts.get(id) else {
        return Vec::new();
    };
    let mut all: Vec<Line> = Vec::new();
    for line in lines {
        match all.last_mut() {
            Some(last) if last.speaker == line.speaker && last.text.len() < PASSAGE => {
                last.text.push(' ');
                last.text += &line.text;
                last.end = line.end;
            }
            _ => all.push(line.clone()),
        }
    }
    all.truncate(MOST_PARAGRAPHS);
    all
}

fn show_transcript(app: &App, p: &str, id: &str, page: &mut Page) {
    let lines = transcript(app, id);
    if lines.is_empty() {
        let (wait, class) = (format!("{p}-wait"), "text-sm text-fg-muted");
        return match app.transcripts.get(id) {
            Some(Some(Err(trouble))) => page.text(&wait, trouble, class),
            Some(None) => page.busy(&wait, tr!("Loading…"), class),
            _ => page.text(&wait, tr!("No Transcript"), class),
        };
    }
    page.view(&format!("{p}-lines"), "w-full flex-col gap-1", |page| {
        for (i, said) in lines.iter().enumerate() {
            let text = match said.speaker.is_empty() {
                true => said.text.clone(),
                false => format!("{}: {}", said.speaker, said.text),
            };
            let id = format!("{p}-line-{i}");
            match said.start {
                Some(start) => line(&id, [&text, &words::clock(start)], "text-fg", page),
                None => page.text(&id, &text, "text-sm text-fg w-full px-2 py-1"),
            }
        }
    });
}

fn book(app: &App, p: &str, path: &str, page: &mut Page) {
    let Some(book) = app.books.find(path) else {
        let empty = Empty::new(tr!("This audiobook is no longer available"));
        return nothing(p, BOOKS, empty, page);
    };
    let what = What::Book(path.to_owned());
    let mark = app.books.mark(path);
    let detail = book_detail(book, &mark);
    let texts = [&*book.title, &*book.author, &*detail];
    head(p, ((book.cover.clone(), ""), BOOKS), texts, page, |page| {
        play_button(app, p, &what, mark.is_begun(), page);
        let label = match mark.is_finished {
            true => tr!("Mark as Unfinished"),
            false => tr!("Mark as Finished"),
        };
        button(&format!("{p}-do-on-played"), label, "", page);
        if app.is_now(&what) {
            button(&format!("{p}-do-bookmark"), tr!("Add Bookmark"), "", page);
        }
        if app.books.is_other(path) {
            button(
                &format!("{p}-do-on-remove-book"),
                tr!("Remove from Audiobooks"),
                "",
                page,
            );
        }
    });
    let parts = parts(app, &what);
    if !mark.bookmarks.is_empty() {
        form::card(&format!("{p}-marks"), tr!("Bookmarks"), page, |page| {
            for (i, bookmark) in mark.bookmarks.iter().enumerate() {
                let time = words::clock(bookmark.position);
                let label = match bookmark.name.is_empty() {
                    true => tr!("Bookmark {number}", number = i + 1),
                    false => cut(&bookmark.name, 80),
                };
                let id = format!("{p}-mark-{i}");
                form::row(&id, &label, &time, page, |page| {
                    let props = [
                        val("label", tr!("Play")),
                        val("size", "sm"),
                        val("class", "shrink-0"),
                    ];
                    page.put("button", &format!("{id}-play"), &props);
                    form::remove_as(&format!("{id}-remove"), tr!("Remove Bookmark"), false, page);
                });
            }
        });
    }
    if !parts.is_empty() {
        let class = "text-sm font-semibold text-fg";
        page.text(&format!("{p}-parts-title"), tr!("Chapters"), class);
        chapters(app, p, &what, &parts, page);
    }
}

fn book_detail(book: &Book, mark: &books::Mark) -> String {
    let count = book.files.len();
    let known: f64 = mark.durations.values().sum();
    let is_known = mark.durations.len() == count;
    let before: f64 = mark.durations.range(..mark.file).map(|(_, d)| d).sum();
    let length = is_known
        .then(|| length(before + mark.position, known))
        .flatten();
    let files = (count > 1).then(|| trn!("{count} file", "{count} files", count));
    // Translators: Someone has listened to all of it
    let finished = mark.is_finished.then(|| tr!("Finished").to_owned());
    let all: Vec<_> = finished.or(length).into_iter().chain(files).collect();
    all.join(" · ")
}

/// The page for finding podcasts or free audiobooks
fn find(app: &App, p: &str, is_books: bool, page: &mut Page) {
    let (hint, what, note) = match is_books {
        true => (
            tr!("Title or author"),
            tr!("Search LibriVox"),
            tr!(
                "LibriVox has free audiobooks, read by volunteers. Titles are found by how they begin, authors by their last name."
            ),
        ),
        false => (
            tr!("Address or name"),
            tr!("Address or name of a podcast"),
            tr!(
                "Enter the address of a podcast or its website, or a name to search Podcast Index."
            ),
        ),
    };
    page.view(
        &format!("{p}-find"),
        "w-full shrink-0 flex-row items-center gap-2",
        |page| {
            let props = [
                val("placeholder", hint),
                val("aria-label", what),
                val("default-value", &*app.given),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("{p}-field-{}", app.field), &props);
            button(
                &format!("{p}-do-find"),
                if is_books {
                    trc!("button", "Search")
                } else {
                    tr!("Find")
                },
                "",
                page,
            );
        },
    );
    let text = if app.note.is_empty() { note } else { &app.note };
    page.text(
        &format!("{p}-note"),
        text,
        "text-sm text-fg-muted w-full shrink-0",
    );
    if app.is_searching {
        page.put(
            "progress-bar",
            &format!("{p}-busy"),
            &[val("class", "w-full")],
        );
    }
    if app.hits.is_empty() {
        return;
    }
    form::card(&format!("{p}-hits"), tr!("Results"), page, |page| {
        for (i, hit) in app.hits.iter().enumerate() {
            let is_there = !is_books && app.library.by_url(&hit.url).is_some();
            let label = match (is_books, is_there) {
                (true, _) => tr!("Download"),
                (false, true) => trc!("state", "Following"),
                // Translators: The verb, on a button: follow a podcast
                (false, false) => tr!("Follow"),
            };
            let id = format!("{p}-hit-{i}");
            form::row(
                &id,
                &cut(&hit.title, 80),
                &cut(&hit.detail, 80),
                page,
                |page| {
                    let mut props = vec![
                        val("label", label),
                        val("size", "sm"),
                        val("class", "shrink-0"),
                    ];
                    flag_if(&mut props, "disabled", is_there);
                    page.put("button", &id, &props);
                },
            );
        }
    });
    if !is_books {
        return;
    }
    let credit = tr!("Recordings are from LibriVox and the Internet Archive.");
    page.text(
        &format!("{p}-credit"),
        credit,
        "text-xs text-fg-muted w-full",
    );
}
