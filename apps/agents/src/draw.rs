//! What the window looks like.

use std::collections::{BTreeSet, HashMap};

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::Empty;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::number;
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{tr, tr_later, trc, trc_later, trn};

use crate::agents::{Agent, Entry};
use crate::asks;
use crate::session::{Knob, Setting};
use crate::stage::{self, Context, Drawn, Links, Pictures};
use crate::{APP, App, Chat, Row, Sheet, State, paths, words};
use byo_acp::tools::{self, Deed};

/// Narrower windows have either the list or a session.
pub const NARROW: f64 = 680.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const NEW: &str = "sf:square.and.pencil fd:document-new";
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 5] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Session…"), "Ctrl+N"),
            (
                "here",
                tr_later!("New Session in Same Folder"),
                "Ctrl+Shift+N",
            ),
            (
                "earlier",
                tr_later!("Show Earlier Sessions"),
                "Ctrl+Shift+E",
            ),
            LINE,
            ("attach", tr_later!("Attach Files…"), "Ctrl+Shift+A"),
            LINE,
            ("forget", tr_later!("Remove from List"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy-answer", tr_later!("Copy Last Answer"), "Ctrl+Shift+C"),
            ("copy-all", tr_later!("Copy Conversation"), ""),
            (
                "paste-files",
                tr_later!("Paste Image or Files"),
                "Ctrl+Alt+V",
            ),
            LINE,
            ("find", tr_later!("Find Session…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "Session"),
        &[
            ("stop", tr_later!("Stop"), "Ctrl+."),
            ("waiting", tr_later!("Go to Waiting Session"), "Ctrl+J"),
            LINE,
            // Translators: What the agent is allowed to do on this computer
            ("access", tr_later!("Computer Access…"), ""),
            LINE,
            ("next", tr_later!("Next Session"), "Ctrl+Alt+Down"),
            ("previous", tr_later!("Previous Session"), "Ctrl+Alt+Up"),
            ("end", tr_later!("Scroll to End"), "Ctrl+Down"),
        ],
    ),
    (
        trc_later!("menu", "Agent"),
        &[
            ("sign-in", tr_later!("Sign In…"), ""),
            ("sign-out", tr_later!("Sign Out"), ""),
            LINE,
            ("add", tr_later!("Add Agent…"), ""),
            ("registry", tr_later!("Add from Registry…"), ""),
            ("agents", tr_later!("Manage Agents"), "Ctrl+Shift+G"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("thoughts", tr_later!("Show Thoughts"), "Ctrl+Shift+T"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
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
        val("title", tr!("Agents")),
        val("app-id", APP),
        val("width", "1000"),
        val("height", "700"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "400"),
    ];
    let body = byo_kit::page::window("row", "keydown, resize, dragover capture");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                let new = ["do-new-bar", NEW, tr!("New Session")];
                split::phone_bar_and(page, "w", tr!("Agents"), new);
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "44"),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                page.put("list-view", "list", &list);
            };
            split::split_at(page, APP, 270, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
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
                    let class =
                        "w-full max-w-3xl mx-auto shrink-0 flex-col gap-2 px-5 pb-safe-or-4";
                    page.view("foot", class, |page| {
                        page.view("foot-top", "w-full flex-col gap-2", |_| ());
                        let props = [val("class", "hidden"), val("events", "keydown capture")];
                        page.put("view", "composer", &props);
                    });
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
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    split::go(page, &app.route());

    let side = side(app);
    app.view.side.update("side-top", side, page);
    list(app, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        rest(app, panes, page);
    }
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

/// What is about one chat
fn rest(app: &mut App, panes: Panes, page: &mut Page) {
    let has_one = app.chat().is_some();
    let path = [titles::path(app.chat().map(|c| c.folder.as_path()))];
    app.view.keep("app-window", "w", &path, page);
    let bar = split::with_toggle(bar(app), panes);
    app.view.bar.update_in("toolbar", "bar-top", bar, page);
    talk(app, page);
    let top = foot(app);
    app.view.top.update("foot-top", top, page);
    let class = match has_one {
        true => {
            "w-full flex-col gap-1 p-2 rounded-xl border border-control-line bg-field inside-fg-on-field"
        }
        false => "hidden",
    };
    let props = [val("class", class)];
    app.view.keep("view", "composer", &props, page);
    let parts = composer(app);
    app.view.composer.update("composer", parts, page);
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
        all.push(icon("back", "sf:chevron.left fd:go-previous", tr!("Back")));
    }
    // Its icon is that of the folder where the agent works.
    all.push(match chat {
        Some(chat) => {
            let folder = words::reveal(&paths::show(&chat.folder));
            let place = tr!(
                "{agent} in {folder}",
                agent = app.agent_name(&chat.agent),
                folder
            );
            titles::item("w", Some(&chat.folder), chat.name(), &place)
        }
        None => titles::item("w", None, "", ""),
    });
    if let Some(chat) = chat {
        if chat.state == State::Working {
            all.push(icon("stop", "sf:stop.fill fd:process-stop", tr!("Stop")));
        }
        if chat.has_tools() {
            let sign = "sf:hand.raised fd:dialog-password";
            all.push(icon("access", sign, tr!("Computer Access")));
        }
        all.push(icon(
            "earlier",
            "sf:clock fd:document-open-recent",
            tr!("Earlier Sessions"),
        ));
    }
    all.push(icon("new", NEW, tr!("New Session")));
    all
}

fn side(app: &App) -> Vec<Part> {
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![split::search_row(find)];
    // The toolbar isn't there then.
    if app.is_narrow() {
        let props = [
            val("label", tr!("New Session")),
            val("class", "phone:hidden"),
        ];
        all.push(Part::new("button", "do-new-too", |id, page| {
            page.put("button", id, &props);
        }));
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
        byo_kit::formats::time(&time, format)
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
            let class = "w-full h-full flex-row items-center px-side-item gap-2";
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
        (_, true) => ("sf:hand.raised fd:dialog-question", tr!("Waiting for you")),
        (State::Working, _) => ("sf:hourglass fd:content-loading", tr!("Working…")),
        (State::Starting, _) => ("sf:hourglass fd:content-loading", tr!("Starting…")),
        (State::SignedOut, _) => (
            "sf:person.crop.circle fd:avatar-default",
            tr!("Sign-in required"),
        ),
        (State::Broken(_), _) => (
            "sf:exclamationmark.triangle fd:dialog-warning",
            tr!("Ended"),
        ),
        (State::Ready, _) if chat.is_unread => (
            "sf:checkmark.circle fd:emblem-default",
            trc!("state", "Done"),
        ),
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
        parts.push(button("do-more", tr!("Show Earlier"), "ghost", false));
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
    let empty = Empty::new(tr!("Start a Session"))
        .icon("sf:bubble.left.and.bubble.right fd:user-available")
        .note(tr!(
            "Agents such as Claude Code and Codex work on the files in a folder."
        ))
        .button("do-new-here", tr!("New Session…"), "primary");
    // It is where the conversation would be, which is only as high as what is in it.
    vec![Part::new("view", "empty", |id, page| {
        let class = "w-full flex-col items-center gap-3 pt-24";
        page.view(id, class, |page| empty.draw_inside(id, page));
    })]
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
        let first = words::line(&chat.queue[0], 100);
        let note = trn!(
            "Will be sent when the agent is done: {first}",
            "{count} messages will be sent when the agent is done. Next: {first}",
            chat.queue.len(),
            first
        );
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
    let (row, around) = match byo_kit::device::is_phone("w") {
        true => (44, 26),
        false => (32, 14),
    };
    let class = "w-full rounded-xl border border-line bg-raised overflow-clip";
    let props = [
        val("count", count.to_string()),
        val("item-height", row.to_string()),
        val("selected", offers.at.to_string()),
        val("class", format!("{class} h-[{}px]", row * count + around)),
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
    let hint = tr!(
        "Message {name}. Type @ to add files",
        name = app.agent_name(&chat.agent)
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
                val("label", tr!("Attach Files")),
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
                let mut text = tr!("{used} of {total}", used, total = size);
                if !usage.cost.is_empty() {
                    text = format!("{text}, {}", usage.cost);
                }
                page.text("usage", &text, SMALL);
            }
            let mut send = vec![
                val(
                    "label",
                    if chat.state == State::Working {
                        // Translators: Sends the message as soon as the agent has finished what it is doing
                        trc!("button", "Queue")
                    } else {
                        tr!("Send")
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
        "here" | "earlier" | "attach" | "access" | "forget" | "copy-all" | "end" => chat.is_some(),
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
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        if name == "thoughts" {
            item.check(app.settings.is("thoughts"));
        }
        item.disable(!is_possible(name));
    })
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
    // Those without a height are as high as what is in them.
    let (title, width, height, focus) = match sheet {
        Sheet::New { .. } => (tr!("New Session"), 460, None, "new-folder"),
        Sheet::SignIn { .. } => (tr!("Sign In"), 460, None, "sheet-body"),
        Sheet::Terminal { .. } => (tr!("Sign In"), 720, Some(520), "term-login"),
        Sheet::Add { .. } => (tr!("Add Agent"), 460, None, "add-name"),
        Sheet::Registry { .. } => (tr!("Add from Registry"), 520, Some(540), "reg-find"),
        Sheet::Agents => (tr!("Agents"), 460, None, "sheet-body"),
        Sheet::Access => (tr!("Computer Access"), 460, None, "sheet-body"),
        Sheet::Address(_) => (tr!("Open Link"), 460, None, "sheet-body"),
    };
    let is_first = app.view.has_sheet.is_none();
    if is_first {
        let window = [
            val("title", title),
            val("app-id", APP),
            val("parent", "w"),
            flag("sheet"),
            flag("modal"),
            val("width", width.to_string()),
            match height {
                Some(height) => val("height", height.to_string()),
                None => flag("fit-height"),
            },
        ];
        page.put_with("app-window", "sheet", &window, |page| {
            let body = byo_kit::page::sheet("keydown");
            page.put("view", "sheet-body", &body);
        });
        app.view.has_sheet = Some(("app-window", "sheet"));
    }
    let (content, actions) = match sheet {
        Sheet::New {
            agent,
            first,
            error,
            has_info,
            ..
        } => new_sheet(app, agent, first, error, *has_info),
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
        Sheet::Access => access_sheet(app),
        Sheet::Address(address) => address_sheet(address),
    };
    let dialog = Dialog::new("sheet-dialog", title, actions);
    // These have a list or so that scrolls.
    let dialog = match sheet {
        Sheet::Terminal { .. } | Sheet::Registry { .. } => dialog.fills(),
        Sheet::Agents | Sheet::Access | Sheet::Address(_) => dialog.fills(),
        _ => dialog,
    };
    let parts = vec![dialog.part(content)];
    app.view.sheet.update("sheet-body", parts, page);
    if is_first {
        page.focus(focus, "");
    }
}

/// What is in a sheet, and its buttons
type Inside = (Vec<Part>, Actions);

fn cancel() -> Actions {
    Actions::new().cancel("sheet-no", tr!("Cancel"))
}

fn space() -> Part {
    Part::new("view", "sheet-space", |id, page| {
        page.view(id, "flex-1 min-h-0", |_| ());
    })
}

fn error_text(error: &str) -> Option<Part> {
    (!error.is_empty()).then(|| text("sheet-error", error, ERROR))
}

fn new_sheet(app: &App, agent: &str, folder: &str, error: &str, has_info: bool) -> Inside {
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
                val("placeholder", tr!("Folder")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", "new-folder", &props);
            page.put("button", "sheet-folder", &[val("label", tr!("Choose…"))]);
        });
    });
    let agent = at.map(|at| &app.agents[at]);
    let way = agent.and_then(|a| a.launch(None)).map(|(_, way)| way);
    let (command, note) = match (&way, agent) {
        (Some(way), Some(agent)) => {
            let is_loaded = matches!(way[0].as_str(), "npx" | "uvx");
            let note = is_loaded.then(|| tr!("{name} will be downloaded.", name = agent.name));
            (Agent::command(way), note)
        }
        (None, Some(agent)) => {
            let way = |(i, way): (usize, &Vec<String>)| match (i, Agent::command(way)) {
                (0, command) => command,
                // Translators: Another command that does the same, on a line of its own
                (_, command) => tr!("or {command}", command),
            };
            let ways: Vec<_> = agent.ways.iter().enumerate().map(way).collect();
            let note = tr!("{name} isn’t installed.", name = agent.name);
            (ways.join("\n"), Some(note))
        }
        (_, None) => (String::new(), Some(tr!("Choose an agent").to_owned())),
    };
    let mut all = vec![select, place];
    all.extend(note.map(|note| text("new-note", &note, NOTE)));
    let warning = tr!("The agent can read and change files in this folder, and run programs.");
    all.push(text("new-warning", warning, NOTE));
    all.extend(error_text(error));
    if !command.is_empty() {
        all.push(Part::new("view", "new-info", |id, page| {
            page.view(id, "w-full flex-row", |page| {
                let label = if has_info {
                    tr!("Less Info")
                } else {
                    tr!("More Info")
                };
                let props = [val("label", label), val("variant", "ghost")];
                page.put("button", "sheet-info", &props);
            });
        }));
        if has_info {
            all.push(text("new-command", &command, MONO));
            let website = agent.map_or("", |a| a.website.as_str());
            if !website.is_empty() {
                all.push(text("new-website", &words::reveal(website), MONO));
            }
        }
    }
    let actions = cancel()
        .also("sheet-add", tr!("Add Agent…"))
        .variant("ghost")
        .confirm("sheet-yes", tr!("Start"))
        .disabled_if(way.is_none());
    (all, actions)
}

fn sign_in_sheet(app: &App, number: u64, error: &str, is_waiting: bool) -> Inside {
    let mut all = Vec::new();
    let link = app.links.get(&number);
    let name = link.map_or(tr!("The agent"), |l| app.agent_name(&l.agent));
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
        let note = tr!(
            "{name} is waiting. If a browser window opened, continue there.",
            name
        );
        all.push(text("sheet-note", &note, NOTE));
    } else {
        let note = tr!(
            "{name} handles signing in itself, and stores what it needs. This app never sees your \
             password or key.",
            name
        );
        all.push(text("sheet-note", &note, NOTE));
        let methods = link.map(|l| l.methods.as_slice()).unwrap_or_default();
        if methods.is_empty() {
            let note =
                tr!("This agent doesn’t say how to sign in. Run it once in a terminal to sign in.");
            all.push(text("sheet-none", note, NOTE));
        }
        all.push(Part::new("view", "ways", |id, page| {
            page.view(id, "w-full shrink-0 flex-col gap-3", |page| {
                for (i, method) in methods.iter().enumerate() {
                    way_to_sign_in(i, method, page);
                }
            });
        }));
    }
    all.extend(error_text(error));
    (all, cancel())
}

fn way_to_sign_in(i: usize, method: &crate::news::Method, page: &mut Page) {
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
                    .map(|(name, value)| format!("{name}={value}"));
                let variables = variables.collect::<Vec<_>>().join(", ");
                let what = match words.split_first() {
                    Some((first, rest)) => words::command(first, rest),
                    None => tr!("no arguments").to_owned(),
                };
                let what = match variables.is_empty() {
                    true => tr!("In a terminal: {command}", command = what),
                    false => tr!(
                        "In a terminal: {command}, with {variables}",
                        command = what,
                        variables
                    ),
                };
                page.text(&format!("ways-{i}-how"), &words::reveal(&what), SMALL);
            }
        },
    );
}

fn terminal_sheet(command: &str) -> Inside {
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
    (vec![text("sheet-command", command, MONO), term], cancel())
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

fn add_sheet(error: &str) -> Inside {
    let note = tr!(
        "Add any program that supports the Agent Client Protocol over stdin and stdout. Its \
                website should list the command."
    );
    let several = [flag("multiline"), val("rows", "3")];
    let mut all = vec![
        text("sheet-note", note, NOTE),
        field("add-name", tr!("Name"), &[]),
        field("add-command", tr!("Command, such as my-agent --acp"), &[]),
        field(
            "add-variables",
            tr!("Environment variables, such as NAME=value, one per line"),
            &several,
        ),
    ];
    all.extend(error_text(error));
    let actions = cancel()
        .also("sheet-registry", tr!("From Registry…"))
        .variant("ghost")
        .confirm("sheet-yes", tr!("Add"));
    (all, actions)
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
) -> Inside {
    let note = tr!(
        "Agents from the Agent Client Protocol registry. They’re made by third parties, and \
                nobody at BYO/OS has reviewed them. They’re downloaded when you start them."
    );
    let mut all = vec![text("sheet-note", note, NOTE)];
    let mut has_chosen = false;
    match found {
        None => {
            all.push(text("reg-wait", tr!("Loading list…"), NOTE));
            all.push(space());
        }
        Some(Err(e)) => {
            all.extend(error_text(&tr!(
                "The list can’t be loaded: {error}",
                error = words::reveal(e)
            )));
            all.push(space());
        }
        Some(Ok(entries)) => {
            all.push(field("reg-find", tr!("Search"), &[]));
            let shown = found_in(entries, query);
            let at = shown.iter().position(|e| Some(&e.agent.id) == chosen);
            all.push(registry_list(&shown, at));
            if let Some(entry) = at.map(|at| shown[at]) {
                has_chosen = true;
                let variables = entry.agent.variables.iter();
                let variables = variables.map(|(name, value)| format!("{name}={value}\n"));
                let command = Agent::command(&entry.agent.ways[0]);
                let command = format!("{}{command}", variables.collect::<String>());
                all.push(text("reg-command", &words::reveal(&command), MONO));
            }
        }
    }
    let actions = cancel()
        .confirm("sheet-yes", tr!("Add"))
        .disabled_if(!has_chosen);
    (all, actions)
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

/// What scrolls in a sheet goes over the padding of that, so that its bar is at the edge.
const SCROLLED: &str = "flex-1 min-h-0 -mx-dialog";

fn agents_sheet(app: &App) -> Inside {
    let list = Part::new("scroll-view", "agents-scroll", |_, page| {
        page.scroll_fit("agents", SCROLLED, "flex-col gap-3 px-dialog", |page| {
            for (i, agent) in app.agents.iter().enumerate() {
                let id = format!("agent-{i}");
                let class = "w-full shrink-0 flex-row items-center gap-3";
                page.view(&id, class, |page| agent_row(&id, i, agent, page));
            }
        });
    });
    let actions = Actions::new()
        .also("sheet-registry", tr!("From Registry…"))
        .variant("ghost")
        .also("sheet-add", tr!("Add…"))
        .confirm("sheet-no", tr!("Done"));
    (vec![list], actions)
}

fn agent_row(id: &str, i: usize, agent: &Agent, page: &mut Page) {
    let launch = agent.launch(None);
    let (command, note) = match &launch {
        Some((_, way)) if way[0] == "npx" || way[0] == "uvx" => {
            (Agent::command(way), tr!("Downloaded on start"))
        }
        // Translators: The state of an agent, which is a program
        Some((_, way)) => (Agent::command(way), tr!("Installed")),
        None => (Agent::command(&agent.ways[0]), tr!("Not installed")),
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
            val("label", tr!("Remove")),
            val("size", "sm"),
            val("variant", "ghost"),
        ];
        page.put("button", &format!("unadd-{i}"), &props);
    }
}

/// What the agent of the session may do on this computer, and what it has changed
fn access_sheet(app: &App) -> Inside {
    let Some(chat) = app.chat() else {
        return (Vec::new(), Actions::new().confirm("sheet-no", tr!("Done")));
    };
    let row = |id: &str, label: &str, note: &str, button: Option<(&str, &str)>, page: &mut Page| {
        let class = "w-full shrink-0 flex-row items-center gap-3";
        page.view(id, class, |page| {
            page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                let class = "text-sm text-fg break-words w-full";
                page.text(&format!("{id}-name"), label, class);
                if !note.is_empty() {
                    page.text(&format!("{id}-note"), note, SMALL);
                }
            });
            if let Some((button, label)) = button {
                let props = [val("label", label), val("size", "sm")];
                page.put("button", button, &props);
            }
        });
    };
    let list = Part::new("scroll-view", "access-scroll", |_, page| {
        page.scroll_fit("access", SCROLLED, "flex-col gap-3 px-dialog", |page| {
            let head = "text-xs font-semibold text-fg-muted w-full";
            page.text("access-grants", tr!("Allowed for this session"), head);
            if chat.grants.is_empty() {
                page.text(
                    "access-none",
                    tr!("The agent isn’t allowed to use other apps."),
                    NOTE,
                );
            }
            for (i, grant) in chat.grants.iter().enumerate() {
                let note = if grant.is_short {
                    tr!("Until the agent is done")
                } else {
                    ""
                };
                let (button, label) = (format!("revoke-{i}"), tr!("Don’t Allow"));
                let id = format!("access-grant-{i}");
                row(
                    &id,
                    &grant.access.label(),
                    note,
                    Some((&button, label)),
                    page,
                );
            }
            if !chat.changes.is_empty() {
                page.text("access-changes", tr!("Changes by the agent"), head);
            }
            for change in chat.changes.iter().rev() {
                let note = match (&change.deed, change.is_undone, change.can_undo) {
                    (_, true, _) => tr!("Undone").to_owned(),
                    (Deed::Setting { old, new, .. }, ..) => tr!(
                        // Translators: A setting was changed from the first value to the second
                        "{old} → {new}",
                        old = tools::value_of(old.as_deref()),
                        new = tools::value_of(new.as_deref())
                    ),
                    (.., false) => tr!("Can’t be undone").to_owned(),
                    _ => String::new(),
                };
                let button = format!("undo-{}", change.id);
                let can_undo = change.can_undo && !change.is_undone;
                let button = can_undo.then_some((&*button, tr!("Undo")));
                let id = format!("access-change-{}", change.id);
                row(&id, &change.deed.label(), &note, button, page);
            }
        });
    });
    let mut actions = Actions::new();
    if chat.has_drawings {
        actions = actions.also("sheet-clear", tr!("Clear Drawings"));
    }
    (vec![list], actions.confirm("sheet-no", tr!("Done")))
}

fn address_sheet(address: &str) -> Inside {
    let can_open = crate::is_website(address);
    let note = match can_open {
        true => tr!("This link was written by the agent. It leads to:"),
        false => {
            tr!("This link was written by the agent. It isn’t a website, so you can only copy it:")
        }
    };
    let all = Part::new("scroll-view", "address-scroll", |_, page| {
        page.scroll_fit("address", SCROLLED, "flex-col px-dialog", |page| {
            let props = [val("content", words::reveal(address)), val("class", MONO)];
            page.put("text", "address-text", &props);
        });
    });
    let actions = cancel()
        .also("sheet-copy", tr!("Copy"))
        .confirm("sheet-yes", tr!("Open"))
        .disabled_if(!can_open);
    (vec![text("sheet-note", note, NOTE), all], actions)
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
