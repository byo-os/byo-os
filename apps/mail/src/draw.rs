//! What the main window looks like.

use byo::Prop;
use byo_kit::activity::Activity;
use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::Empty;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if, shorten};
use byo_kit::ranges;
use byo_kit::share;
use byo_kit::split::{self, Panes};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use super::words::{self, Line};
use super::{APP, Account, Attached, Finds, Folder, MAILS, Mail, Open, Place, Side, Step};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// There is space for folders, mails and one of them from here on.
pub const WIDE: f64 = 940.0;

/// More people than that are only counted, unless someone wants to see them.
const PEOPLE: usize = 4;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
pub const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Message"), "Ctrl+N"),
            ("sync", tr_later!("Get New Mail"), "Ctrl+Shift+N"),
            LINE,
            ("saveall", tr_later!("Save Attachments…"), "Ctrl+Shift+S"),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("addaccount", tr_later!("Add Account…"), ""),
            ("accounts", tr_later!("Accounts"), ""),
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            LINE,
            ("delete", tr_later!("Delete"), "Ctrl+Backspace"),
            ("empty", tr_later!("Empty Folder"), ""),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("server", tr_later!("Search on Server"), "Ctrl+Shift+F"),
        ],
    ),
    (
        trc_later!("menu", "Message"),
        &[
            ("edit", tr_later!("Edit Draft"), "Ctrl+E"),
            LINE,
            ("reply", tr_later!("Reply"), "Ctrl+R"),
            ("reply-all", tr_later!("Reply to All"), "Ctrl+Shift+R"),
            ("forward", trc_later!("mail", "Forward"), "Ctrl+Shift+J"),
            LINE,
            ("read", tr_later!("Read"), "Ctrl+Shift+U"),
            ("flag", tr_later!("message", "Flagged"), "Ctrl+Shift+L"),
            ("summarize", tr_later!("Summarize"), ""),
            LINE,
            // Translators: The verb: moves messages to the archive
            ("archive", tr_later!("Archive"), "Ctrl+Shift+A"),
            ("junk", tr_later!("button", "Junk"), "Ctrl+Shift+B"),
            ("notjunk", tr_later!("Not Junk"), ""),
            ("to", tr_later!("Move To"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("threads", tr_later!("Organize by Conversation"), ""),
            ("unread", tr_later!("Unread Only"), ""),
            LINE,
            ("pictures", tr_later!("Load Images"), "Ctrl+Shift+I"),
            ("plain", tr_later!("Show as Plain Text"), "Ctrl+Alt+P"),
            ("details", tr_later!("Show All Recipients"), ""),
            ("again", tr_later!("Reload Message"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

/// What the right button shows for mails
pub const FOR_MAIL: [Item; 13] = [
    ("reply", tr_later!("Reply"), ""),
    ("reply-all", tr_later!("Reply to All"), ""),
    ("forward", trc_later!("mail", "Forward"), ""),
    LINE,
    ("read", tr_later!("Read"), ""),
    ("flag", tr_later!("message", "Flagged"), ""),
    LINE,
    // Translators: The verb: moves messages to the archive
    ("archive", tr_later!("Archive"), ""),
    ("junk", tr_later!("button", "Junk"), ""),
    ("notjunk", tr_later!("Not Junk"), ""),
    ("to", tr_later!("Move To"), ""),
    ("share", share::LABEL, ""),
    ("delete", tr_later!("Delete"), ""),
];

pub const FOR_DRAFT: [Item; 3] = [
    ("edit", tr_later!("Edit"), ""),
    LINE,
    ("delete", tr_later!("Delete"), ""),
];

pub const FOR_PLACE: [Item; 2] = [
    ("sync", tr_later!("Get New Mail"), ""),
    ("empty", tr_later!("Empty Folder"), ""),
];

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    pub doing: Activity,
    /// Which of the two lists there is space for
    panes: Option<Panes>,
    sent: byo_kit::page::Sent,
    bar: Parts,
    places: Parts,
    head: Parts,
    rows: Parts,
    empty: Parts,
    paper: Parts,
    thread: Parts,
    /// The mail whose conversation is shown, as its list is another one then
    thread_of: u64,
    toast: Parts,
    titles: Parts,
    /// What is on the clipboard
    pub copied: String,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Mail")),
        val("app-id", APP),
        val("width", "1120"),
        val("height", "720"),
        val("min-width", "360"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = byo_kit::page::WINDOW;
    let body = [val("class", class), val("events", "keydown,resize")];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.view("nav-box", "w-full flex-1 min-h-0", |page| {
                    page.put_with("navigation-view", "nav", &navigation(None), |page| {
                        page.slot("sidebar", sidebar);
                        page.view("paper", "relative w-full h-full flex-col", |_| ());
                    });
                });
                page.view("toast-place", "w-full shrink-0 flex-col", |_| ());
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// The two lists
fn sidebar(page: &mut Page) {
    let places = |page: &mut Page| {
        let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
        page.put("source-list", "places", &list);
    };
    // The other one has the route.
    split::split_below_at(page, APP, 200, split::Route::Private, places, |page| {
        let class = "relative w-full h-full flex-col";
        page.view("list-box", class, |page| {
            page.view("head", HEAD, |_| ());
            let list = [
                val("count", "0"),
                val("item-height", "70"),
                val("selection", "multiple"),
                val("class", "w-full flex-1 min-h-0"),
                flag("draggable"),
                flag("refreshes"),
            ];
            page.put("list-view", "rows", &list);
            let class = "absolute start-0 end-0 top-24 px-6 flex-col items-center";
            let over = [val("class", class), val("pointer-events", "none")];
            page.put("view", "empty", &over);
        });
    });
}

/// What is above the list if there is space for the folders next to it
const HEAD: &str = "w-full h-11 px-3 shrink-0 flex-row items-center gap-2";

fn head_class(mail: &Mail) -> &'static str {
    match (
        mail.is_stepping(),
        mail.is_narrow() || about_search(mail).is_some(),
    ) {
        (false, _) => HEAD,
        (true, true) => split::ABOVE_LIST,
        // The toolbar has the title.
        (true, false) => "hidden",
    }
}

/// The folders and the list of messages are pages of their own if they aren't next to each other. The toolbar has the
/// title of the one that is there, and the button to go back to the folders.
fn lists(mail: &Mail) -> [Prop; 5] {
    [
        val("toolbar", "bar-top"),
        val("inside", "sidebar"),
        val("title", title_of_place(mail)),
        val("sidebar-title", tr!("Folders")),
        val("can-go-back", mail.is_stepping().to_string()),
    ]
}

/// What a swipe does with the messages in the list. All of it is in their menu, too.
fn swipe(mail: &Mail) -> Prop {
    let delete = format!("delete={},sf:trash fd:user-trash,danger", tr!("Delete"));
    let has_archive = !mail.has_drafts() && !matches!(mail.role(), "archive" | "trash" | "junk");
    let archive = match has_archive {
        // Translators: The verb: moves messages to the archive
        true => format!("\narchive={},sf:archivebox fd:mail-archive", tr!("Archive")),
        false => String::new(),
    };
    val("swipe", format!("{delete}{archive}"))
}

fn navigation(mail: Option<&Mail>) -> [Prop; 7] {
    let shows_mail = mail.is_some_and(|m| m.step == Step::Mail);
    let is_stepping = mail.is_some_and(Mail::is_stepping);
    [
        val("route", mail.map_or_else(|| "/".into(), Mail::route)),
        val("toolbar", "bar-top"),
        val("class", "w-full h-full"),
        val("showing", if shows_mail { "content" } else { "sidebar" }),
        val(
            "name",
            format!("{APP}/{}", if is_stepping { "list" } else { "lists" }),
        ),
        val("sidebar-width", if is_stepping { "310" } else { "520" }),
        val("min-sidebar-width", if is_stepping { "220" } else { "420" }),
    ]
}

impl Drawn {
    pub fn update(&mut self, mail: &Mail, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(mail)), page);
        let panes = match mail.is_stepping() {
            true => Panes::of(mail.step == Step::Places, mail.step != Step::Places),
            false => Panes::Both,
        };
        if self.panes != Some(panes) {
            self.panes = Some(panes);
            split::show_below(page, panes);
        }
        self.sent
            .patch("navigation-view", "split", &lists(mail), page);

        let bar = split::with_toggle(toolbar(mail), panes);
        self.bar.update_in("toolbar", "bar-top", bar, page);
        self.place_list(mail, page);
        self.sent
            .patch("view", "head", &[val("class", head_class(mail))], page);
        self.head.update("head", head(mail), page);
        self.mail_list(mail, page);
        self.empty.update("empty", nothing(mail), page);
        self.paper.update("paper", paper(mail), page);
        self.conversation(mail, page);
        self.toast.update("toast-place", toast(mail), page);
        self.titles.update_in("menu", "bar", titles(mail), page);
        let open = mail.open.as_ref().filter(|o| !o.message_id.is_empty());
        let doing = open.map(|o| {
            vec![
                val("type", super::MESSAGE),
                val("state", &*o.message_id),
                val("title", &*o.subject),
            ]
        });
        self.doing.show("w", doing.unwrap_or_default(), page);
    }

    fn place_list(&mut self, mail: &Mail, page: &mut Page) {
        let sides = mail.sides();
        let here = Side::Place(mail.place.clone());
        let at = sides.iter().position(|s| *s == here);
        let at = at.map_or(String::new(), |i| i.to_string());
        self.sent
            .patch("source-list", "places", &list(sides.len(), at), page);
        let range = mail.side_range;
        let range = range.0.min(sides.len())..range.1.min(sides.len());
        let items = range.map(|i| side(mail, i, &sides[i])).collect();
        self.places.update_in("source-list", "places", items, page);
    }

    fn mail_list(&mut self, mail: &Mail, page: &mut Page) {
        let count = mail.ids.len();
        let selected = ranges::show(&mail.at());
        let mut props = list(count, selected).to_vec();
        props.push(swipe(mail));
        self.sent.patch("list-view", "rows", &props, page);
        let range = mail.range.0.min(count)..mail.range.1.min(count);
        let items = range.map(|i| row(mail, i)).collect();
        self.rows.update_in("list-view", "rows", items, page);
    }

    /// The others that belong to the mail that is open, in a list that is made with it
    fn conversation(&mut self, mail: &Mail, page: &mut Page) {
        let number = if has_thread(mail) { 1 } else { 0 };
        if self.thread_of != number {
            self.thread.clear();
            self.thread_of = number;
        }
        if number == 0 {
            return;
        }
        let open = mail.open.as_ref().map(|o| &o.id);
        let items = mail.thread.iter().enumerate();
        let items = items.map(|(i, id)| said(mail, i, mail.line(id), Some(id) == open));
        self.thread
            .update_in("list-view", "thread", items.collect(), page);
    }
}

fn list(count: usize, selected: String) -> [Prop; 2] {
    [val("count", count.to_string()), val("selected", selected)]
}

pub fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

pub fn text(id: &str, content: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, content, class))
}

fn small_button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let props = [
        val("label", label),
        val("variant", variant),
        val("size", "sm"),
    ];
    page.put("button", id, &props);
}

fn button(name: &str, label: &str, variant: &str) -> Part {
    Part::new("button", format!("do-{name}"), |id, page| {
        small_button(id, label, variant, page);
    })
}

// -- The toolbar ----------------------------------------------------------------

fn toolbar(mail: &Mail) -> Vec<Part> {
    let tool = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(mail, name));
        props
    };
    let button = |name: &str, icon: &str, label: &str| {
        let props = tool(name, icon, label);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    // What belongs together shares a bubble.
    let group = |name: &str, label: &str, buttons: [(&str, &str, &str); 3]| {
        Part::new("button-group", format!("group-{name}"), |id, page| {
            let props = [val("name", name), val("label", label), flag("separators")];
            page.put_with("button-group", id, &props, |page| {
                for (name, icon, label) in buttons {
                    page.put("button", &format!("do-{name}"), &tool(name, icon, label));
                }
            });
        })
    };
    let search = Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            val("name", "search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            search_field(mail, "w-40 shrink-0 grow").draw(page);
        });
    });
    let space = |id: &str| {
        Part::new("toolbar-space", id, |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        })
    };
    let junk = match mail.role() == "junk" {
        true => (
            "notjunk",
            "sf:tray.and.arrow.down fd:mail-mark-notjunk",
            tr!("Not Junk"),
        ),
        false => (
            "junk",
            "sf:xmark.bin fd:mail-mark-junk",
            trc!("button", "Junk"),
        ),
    };
    let away = [
        // Translators: The verb: moves messages to the archive
        ("archive", "sf:archivebox fd:mail-archive", tr!("Archive")),
        ("delete", "sf:trash fd:edit-delete", tr!("Delete")),
        junk,
    ];
    let answers = [
        (
            "reply",
            "sf:arrowshape.turn.up.left fd:mail-reply-sender",
            tr!("Reply"),
        ),
        (
            "reply-all",
            "sf:arrowshape.turn.up.left.2 fd:mail-reply-all",
            tr!("Reply to All"),
        ),
        (
            "forward",
            "sf:arrowshape.turn.up.right fd:mail-forward",
            trc!("mail", "Forward"),
        ),
    ];
    let new = button(
        "new",
        "sf:square.and.pencil fd:mail-message-new",
        tr!("New Message"),
    );
    // Translators: The verb: mark a message with a flag
    let flag_it = button("flag", "sf:flag fd:mail-flag", tr!("Flag"));
    let share = share::button("do-share", can(mail, "share"));
    if mail.is_narrow() {
        // Only what is about the page that is there, and what matters most first, as the rest goes into the menu
        if mail.step != Step::Mail {
            return vec![space("space-start"), new];
        }
        let [archive, delete, junk] = away.map(|(name, icon, label)| button(name, icon, label));
        let [reply, all, forward] = answers.map(|(name, icon, label)| button(name, icon, label));
        return vec![
            space("space-start"),
            archive,
            delete,
            reply,
            all,
            forward,
            flag_it,
            junk,
            share,
        ];
    }
    vec![
        new,
        space("space-start"),
        group("answers", tr!("Reply and Forward"), answers),
        group("away", tr!("Archive and Delete"), away),
        flag_it,
        share,
        space("space-end"),
        search,
    ]
}

fn search_field(mail: &Mail, class: &str) -> Part {
    Part::new("text-field", format!("find-{}", mail.finder), |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", class),
        ];
        page.put("text-field", id, &props);
    })
}

// -- The lists ------------------------------------------------------------------

fn folder_icon(role: &str) -> &'static str {
    match role {
        "inbox" => "sf:tray fd:mail-inbox",
        "drafts" => "sf:doc fd:mail-drafts",
        "sent" => "sf:paperplane fd:mail-sent",
        "archive" => "sf:archivebox fd:mail-archive",
        "junk" => "sf:xmark.bin fd:mail-mark-junk",
        "trash" => "sf:trash fd:user-trash",
        "all" => "sf:tray.full fd:mail-folder-all",
        _ => "sf:folder fd:folder",
    }
}

/// What a place is called, its icon, a number, and how far it is to the right
fn about(mail: &Mail, place: &Place) -> (String, &'static str, usize, usize) {
    match place {
        Place::Inbox => {
            let label = if mail.accounts.len() > 1 {
                tr!("All Inboxes")
            } else {
                tr!("Inbox")
            };
            let inboxes = mail.folders.iter().filter(|f| f.role == "inbox");
            let unread = inboxes.map(|f| f.unread).sum();
            (label.to_owned(), "sf:tray.2 fd:mail-inbox", unread, 0)
        }
        Place::Flagged => (tr!("Flagged").to_owned(), "sf:flag fd:mail-flag", 0, 0),
        Place::Drafts => {
            let count = mail.drafts.len() - mail.outbox().count();
            (tr!("Drafts").to_owned(), "sf:doc fd:mail-drafts", count, 0)
        }
        Place::Outbox => {
            let count = mail.outbox().count();
            (
                tr!("Outbox").to_owned(),
                "sf:paperplane fd:mail-outbox",
                count,
                0,
            )
        }
        Place::Folder(id) => {
            let Some(folder) = mail.folder(id) else {
                return (String::new(), folder_icon(""), 0, 0);
            };
            // In these, it isn't news that something is unread.
            let is_quiet = matches!(&*folder.role, "trash" | "sent" | "drafts" | "all");
            let unread = if is_quiet { 0 } else { folder.unread };
            (
                folder.label.clone(),
                folder_icon(&folder.role),
                unread,
                folder.depth.min(6),
            )
        }
    }
}

/// What is wrong with an account, and what a button does about it
fn trouble(account: &Account) -> Option<(&'static str, &'static str)> {
    Some(match &*account.state {
        // Translators: These follow the name of an account: “Work: offline”.
        "offline" => (tr!("offline"), tr!("Try Again")),
        "login" | "password" => (tr!("sign-in required"), tr!("Password…")),
        "certificate" => (tr!("not secure"), tr!("Review…")),
        // Translators: Follows the name of an account whose passwords are locked: “Work: locked”
        "locked" => (tr!("locked"), tr!("Unlock")),
        _ => return None,
    })
}

/// The account that a mail is of
fn account_of<'a>(mail: &'a Mail, id: &str) -> Option<&'a Account> {
    mail.account(id.split_once('-')?.0)
}

fn account_row(mail: &Mail, id: String, i: usize, account: &str) -> Part {
    let account = mail.account(account);
    let label = account.map_or("", |a| &*a.label);
    let trouble = account.and_then(|a| Some((&*a.id, trouble(a)?)));
    let label = match trouble {
        Some((_, (what, _))) => format!("{label}: {what}"),
        None => label.to_owned(),
    };
    Part::new("source-item", id, |id, page| {
        let props = [
            val("index", i.to_string()),
            val("label", &*label),
            flag("heading"),
            flag("collapsible"),
        ];
        page.put_with("source-item", id, &props, |page| {
            if let Some((account, (_, todo))) = trouble {
                page.slot("end", |page| {
                    page.view(&format!("{id}-end"), "ms-auto shrink-0", |page| {
                        small_button(&format!("do-fix-{account}"), todo, "default", page);
                    });
                });
            }
        });
    })
}

fn side(mail: &Mail, i: usize, side: &Side) -> Part {
    let id = format!("place-{i}");
    let place = match side {
        Side::Place(place) => place,
        Side::Heading(account) => return account_row(mail, id, i, account),
    };
    let (label, name, count, depth) = about(mail, place);
    let is_shelf = mail.is_shelf(place);
    Part::new("source-item", id, |id, page| {
        let mut props = vec![
            val("index", i.to_string()),
            val("label", &*label),
            val("icon", name),
            val("level", depth.to_string()),
        ];
        if count > 0 {
            props.push(val("count", count.to_string()));
        }
        flag_if(&mut props, "highlighted", mail.over == Some(i));
        page.put_with("source-item", id, &props, |page| {
            let over = [
                val("class", "absolute inset-0"),
                val("events", "dragover,pointerdown"),
            ];
            page.put("view", &format!("{id}-in"), &over);
            if is_shelf {
                page.slot("label", |page| {
                    let class = "text-sm text-fg-muted truncate flex-1 min-w-0 \
                                 pointer-events-none";
                    page.text(&format!("{id}-label"), &label, class);
                });
            }
        });
    })
}

/// What the list of messages is called
fn title_of_place(mail: &Mail) -> String {
    match (mail.text.is_empty(), mail.finds) {
        (true, _) => about(mail, &mail.place).0,
        (false, Finds::Server) => tr!("Results on server").to_owned(),
        (false, _) => tr!("Results").to_owned(),
    }
}

/// Where else to look for messages, or that it goes on
fn about_search(mail: &Mail) -> Option<Part> {
    match mail.finds {
        Finds::Asking => Some(text(
            "head-busy",
            tr!("Searching…"),
            "text-xs text-fg-muted shrink-0",
        )),
        Finds::Here if can(mail, "server") => {
            Some(button("server", tr!("Search on Server"), "default"))
        }
        _ if mail.only_unread && !mail.has_drafts() => {
            Some(button("unread", tr!("Show All"), "default"))
        }
        _ => None,
    }
}

fn head(mail: &Mail) -> Vec<Part> {
    let mut all = Vec::new();
    if mail.is_stepping() {
        if mail.is_narrow() {
            all.push(split::search_row_beside(search_field(mail, "w-full")));
        }
        all.extend(about_search(mail));
        return all;
    }
    let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
    all.push(text("head-name", &title_of_place(mail), class));
    all.push(about_search(mail).unwrap_or_else(|| {
        let count = mail.ids.len().to_string();
        let class = "text-xs text-fg-muted shrink-0 tabular-nums";
        text("head-count", &count, class)
    }));
    all
}

/// Why the list is empty
fn nothing(mail: &Mail) -> Vec<Part> {
    let say = match () {
        () if !mail.ids.is_empty() => return Vec::new(),
        () if mail.service.is_none() => {
            tr!("The mail service isn’t running, or Mail isn’t allowed to use it.")
        }
        () if mail.accounts.is_empty() => tr!("No Accounts"),
        () if !mail.is_loaded => return Vec::new(),
        () if mail.finds == Finds::Asking => return Vec::new(),
        () if !mail.text.is_empty() => tr!("No Results"),
        () if mail.only_unread => tr!("No Unread Messages"),
        () => tr!("No Messages"),
    };
    let mut all = vec![text("empty-text", say, "text-sm text-fg-muted text-center")];
    if mail.service.is_some() && mail.accounts.is_empty() {
        all.push(Part::new("view", "empty-row", |id, page| {
            // The view around it lets clicks through, for the list below.
            let props = [val("class", "pt-3"), val("pointer-events", "auto")];
            page.put_with("view", id, &props, |page| {
                small_button("do-addaccount", tr!("Add Account…"), "primary", page);
            });
        }));
    }
    all
}

/// What a line says at its start: who it is from, or whom it is for
fn who<'a>(mail: &Mail, line: &'a Line) -> std::borrow::Cow<'a, str> {
    let is_own = mail.has_drafts() || matches!(&*line.role, "sent" | "drafts");
    match is_own {
        true if line.to.is_empty() => tr!("No recipients").into(),
        true => tr!("To: {people}", people = line.to).into(),
        false if line.from.is_empty() => (&*line.address).into(),
        false => (&*line.from).into(),
    }
}

fn row(mail: &Mail, i: usize) -> Part {
    let line = mail.line(&mail.ids[i]);
    let is_unread = mail.is_unread(i);
    let count = mail.counts.get(i).copied().unwrap_or(1);
    Part::new("list-item", format!("row-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("class", "w-full h-full")];
        if !mail.has_drafts() {
            // Translators: What a message becomes by swiping it, as “Mark as Read” and “Mark as Unread”
            let read = match is_unread {
                true => format!(
                    "read={},sf:envelope.open fd:mail-read",
                    trc!("button", "Read")
                ),
                false => format!(
                    "read={},sf:envelope.badge fd:mail-unread",
                    trc!("button", "Unread")
                ),
            };
            props.push(val("swipe-start", read));
        }
        page.put_with("list-item", id, &props, |page| {
            let class = "w-full h-full flex-row gap-1.5 pe-2 py-1.5";
            let inside = [val("class", class), val("events", "pointerdown")];
            page.put_with("view", &format!("{id}-in"), &inside, |page| {
                let class = "w-3.5 h-5 shrink-0 flex-row items-center justify-end";
                page.view(&format!("{id}-signs"), class, |page| {
                    if is_unread {
                        let class = "w-2 h-2 rounded-full bg-accent";
                        page.view(&format!("{id}-unread"), class, |_| ());
                    }
                });
                if let Some(line) = line {
                    let class = "flex-1 min-w-0 flex-col";
                    page.view(&format!("{id}-text"), class, |page| {
                        row_text(mail, id, line, is_unread, count, page);
                    });
                }
            });
        });
    })
}

fn row_text(mail: &Mail, id: &str, line: &Line, is_unread: bool, count: usize, page: &mut Page) {
    let across = "w-full h-5 flex-row items-center gap-1.5";
    let weight = if is_unread { "font-semibold" } else { "" };
    page.view(&format!("{id}-top"), across, |page| {
        let class = format!("text-sm {weight} text-fg truncate flex-1 min-w-0");
        page.text(&format!("{id}-who"), &who(mail, line), &class);
        if count > 1 {
            let class =
                "text-xs text-fg-muted shrink-0 px-1.5 rounded-full bg-control tabular-nums";
            page.text(&format!("{id}-count"), &count.to_string(), class);
        }
        let date = words::short_date(line.date, &mail.now);
        let class = "text-xs text-fg-muted shrink-0 whitespace-nowrap";
        page.text(&format!("{id}-date"), &date, class);
    });
    page.view(&format!("{id}-middle"), across, |page| {
        let subject = if line.subject.is_empty() {
            tr!("No subject")
        } else {
            &line.subject
        };
        let class = format!("text-sm {weight} text-fg truncate flex-1 min-w-0");
        page.text(&format!("{id}-subject"), subject, &class);
        let signs = [
            (
                line.is_answered,
                "answered",
                "sf:arrowshape.turn.up.left.fill fd:mail-replied",
            ),
            (
                line.is_forwarded,
                "forwarded",
                "sf:arrowshape.turn.up.right.fill fd:mail-forwarded",
            ),
            (line.has_files, "files", "sf:paperclip fd:mail-attachment"),
            (line.is_flagged, "flagged", "sf:flag.fill fd:mail-flagged"),
        ];
        for (_, name, sign) in signs.iter().filter(|(is_there, ..)| *is_there) {
            icon(&format!("{id}-{name}"), sign, "12", "shrink-0", page);
        }
    });
    let (say, color) = match &*line.state {
        "failed" => (&*line.error, "text-danger"),
        "waiting" if !line.error.is_empty() => (&*line.error, "text-warning"),
        "waiting" => (tr!("Waiting to send"), "text-fg-muted"),
        "sending" | "sent" => (tr!("Sending…"), "text-fg-muted"),
        _ => (&*line.snippet, "text-fg-muted"),
    };
    // What was found can be anywhere.
    let is_mixed = mail.place == Place::Flagged || !mail.text.is_empty();
    let folder = mail.folder(&line.folder).filter(|_| is_mixed);
    let say = match folder {
        Some(folder) => format!("{} · {say}", folder.label),
        None => say.to_owned(),
    };
    let class = format!("text-xs {color} truncate w-full");
    page.text(&format!("{id}-snippet"), &say, &class);
}

// -- A mail ---------------------------------------------------------------------

fn has_thread(mail: &Mail) -> bool {
    mail.open.is_some() && mail.thread.len() > 1
}

fn paper(mail: &Mail) -> Vec<Part> {
    if mail.chosen.len() > 1 {
        return vec![several(mail)];
    }
    let Some(open) = &mail.open else {
        let say = match (mail.has_drafts(), mail.chosen.len()) {
            (true, 1) => return vec![draft(mail)],
            _ => tr!("No Message Selected"),
        };
        return vec![Empty::new(say).part("nobody")];
    };
    let mut all = Vec::new();
    if has_thread(mail) {
        all.push(thread(mail));
    }
    if !open.error.is_empty() {
        all.push(middle("broken", |page| {
            let class = "text-sm text-fg-muted text-center max-w-[360px]";
            page.text("broken-text", &open.error, class);
            // The button at the left does the same, and has the other ID.
            match account_of(mail, &open.id).and_then(|a| Some((a, trouble(a)?))) {
                Some((account, (_, todo))) => {
                    let id = format!("do-here-fix-{}", account.id);
                    small_button(&id, todo, "primary", page);
                }
                None => small_button("do-again", tr!("Try Again"), "default", page),
            }
        }));
        return all;
    }
    if !open.is_there {
        all.push(middle("loading", |page| {
            page.text("loading-text", tr!("Loading…"), "text-sm text-fg-muted");
        }));
        return all;
    }
    all.push(top(mail, open));
    all.extend(warnings(open));
    if open.files.iter().any(|f| !f.is_inline) {
        all.push(files(open));
    }
    let may_ask = mail.settings.get("pictures") != "never";
    if may_ask && open.blocked > 0 && shows_page(mail, open) {
        all.push(blocked(open));
    }
    all.push(body(mail, open));
    all
}

fn middle(id: &str, inside: impl FnOnce(&mut Page)) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full flex-1 min-h-0 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, inside);
    })
}

fn several(mail: &Mail) -> Part {
    middle("several", |page| {
        let say = trn!("{count} message", "{count} messages", mail.chosen.len());
        page.text("several-text", &say, "text-lg text-fg");
        let class = "flex-row flex-wrap justify-center gap-2";
        page.view("several-row", class, |page| {
            let read = if mail.is_read() {
                tr!("Mark as Unread")
            } else {
                tr!("Mark as Read")
            };
            let all = [
                // Translators: The verb: moves messages to the archive
                ("archive", tr!("Archive")),
                ("read", read),
                ("flag", tr!("Flag")),
                ("junk", trc!("button", "Junk")),
                ("delete", tr!("Delete")),
            ];
            for (name, label) in all.iter().filter(|(name, _)| can(mail, name)) {
                small_button(&format!("do-several-{name}"), label, "default", page);
            }
        });
    })
}

fn draft(mail: &Mail) -> Part {
    let line = mail.chosen.first().and_then(|id| mail.line(id));
    middle("draft", |page| {
        let Some(line) = line else { return };
        let subject = if line.subject.is_empty() {
            tr!("No subject")
        } else {
            &line.subject
        };
        page.text(
            "draft-subject",
            &cut(subject, 200),
            "text-lg text-fg text-center",
        );
        let (say, button) = match &*line.state {
            "draft" => (who(mail, line).into_owned(), Some(tr!("Edit"))),
            "failed" => (
                tr!("This message couldn’t be sent. {error}", error = line.error),
                Some(tr!("Edit")),
            ),
            "waiting" => (
                tr!("Waiting to send. {error}", error = line.error),
                Some(tr!("Cancel and Edit")),
            ),
            _ => (tr!("Sending…").to_owned(), None),
        };
        page.text(
            "draft-text",
            &cut(&say, 600),
            "text-sm text-fg-muted text-center max-w-[420px]",
        );
        if let Some(label) = button {
            small_button("do-edit", label, "primary", page);
        }
    })
}

fn thread(mail: &Mail) -> Part {
    let open = mail.open.as_ref().map(|o| &o.id);
    let at = mail.thread.iter().position(|id| Some(id) == open);
    let count = mail.thread.len();
    // The last ones are the newest. More than that can be scrolled.
    let (row, around) = match byo_kit::device::is_phone("w") {
        true => (44, 24),
        false => (28, 12),
    };
    let height = count.min(4) * row + around;
    Part::new("view", "thread-box", |id, page| {
        page.view(id, "w-full shrink-0 border-b border-line-faint", |page| {
            let props = [
                val("count", count.to_string()),
                val("item-height", row.to_string()),
                // The box is as high as that.
                flag("exact"),
                val("selected", at.map_or(String::new(), |i| i.to_string())),
                val("class", "w-full"),
                val("height", height.to_string()),
            ];
            page.put("list-view", "thread", &props);
        });
    })
}

/// One of a conversation
fn said(mail: &Mail, i: usize, line: Option<&Line>, is_open: bool) -> Part {
    Part::new("list-item", format!("said-{i}"), |id, page| {
        let class = "w-full h-full flex-row items-center gap-2 px-2";
        let props = [val("index", i.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let Some(line) = line else { return };
            let is_bold = line.is_unread || is_open;
            let weight = if is_bold { "font-semibold" } else { "" };
            let class = format!("w-32 shrink-0 text-xs {weight} text-fg truncate");
            page.text(&format!("{id}-who"), &who(mail, line), &class);
            let class = "flex-1 min-w-0 text-xs text-fg-muted truncate";
            page.text(&format!("{id}-snippet"), &line.snippet, class);
            let date = words::short_date(line.date, &mail.now);
            let class = "text-xs text-fg-muted shrink-0 whitespace-nowrap";
            page.text(&format!("{id}-date"), &date, class);
        });
    })
}

/// Names of people as others have written them, and how many are left out
fn people(all: &[String], shows_all: bool) -> String {
    if shows_all || all.len() <= PEOPLE {
        return cut(&formats::list(all), 4000);
    }
    cut(&formats::names(all, PEOPLE), 600)
}

fn top(mail: &Mail, open: &Open) -> Part {
    Part::new("view", format!("top-{}", open.number), |id, page| {
        let class = "w-full shrink-0 flex-col gap-0.5 px-5 pt-4 pb-3 border-b border-line-faint";
        page.view(id, class, |page| {
            let subject = if open.subject.is_empty() {
                tr!("No subject")
            } else {
                &open.subject
            };
            let class = "text-lg font-semibold text-fg w-full pb-1";
            page.text(&format!("{id}-subject"), &cut(subject, 300), class);
            page.view(
                &format!("{id}-row"),
                "w-full flex-row items-center gap-2",
                |page| {
                    // The address is always there, as anyone can choose any name.
                    let name = Some(&*open.name).filter(|n| !n.is_empty() && *n != open.address);
                    if let Some(name) = name {
                        let class = "text-sm font-semibold text-fg truncate shrink min-w-0";
                        page.text(&format!("{id}-name"), &cut(name, 120), class);
                    }
                    let address = if open.address.is_empty() {
                        &open.from
                    } else {
                        &open.address
                    };
                    let class = "text-sm text-fg-muted truncate flex-1 min-w-[40%]";
                    page.text(&format!("{id}-address"), &shorten(address, 200), class);
                },
            );
            let date = words::long_date(open.date, mail.now.time_zone());
            page.text(&format!("{id}-date"), &date, "text-xs text-fg-muted w-full");
            let shown = [("to", &open.to), ("cc", &open.cc)];
            for (name, all) in shown.iter().filter(|(_, all)| !all.is_empty()) {
                let people = people(all, open.has_details);
                let say = match *name {
                    "to" => tr!("To: {people}", people),
                    _ => tr!("Cc: {people}", people),
                };
                let class = if open.has_details { "" } else { "truncate" };
                let class = format!("text-xs text-fg-muted w-full {class}");
                page.text(&format!("{id}-{name}"), &say, &class);
            }
            let is_long = |all: &[String]| all.len() > PEOPLE || people(all, false).len() > 80;
            if is_long(&open.to) || is_long(&open.cc) {
                let label = if open.has_details {
                    tr!("Show Less")
                } else {
                    tr!("Show All")
                };
                page.view(&format!("{id}-more"), "flex-row pt-1", |page| {
                    small_button("do-details", label, "default", page);
                });
            }
        });
    })
}

/// Something to know about the mail, below its header
fn banner(id: &str, sign: &str, say: &str, more: impl FnOnce(&mut Page)) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full px-5 py-2 shrink-0 flex-row items-center gap-3 bg-raised \
                     border-b border-line-faint";
        page.view(id, class, |page| {
            icon(&format!("{id}-sign"), sign, "16", "shrink-0", page);
            page.text(&format!("{id}-text"), say, "text-sm text-fg flex-1 min-w-0");
            more(page);
        });
    })
}

fn warnings(open: &Open) -> Vec<Part> {
    let sign = "sf:exclamationmark.triangle fd:dialog-warning";
    let warning = |name: &String| {
        let say = match &**name {
            "other-address" => tr!(
                "The sender’s name looks like an email address, but this message was sent from {address}.",
                address = shorten(&open.address, 100)
            ),
            "odd-domain" => tr!(
                "The address {address} contains look-alike characters. The sender may not be who you think.",
                address = shorten(&open.address, 100)
            ),
            "other-reply" => tr!("Replies go to a different domain than the sender’s.").to_owned(),
            _ => return None,
        };
        Some(banner(&format!("warning-{name}"), sign, &say, |_| ()))
    };
    let mut all: Vec<_> = open.warnings.iter().filter_map(warning).collect();
    if open.is_encrypted {
        let say = tr!("This message is encrypted and can’t be displayed.");
        all.push(banner(
            "warning-encrypted",
            "sf:lock fd:mail-encrypted",
            say,
            |_| (),
        ));
    }
    all
}

fn blocked(open: &Open) -> Part {
    let say = trn!(
        "{count} remote image wasn’t loaded. Loading it can tell the sender that you read this message.",
        "{count} remote images weren’t loaded. Loading them can tell the sender that you read this message.",
        open.blocked
    );
    banner("blocked", "sf:eye.slash fd:view-hidden", &say, |page| {
        small_button("do-pictures", tr!("Load Images"), "default", page);
    })
}

fn files(open: &Open) -> Part {
    let shown = open.files.iter().enumerate().filter(|(_, f)| !f.is_inline);
    let shown: Vec<_> = shown.collect();
    let id = format!("files-{}", open.number);
    Part::new("scroll-view", format!("{id}-scroll"), |_, page| {
        let class = "w-full max-h-40 shrink-0 border-b border-line-faint";
        page.scroll(&id, class, "flex-row flex-wrap gap-2 px-5 py-2.5", |page| {
            for (i, file) in &shown {
                chip(&format!("file-{i}"), *i, file, page);
            }
            if shown.len() > 1 {
                small_button("do-saveall", tr!("Save All…"), "ghost", page);
            }
        });
    })
}

fn chip(id: &str, i: usize, file: &Attached, page: &mut Page) {
    let class = "max-w-full flex-row items-center gap-2 px-2 py-1.5 rounded-card bg-raised \
                 border border-line-faint";
    page.view(id, class, |page| {
        let kind = byo_kit::types::by_name(&file.name).unwrap_or("application/octet-stream");
        let props = [
            val("type", kind),
            val("size", "20"),
            val("class", "shrink-0"),
        ];
        page.put("file-icon", &format!("{id}-icon"), &props);
        page.view(&format!("{id}-text"), "min-w-0 shrink flex-col", |page| {
            let class = "text-xs text-fg truncate max-w-[220px]";
            page.text(&format!("{id}-name"), &shorten(&file.name, 60), class);
            let size = formats::bytes(file.size);
            let say = match file.is_risky {
                // Translators: {size} is the size of an attached file, such as “2 MB”.
                true => tr!("{size}, can run as a program", size),
                false => size,
            };
            page.text(
                &format!("{id}-size"),
                &say,
                "text-xs text-fg-muted whitespace-nowrap",
            );
        });
        if !file.is_risky {
            small_button(&format!("do-open-{i}"), tr!("Open"), "default", page);
        }
        small_button(&format!("do-save-{i}"), tr!("Save…"), "default", page);
    });
}

fn shows_page(mail: &Mail, open: &Open) -> bool {
    mail.has_engine && !open.is_plain && open.html.is_some()
}

fn body(mail: &Mail, open: &Open) -> Part {
    if let Some(html) = open.html.as_ref().filter(|_| shows_page(mail, open)) {
        return Part::new("web-view", format!("page-{}", open.number), |id, page| {
            let mut props = vec![
                flag("untrusted"),
                val("html", &**html),
                val("window", "w"),
                val("events", "state,link,blocked,key"),
                // Pages are made for a white background, unless they say something else.
                val(
                    "class",
                    "w-full flex-1 min-h-0 bg-white rounded-b-concentric overflow-clip",
                ),
            ];
            flag_if(&mut props, "remote-content", open.shows_pictures);
            page.put("web-view", id, &props);
        });
    }
    Part::new(
        "text-field",
        format!("plain-{}", open.number),
        |id, page| {
            let props = [
                flag("multiline"),
                flag("rich"),
                flag("read-only"),
                val("variant", "plain"),
                val("spelling", "off"),
                val("value", &*open.text),
                val("spans", words::show_links(&open.links)),
                val("events", "selection"),
                val("class", "w-full flex-1 min-h-0 px-1"),
            ];
            page.put("text-field", id, &props);
        },
    )
}

fn toast(mail: &Mail) -> Vec<Part> {
    let Some(toast) = &mail.toast else {
        return Vec::new();
    };
    let label = if toast.draft.is_some() {
        tr!("Undo Send")
    } else {
        tr!("Undo")
    };
    vec![Part::new("view", "toast", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-3 px-4 py-2 pb-safe-or-2 bg-raised \
                     border-t border-line-faint";
        page.view(id, class, |page| {
            page.text(
                "toast-text",
                &cut(&toast.text, 200),
                "text-sm text-fg truncate flex-1 min-w-0",
            );
            small_button("do-undo", label, "default", page);
        });
    })]
}

// -- Menus ----------------------------------------------------------------------

/// Whether something can be done now
pub fn can(mail: &Mail, name: &str) -> bool {
    let is_there = mail.service.is_some();
    let has_account = is_there && !mail.accounts.is_empty();
    let is_open = mail.open.as_ref().is_some_and(|o| o.is_there);
    let is_draft = mail.has_drafts() && !mail.chosen.is_empty();
    let has_mails = !mail.has_drafts() && !mail.meant().is_empty();
    let has_page =
        is_open && mail.has_engine && mail.open.as_ref().is_some_and(|o| o.html.is_some());
    match name.split_once('-').map_or(name, |(first, _)| first) {
        "new" | "sync" => has_account,
        "reply" | "forward" => is_open && mail.chosen.len() <= 1,
        "summarize" => {
            let has_text = |o: &super::Open| o.is_there && !o.text.trim().is_empty();
            mail.writing.is_some()
                && mail.chosen.len() <= 1
                && mail.open.as_ref().is_some_and(has_text)
        }
        "edit" => is_draft,
        "delete" => is_draft || has_mails,
        "archive" => has_mails && mail.role() != "archive",
        "junk" => has_mails && mail.role() != "junk",
        "notjunk" => has_mails && mail.role() == "junk",
        "read" | "flag" => has_mails,
        "to" => has_mails && mail.targets().len() > 1,
        "saveall" => is_open && mail.open.as_ref().is_some_and(|o| !o.files.is_empty()),
        "empty" => {
            let is_full = |id: &String| mail.folder(id).is_some_and(|f| f.total > 0);
            let is_that = matches!(&mail.place, Place::Folder(id) if is_full(id));
            is_that && matches!(mail.role(), "trash" | "junk")
        }
        "server" => {
            has_account && !mail.has_drafts() && !mail.text.is_empty() && mail.finds == Finds::Here
        }
        "pictures" => {
            let open = mail.open.as_ref();
            let is_never = mail.settings.get("pictures") == "never";
            has_page && !is_never && open.is_some_and(|o| o.blocked > 0 && !o.is_plain)
        }
        "plain" => has_page,
        "details" | "share" => is_open,
        "again" => mail.open.is_some(),
        "undo" | "addaccount" => is_there,
        "accounts" | "account" => has_account,
        "threads" | "unread" => !mail.has_drafts(),
        _ => true,
    }
}

/// For items that are on or off
fn mark(mail: &Mail, name: &str) -> Option<bool> {
    let open = mail.open.as_ref();
    Some(match name {
        "threads" => mail.is_threaded,
        "unread" => mail.only_unread,
        "read" => mail.is_read(),
        "flag" => mail.is_all(|l| l.is_flagged),
        "plain" => open.is_some_and(|o| o.is_plain),
        "details" => open.is_some_and(|o| o.has_details),
        _ => return None,
    })
}

/// `start` is in all IDs, as the same can be in several menus.
fn items(mail: &Mail, start: &str, title: &str, items: &[Item], page: &mut Page) {
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        if let Some(is_on) = mark(mail, item.name) {
            item.check(is_on);
        }
        let is_possible = can(mail, item.name);
        item.disable(!is_possible);
        match item.name {
            // Translators: To send a message on to someone else
            "forward" => item.label = trc!("mail", "Forward"),
            "to" if is_possible => {
                let label = |f: &Folder| format!("{}{}", "    ".repeat(f.depth.min(6)), f.label);
                let targets = mail.targets().into_iter().enumerate();
                let targets =
                    targets.map(|(i, f)| (format!("{start}-to-{i}"), vec![val("label", label(f))]));
                item.inside = targets.collect();
            }
            "accounts" => {
                let all = mail.accounts.iter().enumerate();
                let all = all.map(|(i, a)| {
                    let label = val("label", format!("{}…", a.label));
                    (format!("{start}-account-{i}"), vec![label])
                });
                item.inside = all.collect();
            }
            _ => {}
        }
    });
}

fn titles(mail: &Mail) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    items(mail, "menu", title, all, page);
                },
            );
        })
    });
    menus.collect()
}

/// A menu where the pointer is
pub fn popup(mail: &Mail, all: &[Item], event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("popup", event, page, |page| {
        items(mail, "pop", "popup", all, page);
    });
}

/// What is at the pointer while someone drags mails
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let badge = byo_kit::drags::Badge {
        types: MAILS,
        actions: "move",
        icon: "sf:envelope fd:mail-message",
        title,
        // Only our own folders take them, and what is selected goes there.
        more: vec![val("hold", "none")],
    };
    badge.draw(id, seat, page);
}

// -- Questions ------------------------------------------------------------------

/// How wide the one about a link is
pub const SHEET: u32 = 460;

pub fn link_sheet(url: &str, height: u32, page: &mut Page) {
    sheet_window("sheet", tr_now!(LINK), (SHEET, height), page, |page| {
        link(url, page)
    });
    page.focus("sheet-body", "");
}

/// `title` asks whether to do it, and says what would be deleted.
pub fn forever(title: &str, page: &mut Page) {
    Alert::new(title)
        .text(tr!(
            "This deletes mail from this computer and from the server. You can’t undo this action."
        ))
        .danger("yes", tr!("Delete"))
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("forever", page);
}

pub fn sheet_window(
    id: &str,
    title: &str,
    (width, height): (u32, u32),
    page: &mut Page,
    inside: impl FnOnce(&mut Page),
) {
    let window = [
        val("title", title),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", width.to_string()),
        val("height", height.to_string()),
    ];
    let body = byo_kit::page::sheet("keydown");
    page.put_with("app-window", id, &window, |page| {
        page.put_with("view", &format!("{id}-body"), &body, inside);
    });
}

const LINK: &str = tr_later!("Open this link?");

/// Where a link really goes. The host is what matters, and so it is there on its own.
pub fn link(url: &str, page: &mut Page) {
    let actions = Actions::new()
        .also("sheet-copy", tr!("Copy"))
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-yes", tr!("Open"));
    let dialog = Dialog::new("sheet-dialog", tr_now!(LINK), actions).fills();
    dialog.draw(page, |page| link_words(url, page));
}

fn link_words(url: &str, page: &mut Page) {
    let host = words::host(url);
    page.text(
        "sheet-host",
        &shorten(host, 120),
        "text-sm font-semibold text-fg w-full shrink-0",
    );
    let note = match () {
        () if host.split('.').any(|part| part.starts_with("xn--")) || !host.is_ascii() => {
            Some(tr!(
                "This address contains unusual characters. It may imitate a website that you know."
            ))
        }
        () if url.starts_with("http://") => Some(tr!(
            "This website isn’t encrypted. Others on the network can read what you enter."
        )),
        () => None,
    };
    if let Some(note) = note {
        page.text("sheet-note", note, "text-sm text-warning w-full shrink-0");
    }
    // All of it can be read, however long it is.
    let props = [
        flag("multiline"),
        flag("grow"),
        val("rows", "1"),
        flag("read-only"),
        val("spelling", "off"),
        val("value", url),
        val("class", "w-full shrink-0 max-h-40"),
        val("text-class", "text-xs"),
    ];
    page.put("text-field", "sheet-url", &props);
}
