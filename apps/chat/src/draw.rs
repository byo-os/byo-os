//! What the window looks like.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::Empty;
use byo_kit::floating::{self, Floating};
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::number;
use byo_kit::split::{self, Panes, Route};
use byo_kit::{form, formats, titles};
use byo_kit::{tr, tr_later, trc, trc_later, trn};

use crate::model::{self, Clock, Conversation, File, Line, Message};
use crate::{APP, App, Row, Sheet};

/// Narrower windows have either the list or a conversation.
pub const NARROW: f64 = 680.0;
/// Closer than this to the first message, older ones are loaded.
const NEW: &str = "sf:square.and.pencil fd:document-new";
const NEAR: f64 = 600.0;
/// So long after older ones are there, it is because of them if the conversation gets higher.
const SETTLED: Duration = Duration::from_millis(500);

type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Conversation…"), "Ctrl+N"),
            LINE,
            ("attach", tr_later!("Attach Files…"), "Ctrl+Shift+A"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("edit-last", tr_later!("Edit Last Message"), ""),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "Conversation"),
        &[
            ("pin", tr_later!("Pin"), ""),
            ("mute", tr_later!("Mute"), ""),
            ("details", tr_later!("Show Details"), "Ctrl+I"),
            LINE,
            ("next", tr_later!("Next Conversation"), "Ctrl+Alt+Down"),
            (
                "previous",
                tr_later!("Previous Conversation"),
                "Ctrl+Alt+Up",
            ),
            ("end", tr_later!("Scroll to End"), "Ctrl+Down"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[("toolbar", tr_later!("Customize Toolbar…"), "")],
    ),
];

/// What people react with most
pub const QUICK: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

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
    has_sheet: bool,
    can_go_back: Option<bool>,
    /// Props of objects that are always there, by their IDs
    kept: HashMap<&'static str, Vec<Prop>>,
    /// Someone has scrolled away from the end.
    pub is_away: bool,
    /// Where it is, as far as we were told, and how high everything in it is
    last: f64,
    height: f64,
    most: f64,
    /// We have asked for the end, so the next `!scroll` is that, and not a person.
    is_going: bool,
    wants_end: bool,
    /// A message to go to
    pub goal: Option<String>,
    /// When older messages were put above what someone reads, which has to stay where it is
    grown: Option<Instant>,
    /// How many messages were drawn, to notice new ones
    count: (usize, String),
}

impl View {
    /// Another conversation is shown.
    pub fn leave(&mut self) {
        self.goal = None;
        self.grown = None;
        self.last = 0.0;
        self.count = Default::default();
        self.follow();
    }

    /// Go to the end, and stay there.
    pub fn follow(&mut self) {
        self.is_away = false;
        self.wants_end = true;
    }

    /// Older ones are about to be drawn above the others.
    pub fn grow(&mut self) {
        self.grown = self.is_away.then(Instant::now);
    }

    /// Whether it is close to the first message that is there
    pub fn is_near_start(&self) -> bool {
        // At the end, it may not have been said yet where that is.
        let at = if self.is_away { self.last } else { self.most };
        at < NEAR
    }

    /// Change an object that is always there, if anything about it is different.
    fn keep(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.kept.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.kept.insert(id, props.to_vec());
        }
    }

    /// The conversation, or the space for it, has another size. Returns how far to scroll so that what someone reads
    /// stays where it is.
    pub fn resized(&mut self, props: &[Prop]) -> Option<f64> {
        let at = |name| number(props, name).unwrap_or(0.0);
        let height = at("content-height");
        let more = height - std::mem::replace(&mut self.height, height);
        self.most = (height - at("height")).max(0.0);
        // It gets higher several times, as texts only find out how many lines they have.
        let is_growing = self.grown.is_some_and(|time| time.elapsed() < SETTLED);
        if is_growing && more > 0.0 {
            self.last += more;
            self.is_going = true;
            return Some(more);
        }
        self.last = self.last.min(self.most);
        self.wants_end |= !self.is_away;
        None
    }

    /// Never a reason to scroll by itself, or it would go on forever.
    pub fn scrolled(&mut self, props: &[Prop]) {
        let Some(y) = number(props, "scroll-y") else {
            return;
        };
        let is_near = self.most - y < 40.0;
        let is_ours = std::mem::take(&mut self.is_going);
        // What was added below doesn't move it away, but scrolling up does.
        if is_near {
            self.is_away = false;
        } else if !is_ours {
            self.is_away |= y < self.last;
        }
        self.last = y;
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Chat")),
        val("app-id", APP),
        val("width", "960"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "400"),
    ];
    let body = byo_kit::page::window("row", "keydown, resize, dragover capture");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                let new = ["do-new-bar", NEW, tr!("New Conversation")];
                split::phone_bar_and(page, "w", tr!("Chat"), new);
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    let list = [
                        val("count", "0"),
                        val("item-height", "60"),
                        val("class", "w-full flex-1 min-h-0 px-sidebar"),
                    ];
                    page.put("list-view", "list", &list);
                });
            };
            split::split_at(page, APP, 280, Route::At("/"), side, |page| {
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
                            "w-full max-w-3xl mx-auto self-start shrink-0 flex-col px-4 pt-1";
                        page.view("items", class, |_| ());
                    });
                    let class =
                        "w-full max-w-3xl mx-auto shrink-0 flex-col gap-2 px-4 pb-safe-or-4";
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
    let has_one = app.current.is_some();
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    split::go(page, &app.route());
    let can_go_back = is_narrow && has_one;
    if app.view.can_go_back.replace(can_go_back) != Some(can_go_back) {
        split::allow_back(page, can_go_back);
    }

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
    let goal = app.view.goal.clone();
    if let Some(goal) =
        goal.filter(|g| app.open.is_loaded && app.view.talk.has(&format!("msg-{g}")))
    {
        page.message("reveal", &format!("msg-{goal}"), &[]);
        app.view.goal = None;
        app.view.wants_end = false;
        app.view.is_going = true;
    } else if std::mem::take(&mut app.view.wants_end) {
        // Nothing happens if it can be seen already. This goes by where the end is, not by how high the content is
        // said to be, which can be too much until all texts know how wide they are.
        page.message("reveal", "end", &[]);
        app.view.is_going = true;
    }
}

/// What is about one conversation
fn rest(app: &mut App, panes: Panes, page: &mut Page) {
    let bar = split::with_toggle(bar(app), panes);
    app.view.bar.update_in("toolbar", "bar-top", bar, page);
    talk(app, page);
    let top = foot(app);
    app.view.top.update("foot-top", top, page);
    let can_write = app.conversation().is_some_and(|c| !c.is_closed);
    let class = match can_write {
        true => {
            "w-full flex-col gap-1 p-2 rounded-xl border border-control-line bg-field inside-fg-on-field"
        }
        false => "hidden",
    };
    app.view
        .keep("view", "composer", &[val("class", class)], page);
    let parts = if can_write { composer(app) } else { Vec::new() };
    app.view.composer.update("composer", parts, page);
}

// -- Small things ---------------------------------------------------------------------------------

fn text(id: &'static str, content: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, content, class))
}

fn small_button(id: &str, label: &str, icon: &str, page: &mut Page) {
    let mut props = vec![
        val("label", label),
        val("size", "sm"),
        val("variant", "ghost"),
        val("class", "shrink-0"),
    ];
    props.extend((!icon.is_empty()).then(|| val("icon", icon)));
    page.put("button", id, &props);
}

/// A circle with the first letters of someone's name
fn face(id: &str, name: &str, is_group: bool, size: u32, page: &mut Page) {
    let class = format!(
        "w-[{size}px] h-[{size}px] shrink-0 rounded-full bg-control inside-fg-normal flex-row items-center justify-center overflow-clip"
    );
    page.view(id, &class, |page| {
        let letters = model::initials(name);
        if is_group || letters.is_empty() {
            let icon = match is_group {
                true => "sf:person.2.fill fd:system-users",
                false => "sf:person.fill fd:avatar-default",
            };
            let props = [val("name", icon), val("size", (size / 2).to_string())];
            page.put("icon", &format!("{id}-icon"), &props);
        } else {
            let look = if size > 32 { "text-sm" } else { "text-xs" };
            let class = format!("{look} font-semibold text-fg-muted");
            page.text(&format!("{id}-letters"), &letters, &class);
        }
    });
}

// -- The sidebar ----------------------------------------------------------------------------------

fn bar(app: &App) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str| {
        let props = [val("name", name), val("label", label), val("icon", icon)];
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let one = app.conversation();
    let mut all = Vec::new();
    if app.is_narrow() && one.is_some() {
        all.push(icon("back", "sf:chevron.left fd:go-previous", tr!("Back")));
    }
    all.push(match one {
        Some(one) => {
            let note = match (one.is_group, one.names.len()) {
                (true, count) => trn!("{count} member", "{count} members", count + 1),
                _ => String::new(),
            };
            titles::item("w", None, &one.title, &note)
        }
        None => titles::item("w", None, "", ""),
    });
    if one.is_some() {
        all.push(icon(
            "details",
            "sf:info.circle fd:dialog-information",
            tr!("Details"),
        ));
    }
    all.push(icon("new", NEW, tr!("New Conversation")));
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
            val("label", tr!("New Conversation…")),
            val("class", "phone:hidden"),
        ];
        all.push(Part::new("button", "do-new-too", |id, page| {
            page.put("button", id, &props);
        }));
    }
    if app.rows().is_empty() && app.has_service {
        let say = match app.query.trim() {
            // It is next to this, with what to do about it, if there is space for both.
            "" if app.is_narrow() => tr!("No Conversations").to_owned(),
            "" => String::new(),
            query => tr!("No results for “{text}”", text = shorten(query, 30)),
        };
        if !say.is_empty() {
            let class = "w-full text-sm text-fg-muted text-center pt-6";
            all.push(text("side-none", &say, class));
        }
    }
    all
}

fn list(app: &mut App, page: &mut Page) {
    let rows = app.rows();
    let is_current = |r: &Row| matches!(r, Row::Talk(id) if Some(id) == app.current.as_ref());
    let at = rows.iter().position(is_current);
    let at = at.map_or(String::new(), |i| i.to_string());
    let props = [val("count", rows.len().to_string()), val("selected", &*at)];
    let shared: &App = app;
    let range = shared.range.0.min(rows.len())..shared.range.1.min(rows.len());
    let items = range.map(|i| {
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-side-item gap-2.5";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| match &rows[i] {
                Row::Talk(talk) => {
                    if let Some(one) = shared.find(talk) {
                        talk_row(id, one, shared, page);
                    }
                }
                Row::Found(n) => {
                    if let Some(found) = shared.found.get(*n) {
                        found_row(id, found, &shared.clock, page);
                    }
                }
            });
        })
    });
    let items: Vec<Part> = items.collect();
    app.view.keep("list-view", "list", &props, page);
    app.view.items.update_in("list-view", "list", items, page);
    if std::mem::take(&mut app.wants_selection) {
        page.message("select", "list", &[val("selected", at)]);
    }
}

const NAME: &str = "flex-1 min-w-0 text-sm truncate";

/// A name with a time next to it, and what is below that
fn two_lines(
    id: &str,
    (name, time): (&str, &str),
    (is_new, is_selected): (bool, bool),
    page: &mut Page,
    below: impl FnOnce(&mut Page),
) {
    page.view(
        &format!("{id}-text"),
        "flex-1 min-w-0 flex-col gap-0.5",
        |page| {
            page.view(
                &format!("{id}-line"),
                "w-full flex-row items-center gap-2",
                |page| {
                    let weight = if is_new {
                        "font-semibold"
                    } else {
                        "font-medium"
                    };
                    page.text(
                        &format!("{id}-name"),
                        name,
                        &format!("{NAME} {weight} {}", lists::label(is_selected)),
                    );
                    page.text(
                        &format!("{id}-time"),
                        time,
                        &format!("text-xs shrink-0 {}", lists::detail(is_selected)),
                    );
                },
            );
            page.view(
                &format!("{id}-more"),
                "w-full flex-row items-center gap-1.5",
                below,
            );
        },
    );
}

fn talk_row(id: &str, one: &Conversation, app: &App, page: &mut Page) {
    face(&format!("{id}-face"), &one.title, one.is_group, 38, page);
    let draft = app.drafts.get(&one.id).map(|d| d.text.trim());
    let draft = draft.filter(|d| !d.is_empty() && app.current.as_ref() != Some(&one.id));
    let note = match (one.writing.is_empty(), draft) {
        (false, _) => model::writing(&one.writing),
        (_, Some(draft)) => tr!("Draft: {text}", text = shorten(draft, 80)),
        _ => one.preview(),
    };
    let time = app.clock.short(one.time);
    let is_selected = app.current.as_ref() == Some(&one.id);
    let look = (one.unread > 0, is_selected);
    two_lines(id, (&one.title, &time), look, page, |page| {
        let class = format!(
            "flex-1 min-w-0 truncate text-xs {}",
            lists::detail(is_selected)
        );
        // Without anything below it, the name is in the middle.
        if !note.is_empty() || one.is_muted || one.is_pinned || one.unread > 0 {
            page.text(&format!("{id}-note"), &note, &class);
        }
        let signs = [
            (
                one.is_muted,
                "muted",
                "sf:bell.slash.fill fd:notifications-disabled",
            ),
            (one.is_pinned, "pinned", "sf:pin.fill fd:view-pin"),
        ];
        for (_, name, icon) in signs.iter().filter(|(is_there, ..)| *is_there) {
            let props = [
                val("name", *icon),
                val("size", "12"),
                val("class", "shrink-0 opacity-60"),
            ];
            page.put("icon", &format!("{id}-{name}"), &props);
        }
        if one.unread > 0 {
            // One that is muted doesn't call for anybody.
            let (back, front) = match one.is_muted {
                true => ("bg-control", "text-fg-muted"),
                false => ("bg-accent", "text-on-accent"),
            };
            let class = format!(
                "h-[18px] min-w-[18px] px-1.5 shrink-0 rounded-full flex-row items-center justify-center {back}"
            );
            page.view(&format!("{id}-unread"), &class, |page| {
                let count = match one.unread {
                    count @ 0..100 => count.to_string(),
                    _ => "99+".into(),
                };
                let class = format!("text-xs font-semibold {front}");
                page.text(&format!("{id}-count"), &count, &class);
            });
        }
    });
}

fn found_row(id: &str, found: &Message, clock: &Clock, page: &mut Page) {
    let time = clock.short(found.time);
    two_lines(id, (&found.title, &time), (false, false), page, |page| {
        let by = if found.own { tr!("You") } else { &found.name };
        let note = format!("{by}: {}", found.text.replace('\n', " "));
        page.text(
            &format!("{id}-note"),
            &note,
            &format!("w-full truncate text-xs {}", lists::detail(false)),
        );
    });
}

// -- The conversation -----------------------------------------------------------------------------

fn talk(app: &mut App, page: &mut Page) {
    let Some(one) = app.conversation() else {
        app.view.wants_end = false;
        let parts = vec![nothing(app)];
        return app.view.talk.update("items", parts, page);
    };
    let mut parts = Vec::new();
    if app.open.is_loaded && app.open.messages.is_empty() {
        let note = match one.is_group {
            true => tr!("Messages go to everyone in this group.").to_owned(),
            false => tr!("Say hello to {person}.", person = one.title),
        };
        parts.push(middle(&Empty::new(tr!("No Messages")).note(note)));
    }
    let last_own = app.open.messages.iter().rposition(|m| m.own);
    let last_own = last_own.map(|i| &*app.open.messages[i].id);
    for line in model::arrange(
        &app.open.messages,
        app.open.first_unread.as_deref(),
        &app.clock,
    ) {
        parts.push(match line {
            Line::Day(day, before) => Part::new("text", format!("day-{before}"), |id, page| {
                page.text(
                    id,
                    &day,
                    "w-full text-center text-xs font-medium text-fg-muted pt-4 pb-2",
                );
            }),
            Line::Unread => unread(),
            Line::Message(message, is_first, is_last) => {
                let look = Look {
                    is_group: one.is_group,
                    is_first,
                    is_last,
                    is_last_own: last_own == Some(&*message.id),
                    is_goal: app.open.goal.as_ref() == Some(&message.id),
                    time: app.clock.time(message.time),
                };
                Part::new("view", format!("msg-{}", message.id), |id, page| {
                    draw_message(id, message, &look, page);
                })
            }
        });
    }
    if !one.writing.is_empty() {
        let say = model::writing(&one.writing);
        parts.push(text(
            "writing",
            &say,
            "w-full text-xs text-fg-muted pt-3 px-1",
        ));
    }
    parts.push(Part::new("view", "end", |id, page| {
        page.view(id, "w-full h-4 shrink-0", |_| ());
    }));
    let last = app
        .open
        .messages
        .last()
        .map_or(String::new(), |m| m.id.clone());
    let count = (parts.len(), last);
    if !app.view.is_away && count != app.view.count {
        app.view.wants_end = true;
    }
    app.view.count = count;
    app.view.talk.update("items", parts, page);
}

/// It is where the conversation would be, which is only as high as what is in it.
fn middle(empty: &Empty) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full flex-col items-center gap-3 pt-24";
        page.view(id, class, |page| empty.draw_inside(id, page));
    })
}

fn nothing(app: &App) -> Part {
    let icon = "sf:bubble.left.and.bubble.right fd:user-available";
    if !app.has_service {
        let note = tr!("Messages can’t be shown, as the service for them isn’t running.");
        return middle(&Empty::new(tr!("Not Available")).icon(icon).note(note));
    }
    let has_some = app.all.iter().any(|c| !c.is_empty);
    let has_people = app.all.iter().any(|c| !c.is_closed);
    middle(&match (has_some, has_people) {
        (true, _) => Empty::new(tr!("No Conversation Selected")).icon(icon),
        (_, true) => Empty::new(tr!("No Conversations"))
            .icon(icon)
            .note(tr!("Write to your people and groups."))
            .button("do-new-here", tr!("New Conversation…"), "primary")
            .button("do-add-person", tr!("Add Person…"), ""),
        _ => Empty::new(tr!("No Conversations"))
            .icon(icon)
            .note(tr!("Add a person to write to them."))
            .button("do-add-person", tr!("Add Person…"), "primary"),
    })
}

fn unread() -> Part {
    Part::new("view", "unread", |id, page| {
        page.view(id, "w-full flex-row items-center gap-3 pt-4 pb-1", |page| {
            page.view("unread-left", "flex-1 h-px bg-accent/40", |_| ());
            page.text(
                "unread-text",
                // Translators: On a line above new messages
                trc!("messages", "New"),
                "text-xs font-semibold text-accent",
            );
            page.view("unread-right", "flex-1 h-px bg-accent/40", |_| ());
        });
    })
}

struct Look {
    is_group: bool,
    is_first: bool,
    is_last: bool,
    is_last_own: bool,
    is_goal: bool,
    time: String,
}

fn draw_message(id: &str, message: &Message, look: &Look, page: &mut Page) {
    let (side, inner) = match message.own {
        true => ("justify-end", "items-end"),
        false => ("justify-start", "items-start"),
    };
    let space = if look.is_first { "pt-3" } else { "pt-0.5" };
    let key = &*message.id;
    page.view(id, &format!("w-full flex-row items-end gap-2 {side} {space}"), |page| {
        if look.is_group && !message.own {
            match look.is_last {
                true => face(&format!("face-{key}"), &message.name, false, 28, page),
                false => page.view(&format!("face-{key}"), "w-[28px] shrink-0", |_| ()),
            }
        }
        // Its menu opens anywhere on it.
        let around = [
            val("class", format!("max-w-[78%] min-w-0 flex-col gap-1 {inner}")),
            val("events", "pointerdown"),
        ];
        page.put_with("view", &format!("bub-{key}"), &around, |page| {
            if look.is_group && look.is_first && !message.own {
                let class = "text-xs font-medium text-fg-muted px-1 truncate w-full";
                page.text(&format!("name-{key}"), &message.name, class);
            }
            if message.gone {
                let class = "text-sm italic text-fg-muted px-3 py-1.5 rounded-2xl border border-line-faint";
                page.text(&format!("gone-{key}"), tr!("Message deleted"), class);
            } else {
                content(key, message, look, page);
            }
            below(key, message, look, page);
        });
    });
}

fn content(key: &str, message: &Message, look: &Look, page: &mut Page) {
    if let Some(reply) = &message.reply {
        let name = match (reply.own, reply.name.as_deref()) {
            (true, _) => tr!("You"),
            (_, Some(name)) => name,
            _ => "",
        };
        let said = reply
            .text
            .as_deref()
            .unwrap_or(tr!("Message not available"));
        let props = [
            val(
                "class",
                "max-w-full min-w-0 flex-col ps-2 border-s-2 border-line-strong",
            ),
            val("events", "click"),
            val("cursor", "pointer"),
        ];
        page.put_with("view", &format!("quo-{key}"), &props, |page| {
            if !name.is_empty() {
                let class = "text-xs font-medium text-fg-muted truncate w-full";
                page.text(&format!("quo-name-{key}"), name, class);
            }
            let class = "text-xs text-fg-muted truncate w-full";
            page.text(&format!("quo-text-{key}"), said, class);
        });
    }
    for (n, file) in message.files.iter().enumerate() {
        draw_file(&format!("{n}-{key}"), file, page);
    }
    if message.text.is_empty() {
        return;
    }
    if model::is_emoji(&message.text) {
        return page.text(&format!("text-{key}"), &message.text, "text-4xl px-1");
    }
    let (back, front) = match message.own {
        true => ("bg-accent", "text-on-accent"),
        false => ("bg-control", "text-fg"),
    };
    // The last one points to who has written it.
    let corner = match (look.is_last, message.own) {
        (false, _) => "",
        (_, true) => "rounded-ee-md",
        (_, false) => "rounded-es-md",
    };
    let goal = if look.is_goal {
        "border-2 border-warning"
    } else {
        ""
    };
    let links = model::links(&message.text);
    let mut around = vec![val(
        "class",
        format!("max-w-full min-w-0 flex-col px-3 py-1.5 rounded-2xl {corner} {back} {goal}"),
    )];
    around.extend((!links.is_empty()).then(|| val("events", "click")));
    page.put_with("view", &format!("prose-{key}"), &around, |page| {
        // Lines stay, and everything else that can't be seen is shown as such.
        let show = |c: char| {
            if c.is_control() && !matches!(c, '\n' | '\t') {
                '\u{fffd}'
            } else {
                c
            }
        };
        let content: String = message.text.chars().map(show).collect();
        let class = format!("max-w-full text-sm break-words {front}");
        let mut props = vec![val("content", content), val("class", class)];
        if !links.is_empty() {
            let spans = links
                .iter()
                .map(|(r, _)| format!("{}-{} underline", r.start, r.end));
            props.push(val("spans", spans.collect::<Vec<_>>().join(", ")));
        }
        page.put("text", &format!("text-{key}"), &props);
    });
}

/// Reactions, when it was, and how far it has got
fn below(key: &str, message: &Message, look: &Look, page: &mut Page) {
    if !message.reactions.is_empty() && !message.gone {
        page.view(
            &format!("signs-{key}"),
            "flex-row flex-wrap gap-1",
            |page| {
                for (n, reaction) in message.reactions.iter().enumerate() {
                    let count = reaction.names.len() + usize::from(reaction.own);
                    let label = match count {
                        0 | 1 => reaction.with.clone(),
                        count => format!("{} {count}", reaction.with),
                    };
                    let mut props = vec![val("label", label), val("size", "sm")];
                    props.extend(reaction.own.then(|| val("variant", "primary")));
                    page.put("button", &format!("sign-{n}-{key}"), &props);
                }
            },
        );
    }
    let has_failed = message.state == "failed";
    if !(look.is_last || look.is_last_own || has_failed || message.edited) {
        return;
    }
    let mut say = Vec::new();
    say.extend(look.is_last.then(|| look.time.clone()));
    // Translators: Shown at a message that was changed after it was sent
    say.extend((message.edited && !message.gone).then(|| tr!("Edited").to_owned()));
    if look.is_last_own || has_failed {
        say.push(model::status(message, look.is_group));
    }
    say.retain(|s| !s.is_empty());
    if say.is_empty() {
        return;
    }
    let color = if has_failed {
        "text-danger"
    } else {
        "text-fg-muted"
    };
    page.text(
        &format!("when-{key}"),
        &say.join(" · "),
        &format!("text-xs px-1 {color}"),
    );
    if has_failed && !message.reason.is_empty() {
        let class = "text-end text-xs px-1 text-fg-muted break-words";
        page.text(&format!("why-{key}"), &message.reason, class);
    }
}

/// A file, whose IDs end with its number and message
fn draw_file(key: &str, file: &File, page: &mut Page) {
    let press = |class: &str| {
        [
            val("class", class),
            val("events", "click"),
            val("cursor", "pointer"),
        ]
    };
    if let Some(path) = file.path.as_deref().filter(|_| file.is_picture()) {
        let props = press("shrink-0 rounded-2xl overflow-clip border border-line-faint");
        page.put_with("view", &format!("file-{key}"), &props, |page| {
            let props = [
                val("path", path),
                val("size", "220"),
                val("modified", file.size.to_string()),
                flag("fill"),
            ];
            page.put("thumbnail", &format!("picture-{key}"), &props);
        });
        return;
    }
    let class = "max-w-full min-w-0 flex-row items-center gap-2.5 px-3 py-2 rounded-xl bg-raised border border-line";
    page.put_with("view", &format!("file-{key}"), &press(class), |page| {
        let kind = match file.kind.is_empty() {
            true => "application/octet-stream",
            false => &file.kind,
        };
        let props = [
            val("type", kind),
            val("size", "28"),
            val("class", "shrink-0"),
        ];
        page.put("file-icon", &format!("file-icon-{key}"), &props);
        page.view(
            &format!("file-text-{key}"),
            "min-w-0 shrink flex-col",
            |page| {
                let class = "text-sm text-fg truncate max-w-[220px]";
                page.text(&format!("file-name-{key}"), &shorten(&file.name, 60), class);
                page.text(
                    &format!("file-size-{key}"),
                    &about_file(file),
                    "text-xs text-fg-muted truncate",
                );
            },
        );
        if can_save(file) {
            small_button(&format!("save-{key}"), tr!("Save"), "", page);
        }
    });
}

pub fn can_save(file: &File) -> bool {
    file.path.is_none() && file.state == "asks"
}

fn about_file(file: &File) -> String {
    let size = u64::try_from(file.size).unwrap_or(0);
    let state = match (&*file.state, file.path.is_some()) {
        ("sending", _) => tr!("Sending…"),
        (_, true) | ("asks", _) => "",
        ("active" | "waiting" | "paused", _) => {
            let share = file.share().unwrap_or(0.0) * size as f64;
            return formats::part(share as u64, size);
        }
        ("failed" | "refused" | "cancelled", _) => tr!("Not saved"),
        _ => tr!("Not on this device"),
    };
    match state {
        "" => formats::bytes(size),
        state => format!("{} · {state}", formats::bytes(size)),
    }
}

// -- Writing --------------------------------------------------------------------------------------

/// What is above the field
fn foot(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    let Some(one) = app.conversation() else {
        return all;
    };
    if app.view.is_away && one.unread > 0 {
        let label = trn!("{count} new message", "{count} new messages", one.unread);
        let props = [
            val("label", label),
            val("icon", "sf:arrow.down fd:go-down"),
            val("size", "sm"),
        ];
        all.push(Part::new("view", "news", |id, page| {
            page.view(id, "w-full flex-row justify-center pt-1", |page| {
                page.put("button", "do-end", &props);
            });
        }));
    }
    if one.is_closed {
        let say = match one.is_group {
            true => tr!("You aren’t in this group anymore.").to_owned(),
            false => tr!("You can’t write to {person} anymore.", person = one.title),
        };
        all.push(text(
            "closed",
            &say,
            "w-full text-sm text-fg-muted text-center py-2",
        ));
    }
    all
}

fn composer(app: &App) -> Vec<Part> {
    let (Some(one), Some(draft)) = (app.conversation(), app.draft()) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    let about = match (&draft.editing, &draft.reply) {
        (Some(_), _) => Some((tr!("Edit message").to_owned(), String::new())),
        (_, Some(reply)) => Some((
            tr!("Reply to {person}", person = reply.name),
            reply.text.clone(),
        )),
        _ => None,
    };
    if let Some((title, note)) = about {
        all.push(Part::new("view", "about", |id, page| {
            page.view(id, "w-full flex-row items-center gap-2 px-1", |page| {
                let class = "flex-1 min-w-0 flex-col ps-2 border-s-2 border-accent";
                page.view("about-text", class, |page| {
                    page.text(
                        "about-title",
                        &title,
                        "text-xs font-medium text-fg truncate w-full",
                    );
                    if !note.is_empty() {
                        page.text("about-note", &note, "text-xs text-fg-muted truncate w-full");
                    }
                });
                let props = [
                    val("label", tr!("Cancel")),
                    val("sign", "close"),
                    val("size", "sm"),
                ];
                page.put("button", "do-cancel", &props);
            });
        }));
    }
    if !draft.files.is_empty() {
        all.push(Part::new("view", "chips", |id, page| {
            page.view(id, "w-full flex-row flex-wrap gap-1 px-1", |page| {
                for (i, file) in draft.files.iter().enumerate() {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let props = [
                        val("label", shorten(&name, 40)),
                        val("icon", "sf:xmark fd:window-close"),
                        val("size", "sm"),
                    ];
                    page.put("button", &format!("without-{i}"), &props);
                }
            });
        }));
    }
    let field = [
        flag("multiline"),
        flag("grow"),
        flag("submit"),
        val("rows", "1"),
        val("variant", "plain"),
        // Translators: In the empty field for a message to this person or group
        val(
            "placeholder",
            tr!("Message {name}", name = shorten(&one.title, 40)),
        ),
        val("default-value", &*draft.first),
        val("events", "input"),
        val("class", "flex-1 min-w-0 max-h-48"),
    ];
    let id = format!("say-{}-{}", draft.round, one.id);
    let is_editing = draft.editing.is_some();
    let is_empty = draft.text.trim().is_empty() && draft.files.is_empty();
    // The buttons stay at the bottom if there are several lines.
    let place = "shrink-0 h-8 phone:h-[34px] flex-row items-center";
    all.push(Part::new("view", "line", move |line, page| {
        page.view(line, "w-full flex-row items-end gap-2", |page| {
            if !is_editing {
                let props = [
                    val("label", tr!("Attach Files")),
                    val("icon", "sf:paperclip fd:mail-attachment"),
                    val("variant", "bubble"),
                    val("size", "sm"),
                ];
                page.view("attach-at", place, |page| {
                    page.put("button", "do-attach", &props);
                });
            }
            page.put("text-field", &id, &field);
            let mut send = vec![
                val("label", if is_editing { tr!("Save") } else { tr!("Send") }),
                val("size", "sm"),
                val("variant", "primary"),
            ];
            flag_if(&mut send, "disabled", is_empty);
            page.view("send-at", place, |page| {
                page.put("button", "do-send", &send)
            });
        });
    }));
    all
}

fn menus(app: &App) -> Vec<Part> {
    let one = app.conversation();
    let can_write = one.is_some_and(|c| !c.is_closed);
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let is_possible = match item.name {
            "attach" => can_write,
            "edit-last" => can_write && app.last_to_edit().is_some(),
            "pin" | "mute" | "details" | "end" => one.is_some(),
            "next" | "previous" => app.all.iter().filter(|c| !c.is_empty).count() > 1,
            _ => true,
        };
        match item.name {
            "pin" => item.check(one.is_some_and(|c| c.is_pinned)),
            "mute" => item.check(one.is_some_and(|c| c.is_muted)),
            _ => {}
        }
        item.disable(!is_possible);
    })
}

/// The panel to choose a reaction, next to a message
pub fn reactions(message: &str, page: &mut Page) {
    let panel = Floating {
        title: tr!("Reactions"),
        width: 340.0,
        height: Some(340.0),
        is_transient: true,
        ..Floating::default()
    };
    let mut props = panel.props();
    props.extend([val("at", format!("bub-{message}")), val("parent", "w")]);
    page.put_with(floating::KIND, "react", &props, |page| {
        let class = format!("{} gap-2 p-2", floating::CONTENT);
        page.view("react-content", &class, |page| {
            page.view("react-quick", "w-full flex-row justify-between", |page| {
                for (i, sign) in QUICK.iter().enumerate() {
                    let props = [val("label", *sign), val("variant", "ghost")];
                    page.put("button", &format!("quick-{i}"), &props);
                }
            });
            let find = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("events", "input"),
                val("class", "w-full"),
            ];
            page.put("text-field", "react-find", &find);
            let props = [
                val("category", "emoji-smileys"),
                flag("picks"),
                val("size", "40"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put("character-view", "chars", &props);
        });
    });
}

// -- Sheets ---------------------------------------------------------------------------------------

fn sheet(app: &mut App, page: &mut Page) {
    let is_new = std::mem::take(&mut app.is_sheet_new);
    if app.view.has_sheet && (is_new || app.sheet.is_none()) {
        page.remove("app-window", "sheet");
        app.view.sheet.clear();
        app.view.has_sheet = false;
    }
    let Some(sheet) = &app.sheet else {
        return;
    };
    // Without a height, it is as high as what is in it.
    let (title, width, height, focus) = match sheet {
        Sheet::New { .. } if app.shared.is_empty() => {
            (tr!("New Conversation"), 400, Some(460), "new-find")
        }
        Sheet::New { .. } => (tr!("Send To"), 400, Some(460), "new-find"),
        Sheet::Details(_) => (tr!("Details"), 440, None, "sheet-body"),
    };
    let is_first = !app.view.has_sheet;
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
            page.put("view", "sheet-body", &byo_kit::page::sheet("keydown"));
        });
        app.view.has_sheet = true;
    }
    let parts = match sheet {
        Sheet::New { chosen, .. } => vec![new_sheet(app, title, chosen.as_deref())],
        Sheet::Details(files) => details(app, files.as_deref()),
    };
    app.view.sheet.update("sheet-body", parts, page);
    if is_first {
        page.focus(focus, "");
    }
}

fn new_sheet(app: &App, title: &str, chosen: Option<&str>) -> Part {
    let people = app.people();
    let mut all = vec![Part::new("text-field", "new-find", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    })];
    if people.is_empty() {
        let has_any = app.all.iter().any(|c| !c.is_closed);
        let empty = match has_any {
            true => Empty::line(tr!("No results")),
            false => Empty::new(tr!("No People")).note(tr!("Add a person to write to them.")),
        };
        all.push(empty.part("people-none"));
    } else {
        let at = people.iter().position(|c| Some(&*c.id) == chosen);
        let props = [
            val("count", people.len().to_string()),
            val("item-height", "48"),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
            val("tap", "open"),
            val(
                "class",
                "w-full flex-1 min-h-0 bg-field rounded-card border border-line",
            ),
        ];
        all.push(Part::new("list-view", "people", |id, page| {
            page.put_with("list-view", id, &props, |page| {
                for (i, one) in people.iter().enumerate() {
                    let id = format!("person-{i}");
                    let class = "w-full h-full flex-row items-center px-2 gap-2.5";
                    let props = [val("index", i.to_string()), val("class", class)];
                    page.put_with("list-item", &id, &props, |page| {
                        face(&format!("{id}-face"), &one.title, one.is_group, 30, page);
                        page.text(
                            &format!("{id}-name"),
                            &one.title,
                            &format!("{NAME} {}", lists::label(false)),
                        );
                    });
                }
            });
        }));
    }
    let start = if app.shared.is_empty() {
        trc!("conversation", "Start")
    } else {
        tr!("Continue")
    };
    let actions = Actions::new()
        .also("sheet-add", tr!("Add Person…"))
        .cancel("sheet-no", tr!("Cancel"))
        .confirm("sheet-yes", start)
        .disabled_if(chosen.is_none());
    Dialog::new("sheet-dialog", title, actions)
        .fills()
        .part(all)
}

fn details(app: &App, files: Option<&[Message]>) -> Vec<Part> {
    let Some(one) = app.conversation() else {
        return Vec::new();
    };
    let head = Part::new("view", "about-who", |id, page| {
        page.view(id, "w-full shrink-0 flex-col items-center gap-2", |page| {
            face("about-face", &one.title, one.is_group, 64, page);
            page.text(
                "about-name",
                &one.title,
                "text-lg font-semibold text-fg text-center max-w-full truncate",
            );
        });
    });
    let body = Part::new("scroll-view", "about-more-scroll", |_, page| {
        page.scroll_fit(
            "about-more",
            "w-full flex-1 min-h-0",
            "flex-col gap-4",
            |page| {
                form::card("about-card", "", page, |page| {
                    form::row(
                        "pin",
                        tr!("Pin"),
                        tr!("Keeps it at the top of the list"),
                        page,
                        |page| {
                            form::switch("switch-pin", one.is_pinned, page);
                        },
                    );
                    form::row(
                        "mute",
                        tr!("Mute"),
                        tr!("Turns off notifications for it"),
                        page,
                        |page| {
                            form::switch("switch-mute", one.is_muted, page);
                        },
                    );
                });
                if one.is_group {
                    form::card("members", tr!("Members"), page, |page| {
                        for (i, name) in one.names.iter().enumerate().take(200) {
                            let id = format!("member-{i}");
                            form::plain_row(&id, page, |page| {
                                face(&format!("{id}-face"), name, false, 28, page);
                                let class = "flex-1 min-w-0 text-sm skin-form-label truncate";
                                page.text(&format!("{id}-name"), name, class);
                            });
                        }
                    });
                }
                shared_files(files, page);
            },
        );
    });
    let open = if one.is_group {
        tr!("Show Group in Settings")
    } else {
        tr!("Show in Settings")
    };
    let actions = Actions::new()
        .also("sheet-devices", open)
        .confirm("sheet-no", tr!("Done"));
    let dialog = Dialog::new("sheet-dialog", tr!("Details"), actions).fills();
    vec![dialog.title_in_bar().part(vec![head, body])]
}

fn shared_files(found: Option<&[Message]>, page: &mut Page) {
    page.text(
        "files-title",
        tr!("Pictures and Files"),
        "text-sm font-semibold text-fg shrink-0",
    );
    let class = "w-full shrink-0 flex-row flex-wrap gap-2";
    let Some(found) = found else {
        return page.text("files-none", tr!("Loading…"), "text-sm text-fg-muted");
    };
    let files = found
        .iter()
        .flat_map(|m| (0..).zip(&m.files).map(move |(n, f)| (n, &*m.id, f)));
    let files: Vec<(usize, &str, &File)> = files.take(100).collect();
    if files.is_empty() {
        return page.text(
            "files-none",
            trc!("files", "None yet"),
            "text-sm text-fg-muted",
        );
    }
    page.view("files", class, |page| {
        for (n, message, file) in files {
            // The same file has another ID in the conversation.
            let id = format!("shared-{n}-{message}");
            let press = |class: &str| {
                [
                    val("class", class),
                    val("events", "click"),
                    val("cursor", "pointer"),
                ]
            };
            match file.path.as_deref().filter(|p| file.is_picture() && Path::new(p).is_absolute()) {
                Some(path) => {
                    let props = press("shrink-0 rounded-card overflow-clip border border-line-faint");
                    page.put_with("view", &id, &props, |page| {
                        let props = [
                            val("path", path),
                            val("size", "88"),
                            val("modified", file.size.to_string()),
                            flag("fill"),
                        ];
                        page.put("thumbnail", &format!("{id}-picture"), &props);
                    });
                }
                None => {
                    let class = "max-w-full flex-row items-center gap-2 px-2 py-1.5 rounded-card bg-raised border border-line-faint";
                    page.put_with("view", &id, &press(class), |page| {
                        let class = "text-xs text-fg truncate max-w-[200px]";
                        page.text(&format!("{id}-name"), &shorten(&file.name, 60), class);
                        page.text(&format!("{id}-size"), &about_file(file), "text-xs text-fg-muted");
                    });
                }
            }
        }
    });
}
