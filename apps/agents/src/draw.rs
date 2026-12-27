//! What the window looks like.

use std::collections::{BTreeSet, HashMap};

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::number;

use crate::agents::{Agent, Entry};
use crate::asks;
use crate::session::{Knob, Setting};
use crate::stage::{self, Context, Drawn, Links, Pictures};
use crate::{APP, App, Chat, Row, Sheet, State, paths, words};

/// Narrower windows have either the list or a session.
pub const NARROW: f64 = 680.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 5] = [
    (
        "File",
        &[
            ("new", "New session…", "Ctrl+N"),
            ("here", "New session in the same folder", "Ctrl+Shift+N"),
            ("earlier", "Look for earlier sessions", "Ctrl+Shift+E"),
            LINE,
            ("attach", "Attach files…", "Ctrl+Shift+A"),
            LINE,
            ("forget", "Remove from this list", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy-answer", "Copy last answer", "Ctrl+Shift+C"),
            ("copy-all", "Copy conversation", ""),
            ("paste-files", "Paste picture or files", "Ctrl+Alt+V"),
            LINE,
            ("find", "Find session", "Ctrl+F"),
        ],
    ),
    (
        "Session",
        &[
            ("stop", "Stop", "Ctrl+."),
            ("waiting", "Go to one that waits for you", "Ctrl+J"),
            LINE,
            ("next", "Next session", "Ctrl+Alt+Down"),
            ("previous", "Previous session", "Ctrl+Alt+Up"),
            ("end", "Go to the end", "Ctrl+Down"),
        ],
    ),
    (
        "Agent",
        &[
            ("sign-in", "Sign in…", ""),
            ("sign-out", "Sign out", ""),
            LINE,
            ("add", "Add an agent…", ""),
            ("registry", "Add from the registry…", ""),
            ("agents", "Agents…", "Ctrl+Shift+G"),
        ],
    ),
    (
        "View",
        &[
            ("thoughts", "Show thoughts", "Ctrl+Shift+T"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
];

const SMALL: &str = "text-xs text-fg-muted";
const NOTE: &str = "text-sm text-fg-muted break-words w-full";
const ERROR: &str = "text-sm text-danger break-words w-full";
const MONO: &str = "text-xs font-mono text-fg break-words w-full";

/// What is there now, so that only what changes is sent
#[derive(Default)]
pub struct View {
    bar: Parts,
    side: Parts,
    items: Parts,
    talk: Parts,
    top: Parts,
    composer: Parts,
    menus: Parts,
    sheet: Parts,
    /// The type and ID of what is open
    has_sheet: Option<(&'static str, &'static str)>,
    /// By the numbers of the items
    drawn: HashMap<u64, Drawn>,
    pictures: Pictures,
    gone: Vec<Image>,
    /// Where links are in texts, and what buttons copy
    pub links: HashMap<String, Links>,
    pub codes: HashMap<String, String>,
    /// Terminals that are shown, and those that know what was written before
    pub terminals: BTreeSet<u64>,
    pub written: BTreeSet<u64>,
    /// Props of objects that are always there, by their IDs
    kept: HashMap<&'static str, Vec<Prop>>,
    /// Someone has scrolled away from the end.
    is_away: bool,
    /// Where it is, as far as we were told, and how far it can go
    last: f64,
    most: f64,
    /// We have asked for the end, so the next `!scroll` is that, and not a person.
    is_going: bool,
    wants_end: bool,
    wants_selection: bool,
    /// Whether anything was added since it was last drawn
    count: u64,
}

impl View {
    /// Another session is shown.
    pub fn leave(&mut self) {
        self.drawn.clear();
        self.links.clear();
        self.codes.clear();
        let pictures = self.pictures.drain().filter_map(|(_, shown)| shown.image);
        self.gone.extend(pictures.map(|(image, ..)| image));
        self.count = 0;
        self.follow();
    }

    /// The window is gone.
    pub fn reset(&mut self) {
        self.leave();
        let gone = std::mem::take(&mut self.gone);
        *self = Self {
            gone,
            ..Self::default()
        };
    }

    /// Go to the end, and stay there.
    pub fn follow(&mut self) {
        self.is_away = false;
        self.wants_end = true;
    }

    /// Change an object that is always there, if anything about it is different.
    fn keep(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.kept.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.kept.insert(id, props.to_vec());
        }
    }

    pub fn reselect(&mut self) {
        self.wants_selection = true;
    }

    /// The conversation, or the space for it, has another size, so the end is elsewhere.
    pub fn resized(&mut self, props: &[Prop]) {
        let at = |name| number(props, name).unwrap_or(0.0);
        self.most = (at("content-height") - at("height")).max(0.0);
        self.last = self.last.min(self.most);
        self.wants_end |= !self.is_away;
    }

    /// Never a reason to scroll by itself, or it would go on forever.
    pub fn scrolled(&mut self, props: &[Prop]) {
        let Some(y) = number(props, "scroll-y") else {
            return;
        };
        let is_near = self.most - y < 40.0;
        let is_ours = std::mem::take(&mut self.is_going);
        // What was added below doesn't move it away, but scrolling up does.
        self.is_away = !is_near && !is_ours && (self.is_away || y < self.last);
        self.last = y;
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Agents"),
        val("app-id", APP),
        val("width", "1000"),
        val("height", "700"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "380"),
        val("min-height", "400"),
    ];
    let class =
        "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown, resize, dragover capture"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.view("side", "hidden", |page| {
                let class = "w-full flex-col shrink-0 px-3 gap-2 pb-2";
                page.view("side-top", class, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "44"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("list-view", "list", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                let talk = [
                    val("class", "w-full flex-1 min-h-0"),
                    val("events", "scroll,resize"),
                ];
                page.put_with("scroll-view", "talk", &talk, |page| {
                    let class =
                        "w-full max-w-3xl mx-auto self-start shrink-0 flex-col gap-2 px-5 pt-1";
                    page.view("items", class, |_| ());
                });
                let class = "w-full max-w-3xl mx-auto shrink-0 flex-col gap-2 px-5 pb-4";
                page.view("foot", class, |page| {
                    page.view("foot-top", "w-full flex-col gap-2", |_| ());
                    let props = [val("class", "hidden"), val("events", "keydown capture")];
                    page.put("view", "composer", &props);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    for image in std::mem::take(&mut app.view.gone) {
        app.out.lock().forget(image);
    }
    let has_one = app.chat().is_some();
    let side_class = match (app.is_narrow(), has_one) {
        (true, true) => "hidden",
        (true, false) => "w-full h-full flex-col bg-raised rounded-concentric",
        _ => {
            "w-[270px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
        }
    };
    app.view
        .keep("view", "side", &[val("class", side_class)], page);
    let is_alone = side_class == "hidden";
    let class = match app.is_narrow() && !is_alone {
        true => "hidden",
        false => "flex-1 min-w-0 h-full flex-col",
    };
    // The buttons of the window are over the side, if it is there.
    let corners = match is_alone {
        true => "inherit",
        false => "0 inherit inherit inherit",
    };
    let right = [val("class", class), val("safe-corners", corners)];
    app.view.keep("view", "right", &right, page);

    let bar = bar(app);
    app.view.bar.update_in("toolbar", "bar-top", bar, page);
    let side = side(app);
    app.view.side.update("side-top", side, page);
    list(app, page);
    talk(app, page);
    let top = foot(app);
    app.view.top.update("foot-top", top, page);
    let class = match has_one {
        true => "w-full flex-col gap-1 p-2 rounded-xl border border-control-line bg-field",
        false => "hidden",
    };
    let props = [val("class", class)];
    app.view.keep("view", "composer", &props, page);
    let parts = composer(app);
    app.view.composer.update("composer", parts, page);
    let menus = menus(app);
    app.view.menus.update_in("menu", "bar", menus, page);
    sheet(app, page);
    if std::mem::take(&mut app.view.wants_end) {
        // Nothing happens if it can be seen already. This goes by where the end is, not by how high the
        // content is said to be, which can be too much until all texts know how wide they are.
        page.message("reveal", "end", &[]);
        app.view.is_going = true;
    }
}

// -- The window -------------------------------------------------------------------

fn text(id: &'static str, content: &str, class: &str) -> Part {
    let props = [val("content", content), val("class", class)];
    Part::new("text", id, |id, page| page.put("text", id, &props))
}

fn button(id: &'static str, label: &str, variant: &str, is_disabled: bool) -> Part {
    let mut props = vec![val("label", label), val("variant", variant)];
    flag_if(&mut props, "disabled", is_disabled);
    Part::new("button", id, |id, page| page.put("button", id, &props))
}

fn bar(app: &App) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str| {
        let props = [val("name", name), val("label", label), val("icon", icon)];
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let chat = app.chat();
    let mut all = Vec::new();
    if app.is_narrow() && chat.is_some() {
        all.push(icon("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "120"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            page.view("heading", "flex-1 min-w-0 flex-col pl-1", |page| {
                let Some(chat) = chat else {
                    return;
                };
                let class = "text-sm font-semibold text-fg truncate w-full";
                page.text("heading-name", chat.name(), class);
                let folder = words::reveal(&paths::show(&chat.folder));
                let place = format!("{} in {folder}", app.agent_name(&chat.agent));
                let class = "text-xs text-fg-muted truncate w-full";
                page.text("heading-place", &place, class);
            });
        });
    }));
    if let Some(chat) = chat {
        if chat.state == State::Working {
            all.push(icon("stop", "sf:stop.fill fd:process-stop", "Stop"));
        }
        all.push(icon(
            "earlier",
            "sf:clock fd:document-open-recent",
            "Earlier sessions",
        ));
    }
    all.push(icon(
        "new",
        "sf:square.and.pencil fd:document-new",
        "New session",
    ));
    all
}

fn side(app: &App) -> Vec<Part> {
    let top = Part::new("view", "side-space", |id, page| {
        page.view(id, "w-full h-safe-top-or-3 shrink-0", |_| ());
    });
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", "Search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![top, find];
    // The toolbar isn't there then.
    if app.is_narrow() {
        all.push(button("do-new-too", "New session", "default", false));
    }
    all
}

fn describe_time(time: i64) -> String {
    let zone = jiff::tz::TimeZone::system();
    let time = jiff::Timestamp::from_second(time).ok().filter(|_| time > 0);
    time.map_or(String::new(), |time| {
        let time = time.to_zoned(zone.clone());
        let now = jiff::Zoned::now().with_time_zone(zone);
        let format = match (time.date() == now.date(), time.year() == now.year()) {
            (true, _) => "%H:%M",
            (_, true) => "%-d %b",
            _ => "%-d %b %Y",
        };
        time.strftime(format).to_string()
    })
}

fn list(app: &mut App, page: &mut Page) {
    let rows = app.rows();
    let at = rows
        .iter()
        .position(|r| matches!(r, Row::Session(key) if Some(*key) == app.current));
    let at = at.map_or(String::new(), |i| i.to_string());
    let props = [val("count", rows.len().to_string()), val("selected", &*at)];
    let shared: &App = app;
    let range = shared.range.0.min(rows.len())..shared.range.1.min(rows.len());
    let items = range.map(|i| {
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-3 gap-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| match &rows[i] {
                Row::Group(agent, folder) => {
                    page.view(
                        &format!("{id}-group"),
                        "flex-1 min-w-0 flex-col pt-2",
                        |page| {
                            let folder = words::reveal(&paths::show(folder));
                            let name = byo_kit::page::shorten(&folder, 40);
                            let class = "text-xs font-semibold text-fg-muted truncate w-full";
                            page.text(&format!("{id}-folder"), &name, class);
                            let class = "text-xs text-fg-faint truncate w-full";
                            page.text(&format!("{id}-agent"), shared.agent_name(agent), class);
                        },
                    );
                }
                Row::Session(key) => {
                    if let Some(chat) = shared.chats.get(key) {
                        session_row(id, *key, chat, shared, page);
                    }
                }
            });
        })
    });
    let items: Vec<Part> = items.collect();
    app.view.keep("list-view", "list", &props, page);
    app.view.items.update_in("list-view", "list", items, page);
    if std::mem::take(&mut app.view.wants_selection) {
        page.message("select", "list", &[val("selected", at)]);
    }
}

fn session_row(id: &str, key: u64, chat: &Chat, app: &App, page: &mut Page) {
    let is_asking = app.asks.iter().any(|a| a.session == Some(key));
    let (icon, state) = match (&chat.state, is_asking) {
        (_, true) => ("sf:hand.raised fd:dialog-question", "Waits for you"),
        (State::Working, _) => ("sf:hourglass fd:content-loading", "Works"),
        (State::Starting, _) => ("sf:hourglass fd:content-loading", "Starts"),
        (State::SignedOut, _) => ("sf:person.crop.circle fd:avatar-default", "Sign in"),
        (State::Broken(_), _) => ("sf:exclamationmark.triangle fd:dialog-warning", "Has ended"),
        (State::Ready, _) if chat.is_unread => ("sf:checkmark.circle fd:emblem-default", "Done"),
        (State::Ready | State::Asleep, _) => ("", ""),
    };
    let time = describe_time(chat.time);
    let note = if state.is_empty() { &time } else { state };
    page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
        let weight = if chat.is_unread || is_asking {
            "font-semibold"
        } else {
            ""
        };
        let class = format!("text-sm text-fg truncate w-full {weight}");
        page.text(&format!("{id}-name"), chat.name(), &class);
        page.text(
            &format!("{id}-note"),
            note,
            "text-xs text-fg-muted truncate w-full",
        );
    });
    if !icon.is_empty() {
        let props = [
            val("name", icon),
            val("size", "15"),
            val("class", "shrink-0 opacity-70"),
        ];
        page.put("icon", &format!("{id}-icon"), &props);
    }
}

// -- The conversation -----------------------------------------------------------------

fn talk(app: &mut App, page: &mut Page) {
    let Some(chat) = app.current.and_then(|key| app.chats.get(&key)) else {
        app.view.terminals.clear();
        app.view.wants_end = false;
        let parts = empty();
        return app.view.talk.update("items", parts, page);
    };
    let view = &mut app.view;
    let items = &chat.talk.items;
    let from = items.len().saturating_sub(chat.shown);
    let mut parts = Vec::new();
    if from > 0 {
        parts.push(button("do-more", "Show earlier", "ghost", false));
    }
    let mut cx = Context {
        terminals: &app.terminals,
        pictures: &mut view.pictures,
        gone: &mut view.gone,
        out: &app.out,
    };
    view.terminals.clear();
    for item in &items[from..] {
        let is_open = stage::is_open(item, app.settings.is("thoughts"));
        let known = view.drawn.get(&item.id);
        if known.is_none_or(|d| (d.version, d.is_open) != (item.version, is_open)) {
            let mut drawn = stage::item(item, is_open, &mut cx);
            view.links.extend(drawn.links.drain(..));
            view.codes.extend(drawn.codes.drain(..));
            view.drawn.insert(item.id, drawn);
        }
        if let Some(drawn) = view.drawn.get(&item.id) {
            parts.extend(drawn.parts.iter().cloned());
            view.terminals.extend(&drawn.terminals);
        }
    }
    parts.extend(stage::state(app));
    parts.push(Part::new("view", "end", |id, page| {
        page.view(id, "w-full h-4 shrink-0", |_| ());
    }));
    let view = &mut app.view;
    let count = parts.len() as u64;
    let newest = app.chats[&app.current.unwrap_or_default()]
        .talk
        .items
        .last();
    let newest = newest.map_or(0, |i| i.version) + count;
    if !view.is_away && newest != view.count {
        view.wants_end = true;
    }
    view.count = newest;
    view.talk.update("items", parts, page);
}

fn empty() -> Vec<Part> {
    let icon = Part::new("icon", "empty-icon", |id, page| {
        let props = [
            val("name", "sf:bubble.left.and.bubble.right fd:user-available"),
            val("size", "56"),
            val("class", "opacity-60 mx-auto mt-24"),
        ];
        page.put("icon", id, &props);
    });
    let title = "text-lg font-semibold text-fg text-center w-full";
    let note = "text-sm text-fg-muted text-center w-full";
    let about = "Agents such as Claude Code and Codex work in a folder on this computer. They can \
                 read and change what is in it, and run programs, so choose one that you have a \
                 copy of.";
    vec![
        icon,
        text("empty-title", "Have an agent do something", title),
        text("empty-note", about, note),
        Part::new("view", "empty-buttons", |id, page| {
            page.view(id, "w-full flex-row justify-center pt-2", |page| {
                let props = [val("label", "New session…"), val("variant", "primary")];
                page.put("button", "do-new-here", &props);
            });
        }),
    ]
}

/// What is above the field
fn foot(app: &App) -> Vec<Part> {
    let Some(chat) = app.chat() else {
        return Vec::new();
    };
    let mut all = stage::plans(
        &chat.talk.plans,
        chat.state == State::Working,
        chat.shows_plan,
    );
    let asks: Vec<&asks::Ask> = app
        .asks
        .iter()
        .filter(|a| a.session == app.current)
        .collect();
    let error = app.form_error.as_ref();
    let error = error.filter(|(id, _)| asks.first().is_some_and(|a| a.id == *id));
    let error = error.map(|(_, e)| e.as_str());
    all.extend(stage::ask(&asks, app.agent_name(&chat.agent), error));
    if !chat.queue.is_empty() {
        let first = words::line(&chat.queue[0].text, 100);
        let note = match chat.queue.len() {
            1 => format!("Sent when it is done: {first}"),
            n => format!("{n} messages are sent when it is done. The next one: {first}"),
        };
        all.push(text(
            "queue",
            &note,
            "text-xs text-fg-muted w-full truncate px-2",
        ));
    }
    all.extend(app.offers.as_ref().map(offers));
    all
}

fn offers(offers: &crate::Offers) -> Part {
    let count = offers.all.len();
    let class = "w-full rounded-xl border border-line bg-raised overflow-clip";
    let props = [
        val("count", count.to_string()),
        val("item-height", "32"),
        val("selected", offers.at.to_string()),
        val("class", format!("{class} h-[{}px]", 32 * count + 2)),
    ];
    Part::new("list-view", "offers", |id, page| {
        page.put_with("list-view", id, &props, |page| {
            for (i, (_, name, about)) in offers.all.iter().enumerate() {
                let class = "w-full h-full flex-row items-center px-3 gap-3";
                let props = [val("index", i.to_string()), val("class", class)];
                let id = format!("offer-{i}");
                page.put_with("list-item", &id, &props, |page| {
                    page.text(&format!("{id}-name"), name, "text-sm text-fg shrink-0");
                    let class = "text-xs text-fg-muted truncate flex-1 min-w-0";
                    page.text(&format!("{id}-about"), about, class);
                });
            }
        });
    })
}

fn composer(app: &App) -> Vec<Part> {
    let (Some(key), Some(chat)) = (app.current, app.chat()) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    if !chat.with.is_empty() {
        all.push(Part::new("view", "chips", |id, page| {
            page.view(id, "w-full flex-row flex-wrap gap-1 px-1", |page| {
                for (i, file) in chat.with.iter().enumerate() {
                    let name = words::reveal(&file.name());
                    let props = [
                        val("label", byo_kit::page::shorten(&name, 40)),
                        val("icon", "sf:xmark fd:window-close"),
                        val("size", "sm"),
                    ];
                    page.put("button", &format!("without-{i}"), &props);
                }
            });
        }));
    }
    let hint = format!(
        "Message to {}, with @ for files",
        app.agent_name(&chat.agent)
    );
    let field = [
        flag("multiline"),
        flag("grow"),
        flag("submit"),
        val("rows", "2"),
        val("variant", "plain"),
        val("placeholder", hint),
        val("default-value", &*chat.first),
        val("events", "input,selection"),
        val("class", "w-full max-h-60"),
    ];
    let id = format!("say-{key}-{}", chat.round);
    all.push(Part::new("text-field", id, |id, page| {
        page.put("text-field", id, &field);
    }));
    all.push(Part::new("view", "options", |id, page| {
        page.view(id, "w-full flex-row flex-wrap items-center gap-2", |page| {
            let attach = [
                val("icon", "sf:paperclip fd:mail-attachment"),
                val("label", "Attach files"),
                val("size", "sm"),
                val("variant", "ghost"),
            ];
            page.put("button", "do-attach", &attach);
            let is_ready = matches!(chat.state, State::Ready | State::Working);
            for (i, knob) in chat.talk.knobs.iter().enumerate().take(6) {
                option(i, knob, is_ready, page);
            }
            page.view("options-space", "flex-1 min-w-0", |_| ());
            if let Some(usage) = chat.talk.usage.as_ref().filter(|u| u.size > 0) {
                let (used, size) = (words::count(usage.used), words::count(usage.size));
                let cost = match usage.cost.is_empty() {
                    true => String::new(),
                    false => format!(", {}", usage.cost),
                };
                page.text("usage", &format!("{used} of {size}{cost}"), SMALL);
            }
            let mut send = vec![
                val(
                    "label",
                    if chat.state == State::Working {
                        "Send after"
                    } else {
                        "Send"
                    },
                ),
                val("size", "sm"),
                val("variant", "primary"),
            ];
            let is_empty = chat.draft.trim().is_empty() && chat.with.is_empty();
            flag_if(&mut send, "disabled", is_empty);
            page.put("button", "do-send", &send);
        });
    }));
    all
}

fn option(i: usize, knob: &Knob, is_ready: bool, page: &mut Page) {
    let id = format!("knob-{i}");
    let name = words::line(&knob.name, 30);
    match &knob.setting {
        Setting::One { value, choices } => {
            let line = |(i, (value, name, _)): (usize, &(String, String, String))| {
                let name = if name.is_empty() { value } else { name };
                format!("{i}={}", words::line(name, 40))
            };
            let options: Vec<_> = choices.iter().enumerate().map(line).collect();
            let at = choices.iter().position(|(v, ..)| v == value);
            let mut props = vec![
                val("options", options.join("\n")),
                val("value", at.map_or(String::new(), |at| at.to_string())),
                val("placeholder", name),
                val("size", "sm"),
                val("class", "max-w-[200px]"),
            ];
            flag_if(&mut props, "disabled", !is_ready);
            page.put("select", &id, &props);
        }
        Setting::Flag(is_on) => {
            let mut props = vec![val("label", name), val("checked", is_on.to_string())];
            flag_if(&mut props, "disabled", !is_ready);
            page.put("switch", &id, &props);
        }
    }
}

fn menus(app: &App) -> Vec<Part> {
    let chat = app.chat();
    let link = chat.and_then(|c| app.links.get(&c.link?));
    let is_possible = |name: &str| match name {
        "here" | "earlier" | "attach" | "forget" | "copy-all" | "end" => chat.is_some(),
        "copy-answer" => chat.is_some_and(|c| c.talk.last_answer().is_some()),
        "stop" => chat.is_some_and(|c| matches!(c.state, State::Working | State::Starting)),
        "waiting" => app
            .asks
            .iter()
            .any(|a| a.session.is_some() && a.session != app.current),
        "next" | "previous" => app.chats.len() > 1,
        "sign-in" => link.is_some_and(|l| !l.methods.is_empty()),
        "sign-out" => link.is_some_and(|l| l.can.signs_out),
        _ => true,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    if *name == "thoughts" {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", app.settings.is("thoughts"));
                    }
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

// -- Sheets -----------------------------------------------------------------------

fn sheet(app: &mut App, page: &mut Page) {
    let is_new = std::mem::take(&mut app.is_sheet_new);
    let old = app.view.has_sheet;
    if let Some((kind, id)) = old.filter(|_| is_new || app.sheet.is_none()) {
        page.remove(kind, id);
        app.view.sheet.clear();
        app.view.has_sheet = None;
    }
    let Some(sheet) = &app.sheet else {
        return;
    };
    let (title, size, focus) = match sheet {
        Sheet::New { .. } => ("New session", (460, 360), "new-folder"),
        Sheet::SignIn { .. } => ("Sign in", (460, 420), "sheet-body"),
        Sheet::Terminal { .. } => ("Sign in", (720, 520), "term-login"),
        Sheet::Add { .. } => ("Add an agent", (460, 420), "add-name"),
        Sheet::Registry { .. } => ("Add from the registry", (520, 540), "reg-find"),
        Sheet::Agents => ("Agents", (460, 460), "sheet-body"),
        Sheet::Address(_) => ("Open a link", (460, 260), "sheet-body"),
        Sheet::Quit => {
            if app.view.has_sheet.is_none() {
                Alert::new("End anyway?")
                    .text("An agent still works. It is stopped if you end this now.")
                    .danger("yes", "End")
                    .cancel()
                    .with("app-id", APP)
                    .parent("w")
                    .put("sure", page);
                app.view.has_sheet = Some(("alert", "sure"));
            }
            return;
        }
    };
    let is_first = app.view.has_sheet.is_none();
    if is_first {
        let window = [
            val("title", title),
            val("app-id", APP),
            val("parent", "w"),
            flag("sheet"),
            flag("modal"),
            val("width", size.0.to_string()),
            val("height", size.1.to_string()),
        ];
        page.put_with("app-window", "sheet", &window, |page| {
            let class =
                "w-full h-full flex-col gap-3 p-5 skin-window-content rounded-concentric overflow-clip";
            let body = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put("view", "sheet-body", &body);
        });
        app.view.has_sheet = Some(("app-window", "sheet"));
    }
    let mut parts = vec![text(
        "sheet-title",
        title,
        "text-base font-semibold text-fg w-full shrink-0",
    )];
    parts.extend(match sheet {
        Sheet::New {
            agent,
            first,
            error,
            ..
        } => new_sheet(app, agent, first, error),
        Sheet::SignIn {
            link,
            error,
            is_waiting,
        } => sign_in_sheet(app, *link, error, *is_waiting),
        Sheet::Terminal { command, .. } => terminal_sheet(command),
        Sheet::Add { error, .. } => add_sheet(error),
        Sheet::Registry {
            found,
            query,
            chosen,
        } => registry_sheet(found.as_ref(), query, chosen.as_ref()),
        Sheet::Agents => agents_sheet(app),
        Sheet::Address(address) => address_sheet(address),
        Sheet::Quit => Vec::new(),
    });
    app.view.sheet.update("sheet-body", parts, page);
    if is_first {
        page.focus(focus, "");
    }
}

fn buttons(all: &[(&str, &str, &str)]) -> Part {
    Part::new("view", "sheet-buttons", |id, page| {
        page.view(id, "w-full shrink-0 flex-row justify-end gap-2", |page| {
            for (name, label, variant) in all {
                // One without a variant can't be pressed yet.
                let look = if variant.is_empty() {
                    "primary"
                } else {
                    variant
                };
                let mut props = vec![val("label", *label), val("variant", look)];
                flag_if(&mut props, "disabled", variant.is_empty());
                page.put("button", &format!("sheet-{name}"), &props);
            }
        });
    })
}

fn space() -> Part {
    Part::new("view", "sheet-space", |id, page| {
        page.view(id, "flex-1 min-h-0", |_| ());
    })
}

fn error_text(error: &str) -> Option<Part> {
    (!error.is_empty()).then(|| text("sheet-error", error, ERROR))
}

fn new_sheet(app: &App, agent: &str, folder: &str, error: &str) -> Vec<Part> {
    let line = |(i, agent): (usize, &Agent)| format!("{i}={}", agent.name.replace('\n', " "));
    let options: Vec<_> = app.agents.iter().enumerate().map(line).collect();
    let at = app.agents.iter().position(|a| a.id == agent);
    let select = Part::new("select", "new-agent", |id, page| {
        let props = [
            val("options", options.join("\n")),
            val("value", at.map_or(String::new(), |at| at.to_string())),
            val("class", "w-full"),
        ];
        page.put("select", id, &props);
    });
    let place = Part::new("view", "new-place", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            let props = [
                val("value", folder),
                val("placeholder", "Folder"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", "new-folder", &props);
            page.put("button", "sheet-folder", &[val("label", "Choose…")]);
        });
    });
    let agent = at.map(|at| &app.agents[at]);
    let way = agent.and_then(|a| a.launch(None)).map(|(_, way)| way);
    let (command, note) = match (&way, agent) {
        (Some(way), _) => {
            let note = match way[0].as_str() {
                "npx" | "uvx" => {
                    "This isn’t installed here, so it is downloaded first, by this command:"
                }
                _ => "It is started with this command:",
            };
            (Agent::command(way), note.to_owned())
        }
        (None, Some(agent)) => {
            let ways: Vec<_> = agent.ways.iter().map(|w| Agent::command(w)).collect();
            let note = format!("{} isn’t installed. It would be started with:", agent.name);
            (ways.join("\nor "), note)
        }
        (None, None) => (String::new(), "Choose an agent.".to_owned()),
    };
    let mut all = vec![
        select,
        place,
        text("new-note", &note, NOTE),
        text("new-command", &command, MONO),
        text(
            "new-warning",
            "It can read and change what is in the folder, and it is a program like any other: \
             not everything that it does goes through this app.",
            SMALL,
        ),
    ];
    all.extend(error_text(error));
    let website = agent.map(|a| a.website.as_str()).filter(|w| !w.is_empty());
    if let Some(website) = website.filter(|_| way.is_none()) {
        all.push(text("new-website", &words::reveal(website), MONO));
    }
    all.push(space());
    let yes = if way.is_some() { "primary" } else { "" };
    all.push(buttons(&[
        ("add", "Add an agent…", "ghost"),
        ("no", "Cancel", "default"),
        ("yes", "Start", yes),
    ]));
    all
}

fn sign_in_sheet(app: &App, number: u64, error: &str, is_waiting: bool) -> Vec<Part> {
    let mut all = Vec::new();
    let link = app.links.get(&number);
    let name = link.map_or("The agent", |l| app.agent_name(&l.agent));
    let asks: Vec<&asks::Ask> = app
        .asks
        .iter()
        .filter(|a| a.connection == number && a.session.is_none())
        .collect();
    if let Some(ask) = stage::ask(
        &asks,
        name,
        app.form_error.as_ref().map(|(_, e)| e.as_str()),
    ) {
        all.push(ask);
    } else if is_waiting {
        let note = format!("{name} is waiting. Go on in the browser, if it has opened one.");
        all.push(text("sheet-note", &note, NOTE));
    } else {
        let note = format!(
            "{name} does this itself, and keeps what it needs for that. This app doesn’t get to \
             know your password or key."
        );
        all.push(text("sheet-note", &note, NOTE));
        let methods = link.map(|l| l.methods.as_slice()).unwrap_or_default();
        if methods.is_empty() {
            let note = "It doesn’t say how. Start it in a terminal once to sign in.";
            all.push(text("sheet-none", note, NOTE));
        }
        all.push(Part::new("scroll-view", "ways-scroll", |_, page| {
            page.scroll("ways", "w-full flex-1 min-h-0", "flex-col gap-3", |page| {
                for (i, method) in methods.iter().enumerate() {
                    way_to_sign_in(i, method, page);
                }
            });
        }));
    }
    all.extend(error_text(error));
    all.push(space());
    all.push(buttons(&[("no", "Cancel", "default")]));
    all
}

fn way_to_sign_in(i: usize, method: &crate::link::Method, page: &mut Page) {
    page.view(
        &format!("ways-{i}"),
        "w-full shrink-0 flex-col gap-1",
        |page| {
            let props = [val("label", &*method.name), val("class", "w-full")];
            page.put("button", &format!("way-{i}"), &props);
            if !method.about.is_empty() {
                page.text(&format!("ways-{i}-about"), &method.about, SMALL);
            }
            if let Some((words, variables)) = &method.terminal {
                let variables = variables
                    .iter()
                    .map(|(name, value)| format!(", with {name}={value}"));
                let what = match words.split_first() {
                    Some((first, rest)) => words::command(first, rest),
                    None => "nothing more".to_owned(),
                };
                let what = format!("In a terminal: {what}{}", variables.collect::<String>());
                page.text(&format!("ways-{i}-how"), &words::reveal(&what), SMALL);
            }
        },
    );
}

fn terminal_sheet(command: &str) -> Vec<Part> {
    let term = Part::new("view", "term-login", |id, page| {
        let props = [
            val(
                "class",
                "w-full flex-1 min-h-0 p-2 rounded-lg bg-black overflow-clip",
            ),
            val("events", "keydown, textinput"),
            val("cursor", "text"),
            flag("focusable"),
        ];
        page.put_with("view", id, &props, |page| {
            let props = [
                flag("interactive"),
                val("class", "w-full h-full"),
                val("scrollback", "1000"),
                val("font-size", "13"),
            ];
            page.put("tty", "tty-login", &props);
        });
    });
    vec![
        text("sheet-command", command, MONO),
        term,
        buttons(&[("no", "Cancel", "default")]),
    ]
}

fn field(id: &'static str, hint: &str, more: &[Prop]) -> Part {
    let mut props = vec![
        val("placeholder", hint),
        val("spelling", "off"),
        val("events", "input"),
        val("class", "w-full"),
    ];
    props.extend_from_slice(more);
    Part::new("text-field", id, |id, page| {
        page.put("text-field", id, &props)
    })
}

fn add_sheet(error: &str) -> Vec<Part> {
    let note = "Any program that speaks the Agent Client Protocol over stdin and stdout. Its \
                website says with which command.";
    let several = [flag("multiline"), val("rows", "3")];
    let mut all = vec![
        text("sheet-note", note, NOTE),
        field("add-name", "Name", &[]),
        field("add-command", "Command, such as my-agent --acp", &[]),
        field(
            "add-variables",
            "Variables, such as NAME=value, one per line",
            &several,
        ),
    ];
    all.extend(error_text(error));
    all.push(space());
    all.push(buttons(&[
        ("registry", "From the registry…", "ghost"),
        ("no", "Cancel", "default"),
        ("yes", "Add", "primary"),
    ]));
    all
}

/// Those that fit to what someone looks for
pub fn found_in<'a>(all: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let is_it = |e: &&Entry| {
        query.trim().is_empty()
            || byo_kit::find::rank(&[e.agent.name.as_str(), e.about.as_str()], query).is_some()
    };
    all.iter().filter(is_it).collect()
}

fn registry_sheet(
    found: Option<&Result<Vec<Entry>, String>>,
    query: &str,
    chosen: Option<&String>,
) -> Vec<Part> {
    let note = "Agents of the registry of the Agent Client Protocol. Others have made them, and \
                nobody here has checked them. They are downloaded when they are started.";
    let mut all = vec![text("sheet-note", note, NOTE)];
    let mut yes = "";
    match found {
        None => {
            all.push(text("reg-wait", "Getting the list…", NOTE));
            all.push(space());
        }
        Some(Err(e)) => {
            all.extend(error_text(&format!(
                "The list can’t be loaded: {}",
                words::reveal(e)
            )));
            all.push(space());
        }
        Some(Ok(entries)) => {
            all.push(field("reg-find", "Search", &[]));
            let shown = found_in(entries, query);
            let at = shown.iter().position(|e| Some(&e.agent.id) == chosen);
            all.push(registry_list(&shown, at));
            if let Some(entry) = at.map(|at| shown[at]) {
                yes = "primary";
                let variables = entry.agent.variables.iter();
                let variables = variables.map(|(name, value)| format!("{name}={value}\n"));
                let command = Agent::command(&entry.agent.ways[0]);
                let command = format!("{}{command}", variables.collect::<String>());
                all.push(text("reg-command", &words::reveal(&command), MONO));
            }
        }
    }
    all.push(buttons(&[("no", "Cancel", "default"), ("yes", "Add", yes)]));
    all
}

fn registry_list(shown: &[&Entry], at: Option<usize>) -> Part {
    let props = [
        val("count", shown.len().to_string()),
        val("item-height", "46"),
        val("selected", at.map_or(String::new(), |at| at.to_string())),
        val(
            "class",
            "w-full flex-1 min-h-0 rounded-lg border border-line-faint",
        ),
    ];
    Part::new("list-view", "reg-list", |id, page| {
        page.put_with("list-view", id, &props, |page| {
            // There are a few dozen, so they can all be there.
            for (i, entry) in shown.iter().enumerate() {
                let id = format!("entry-{i}");
                let class = "w-full h-full flex-col justify-center px-3";
                let props = [val("index", i.to_string()), val("class", class)];
                page.put_with("list-item", &id, &props, |page| {
                    let class = "text-sm text-fg truncate w-full";
                    page.text(&format!("{id}-name"), &entry.agent.name, class);
                    let class = "text-xs text-fg-muted truncate w-full";
                    page.text(&format!("{id}-about"), &entry.about, class);
                });
            }
        });
    })
}

fn agents_sheet(app: &App) -> Vec<Part> {
    let list = Part::new("scroll-view", "agents-scroll", |_, page| {
        page.scroll(
            "agents",
            "w-full flex-1 min-h-0",
            "flex-col gap-3",
            |page| {
                for (i, agent) in app.agents.iter().enumerate() {
                    let id = format!("agent-{i}");
                    let class = "w-full shrink-0 flex-row items-center gap-3";
                    page.view(&id, class, |page| agent_row(&id, i, agent, page));
                }
            },
        );
    });
    vec![
        list,
        buttons(&[
            ("registry", "From the registry…", "ghost"),
            ("add", "Add…", "default"),
            ("no", "Done", "primary"),
        ]),
    ]
}

fn agent_row(id: &str, i: usize, agent: &Agent, page: &mut Page) {
    let launch = agent.launch(None);
    let (command, note) = match &launch {
        Some((_, way)) if way[0] == "npx" || way[0] == "uvx" => (Agent::command(way), "Downloaded"),
        Some((_, way)) => (Agent::command(way), "Installed"),
        None => (Agent::command(&agent.ways[0]), "Not installed"),
    };
    page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
        let name = format!("{} · {note}", agent.name);
        page.text(
            &format!("{id}-name"),
            &name,
            "text-sm text-fg truncate w-full",
        );
        page.text(&format!("{id}-command"), &command.replace('\n', " "), MONO);
    });
    if agent.is_own {
        let props = [
            val("label", "Remove"),
            val("size", "sm"),
            val("variant", "ghost"),
        ];
        page.put("button", &format!("unadd-{i}"), &props);
    }
}

fn address_sheet(address: &str) -> Vec<Part> {
    let can_open = crate::is_website(address);
    let note = match can_open {
        true => "The agent has written this link. It goes to:",
        false => "The agent has written this link. It isn’t a website, so it can only be copied:",
    };
    let all = Part::new("scroll-view", "address-scroll", |_, page| {
        page.scroll("address", "w-full flex-1 min-h-0", "flex-col", |page| {
            let props = [val("content", words::reveal(address)), val("class", MONO)];
            page.put("text", "address-text", &props);
        });
    });
    let yes = if can_open { "primary" } else { "" };
    vec![
        text("sheet-note", note, NOTE),
        all,
        buttons(&[
            ("copy", "Copy", "default"),
            ("no", "Cancel", "default"),
            ("yes", "Open", yes),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staying_at_the_end() {
        let mut view = View::default();
        let size = |all: f64| [val("height", "100"), val("content-height", all.to_string())];
        let to = |view: &mut View, y: f64| {
            view.wants_end = false;
            view.scrolled(&[val("scroll-y", y.to_string())]);
            assert!(!view.wants_end);
        };
        view.resized(&size(1000.0));
        assert!(view.wants_end);
        to(&mut view, 900.0);
        assert!(!view.is_away);
        // More was added.
        view.resized(&size(1500.0));
        assert!(!view.is_away && view.wants_end);
        to(&mut view, 700.0);
        to(&mut view, 800.0);
        assert!(view.is_away);
        view.resized(&size(1600.0));
        assert!(!view.wants_end);
        to(&mut view, 1490.0);
        assert!(!view.is_away);
        // Most of it was closed, which nobody has scrolled for.
        view.resized(&size(300.0));
        to(&mut view, 200.0);
        assert!(!view.is_away);
        // It is less far than was said, but that was us.
        view.resized(&size(900.0));
        view.is_going = true;
        to(&mut view, 100.0);
        assert!(!view.is_away);
    }

    #[test]
    fn names_of_menus() {
        let names: Vec<_> = MENUS.iter().flat_map(|(_, items)| items.iter()).collect();
        let keys: Vec<_> = names
            .iter()
            .map(|i| i.2)
            .filter(|k| !k.is_empty())
            .collect();
        let different: BTreeSet<_> = keys.iter().collect();
        assert_eq!(keys.len(), different.len());
    }

    #[test]
    fn times() {
        assert_eq!(describe_time(0), "");
        assert!(describe_time(crate::now()).contains(':'));
        assert!(describe_time(1_000_000_000).ends_with("2001"));
    }
}
