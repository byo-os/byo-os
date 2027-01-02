//! What people have decided about apps, which the orchestrator keeps. See `PERMISSIONS.md` there.
//!
//! Everything that is a switch here is enforced. What a sandbox can't hold on this computer isn't one.

use std::time::{SystemTime, UNIX_EPOCH};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::formats;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now, trn};

use crate::parts::{
    app_icon, button, card, card_with_note, link, plain_row, row_with_icon, switch,
};

pub const NAME: &str = "privacy";
/// The page with the apps that have a sandbox
pub const SANDBOXES: &str = "sandboxes";

/// For permissions without an icon of their own
const HAND: &str = "sf:hand.raised.fill fd:preferences-system-privacy";

pub const OBSERVED: [&str; 3] = ["permission", "permission-choice", "app-sandbox"];

const SESSION: &str = "orchestrator:session";

/// A change that only counts once an app has ended
struct Change {
    /// The ID of its switch
    id: String,
    is_allowed: bool,
    /// The number of the `?decide`
    seq: u64,
    /// The orchestrator says that the app still runs.
    is_running: bool,
}

#[derive(Default)]
pub struct Privacy {
    tree: ObjectTree,
    change: Option<Change>,
    next: u64,
}

fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

/// When something was used, from a number of seconds since 1970
fn ago(at: i64, now: i64) -> String {
    match (now - at).max(0) / 60 {
        0 => tr!("Used just now").to_owned(),
        n @ ..60 => trn!("Used {count} minute ago", "Used {count} minutes ago", n),
        n @ ..1440 => trn!("Used {count} hour ago", "Used {count} hours ago", n / 60),
        n => trn!("Used {count} day ago", "Used {count} days ago", n / 1440),
    }
}

/// What the orchestrator calls the permissions. It has no translations itself, so whoever adds one there has to add it here.
const NAMES: [&str; 17] = [
    tr_later!("Screen recording"),
    // Translators: The name of a permission for apps, in a list and as a heading
    tr_later!("Control other apps"),
    // Translators: The name of a permission for apps, in a list and as a heading
    tr_later!("Scanning codes"),
    tr_later!("Contacts"),
    tr_later!("Mail"),
    tr_later!("Messages"),
    tr_later!("Reminders"),
    tr_later!("Calendars"),
    tr_later!("Writing Tools"),
    tr_later!("Passwords"),
    tr_later!("Notifications"),
    tr_later!("Global keyboard shortcuts"),
    tr_later!("Clipboard"),
    tr_later!("Nearby networks and devices"),
    // Translators: The name of a permission for apps, in a list and as a heading
    tr_later!("When widgets are visible"),
    tr_later!("All files"),
    tr_later!("Internet and local network"),
];

/// What it says about them, as `byo-permissions` does when it asks
const NOTES: [&str; 17] = [
    tr_later!("It can see everything on your screen, including other apps."),
    tr_later!("It can type and click in other apps as if it were you."),
    tr_later!(
        "It can turn on the camera to read QR codes. It gets the text of the codes, but no pictures."
    ),
    tr_later!("It can read and change everyone in your address books."),
    tr_later!("It can read all of your mail and send mail in your name."),
    tr_later!("It can read all of your messages and send messages in your name."),
    tr_later!("It can read and change all of your reminders."),
    tr_later!("It can read and change all of your events."),
    tr_later!(
        "It can have text rewritten, translated and summarized by the provider you’ve chosen in Settings."
    ),
    tr_later!("It can read all of your passwords while they’re unlocked."),
    tr_later!("It can show notifications while you use other apps."),
    tr_later!("It can respond to certain keys while you use other apps."),
    tr_later!("It can read what you’ve copied, even if you don’t paste it."),
    tr_later!("It can see their names, which can reveal your location."),
    tr_later!(
        "Its widgets can update as soon as you see them. It gets to know when you look at them."
    ),
    tr_later!("It can read and change everything in your home folder and on other disks."),
    tr_later!("It can send any data it has access to over the network."),
];

/// Something that the orchestrator says, in the language of whoever reads it
fn known(text: &str) -> &str {
    let known = NAMES.iter().chain(&NOTES).find(|k| **k == text);
    known.map_or(text, |k| tr_now!(k))
}

fn label_of(permission: &Object) -> &str {
    known(text(permission, "label"))
}

/// The notes say what an app can do that has asked: "It can read …". Here they are below a heading.
fn what_it_does(note: &str) -> String {
    let said = known(note);
    if said != note {
        // Other languages don't all begin a sentence like that, so all of it stays.
        return said.to_owned();
    }
    let note = note.strip_suffix('.').unwrap_or(note);
    let what = note.strip_prefix("It can ").unwrap_or(note);
    let what = what.replacen("It gets ", "get ", 1);
    let mut letters = what.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// The app that something is about. It is called like its `application` object, if it has one.
fn app_of(object: &Object) -> &str {
    let app = text(object, "app");
    app.strip_prefix("app-").unwrap_or(app)
}

/// What a permission is called in what was decided
fn name_of(permission: &Object) -> &str {
    let id = local(permission);
    id.strip_prefix("permission-").unwrap_or(id)
}

/// That of the app that something is about, if it isn't clear already
fn icon_of(object: &Object, has_icon: bool) -> String {
    match has_icon {
        true => app_icon(app_of(object)),
        false => String::new(),
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |s| s.as_secs() as i64)
}

/// What a sandbox doesn't hold, in words
fn describe_lacks(lacks: &str) -> String {
    let words = lacks.split(' ').filter_map(|l| match l {
        // Translators: These are in “This computer can’t restrict access to …”.
        "files" => Some(tr!("files")),
        "network" => Some(tr!("networks")),
        "programs" => Some(tr!("other programs")),
        _ => None,
    });
    formats::list(&words.collect::<Vec<_>>())
}

impl Privacy {
    /// One of [`OBSERVED`] has changed, or an `application`.
    pub fn update(&mut self, command: Command) {
        self.tree.apply(&[command], str::to_owned, |_, _| ());
    }

    /// Whether there is a page for a permission. Those about sandboxes don't matter if no app has one.
    pub fn has(&self, name: &str) -> bool {
        self.permission(name).is_some_and(|p| {
            !is(p, "sandbox") || self.choices().iter().any(|c| text(c, "permission") == name)
        })
    }

    pub fn has_sandboxes(&self) -> bool {
        !self.tree.objects_of_type(OBSERVED[2]).is_empty()
    }

    /// The names of all permissions that have a page
    pub fn names(&self) -> Vec<&str> {
        let all = self.permissions().into_iter().map(name_of);
        all.filter(|name| self.has(name)).collect()
    }

    /// What a permission is called for people
    pub fn label(&self, name: &str) -> &str {
        self.permission(name).map_or("", label_of)
    }

    fn permissions(&self) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(OBSERVED[0]);
        all.sort_by(|a, b| byo_kit::find::compare_names(label_of(a), label_of(b)));
        all
    }

    /// What was decided, or was only used, without what has no effect
    fn choices(&self) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(OBSERVED[1]);
        all.retain(|c| self.is_enforced(c));
        all.sort_by_cached_key(|c| (self.name(text(c, "app")).to_lowercase(), c.id.clone()));
        all
    }

    fn permission(&self, name: &str) -> Option<&Object> {
        let mut all = self.tree.objects_of_type(OBSERVED[0]).into_iter();
        all.find(|p| name_of(p) == name)
    }

    fn sandbox(&self, app: &str) -> Option<&Object> {
        let mut all = self.tree.objects_of_type(OBSERVED[2]).into_iter();
        all.find(|s| text(s, "app") == app)
    }

    /// Whether it makes a difference. What is about a sandbox doesn't if there is none, or if it doesn't
    /// hold that here.
    fn is_enforced(&self, choice: &Object) -> bool {
        let name = text(choice, "permission");
        let Some(permission) = self.permission(name) else {
            return false;
        };
        if !is(permission, "sandbox") {
            return true;
        }
        self.sandbox(text(choice, "app")).is_some_and(|s| {
            text(s, "wanted") != "false"
                && matches!(text(s, "state"), "on" | "partly")
                && !text(s, "lacks").split(' ').any(|l| l == name)
        })
    }

    /// Whether an app may do it, or can at least ask each time
    fn is_allowed(&self, choice: &Object) -> bool {
        let permission = self.permission(text(choice, "permission"));
        let is_once = permission.is_some_and(|p| is(p, "once"));
        let allowed = text(choice, "allowed");
        allowed == "true" || (is_once && allowed == "ask")
    }

    /// What an app is called, or its file if it isn't installed
    pub fn name(&self, app: &str) -> String {
        let short = app.strip_prefix("app-").unwrap_or(app);
        let id = format!("apps:{short}");
        let named = self.tree.get(&id).map(|a| text(a, "name"));
        cut(named.filter(|n| !n.is_empty()).unwrap_or(short), 60)
    }

    /// All permissions, each of which leads to a page with its apps
    pub fn draw(&self, page: &mut Page) {
        let names = self.names();
        if names.is_empty() {
            return;
        }
        let choices = self.choices();
        let note = tr!("Apps ask for these when they need them for the first time.");
        card_with_note("permissions", tr!("Permissions"), note, page, |page| {
            for name in names {
                let Some(permission) = self.permission(name) else {
                    continue;
                };
                let its = choices.iter().filter(|c| text(c, "permission") == name);
                let having = its.filter(|c| self.is_allowed(c)).count();
                let having = match having {
                    0 => tr!("None").to_owned(),
                    n => trn!("{count} app", "{count} apps", n),
                };
                let icon = Some(text(permission, "icon")).filter(|i| !i.is_empty());
                let id = format!("permission-{name}");
                let label = label_of(permission);
                link(&id, icon.unwrap_or(HAND), label, &having, page);
            }
        });
    }

    /// Who may do one thing. Only a page about more than that needs a title.
    pub fn draw_one(&self, name: &str, has_title: bool, page: &mut Page) {
        let Some(permission) = self.permission(name) else {
            return;
        };
        let id = local(permission);
        let title = if has_title { label_of(permission) } else { "" };
        let what = what_it_does(text(permission, "note"));
        let mut its = self.choices();
        its.retain(|c| text(c, "permission") == name);
        card_with_note(id, title, &what, page, |page| {
            if its.is_empty() {
                plain_row(&format!("{id}-none-row"), page, |page| {
                    let none = tr!("No apps have requested this");
                    page.text(&format!("{id}-none"), none, "text-sm text-fg-muted");
                });
            }
            for choice in its {
                let app = self.name(text(choice, "app"));
                self.draw_choice(choice, &app, true, page);
            }
        });
    }

    /// All apps that there is something about, by the names of their `application` objects
    pub fn apps(&self) -> Vec<&str> {
        let choices = self.choices().into_iter();
        let all = choices.chain(self.tree.objects_of_type(OBSERVED[2]));
        let mut all: Vec<_> = all.map(app_of).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The program of an app, if there is something about it
    pub fn program(&self, app: &str) -> &str {
        let kinds = OBSERVED[1..].iter();
        let mut all = kinds.flat_map(|kind| self.tree.objects_of_type(kind));
        let found = all.find(|o| app_of(o) == app);
        found.map_or("", |o| text(o, "program"))
    }

    /// What a single app may do
    pub fn draw_app(&self, app: &str, page: &mut Page) {
        let mut its = self.choices();
        its.retain(|c| app_of(c) == app);
        let mut sandboxes = self.tree.objects_of_type(OBSERVED[2]);
        sandboxes.retain(|s| app_of(s) == app);
        if its.is_empty() && sandboxes.is_empty() {
            return;
        }
        card(&format!("of-{app}"), tr!("Permissions"), page, |page| {
            for choice in its {
                let label = self.label(text(choice, "permission"));
                self.draw_choice(choice, label, false, page);
            }
            for sandbox in sandboxes {
                self.draw_sandbox(sandbox, tr!("Sandbox"), false, page);
            }
        });
    }

    /// All apps that have a sandbox
    pub fn draw_sandboxes(&self, page: &mut Page) {
        let mut all = self.tree.objects_of_type(OBSERVED[2]);
        if all.is_empty() {
            return;
        }
        all.sort_by_cached_key(|s| self.name(text(s, "app")).to_lowercase());
        let note = tr!(
            "Apps in a sandbox can only access their own files, and nothing else unless you allow it."
        );
        card_with_note("sandboxes", "", note, page, |page| {
            for sandbox in all {
                self.draw_sandbox(sandbox, &self.name(text(sandbox, "app")), true, page);
            }
        });
    }

    fn draw_choice(&self, choice: &Object, label: &str, has_icon: bool, page: &mut Page) {
        let id = local(choice);
        let permission = self.permission(text(choice, "permission"));
        let is_once = permission.is_some_and(|p| is(p, "once"));
        let allowed = text(choice, "allowed");
        let is_on = self.is_allowed(choice);
        let mut notes = Vec::new();
        match allowed {
            "ask" if is_once => notes.push(tr!("Asks each time the app opens").to_owned()),
            "ask" => notes.push(tr!("Asks next time").to_owned()),
            _ => {}
        }
        if let Some(used) = text(choice, "used").parse::<i64>().ok().filter(|u| *u > 0) {
            notes.push(ago(used, now()));
        }
        let may_ask = allowed == "false" && !is_once && !is(choice, "ours");
        let is_outside = permission.is_some_and(|p| is(p, "sandbox"));
        let icon = icon_of(choice, has_icon);
        row_with_icon(id, &icon, label, &notes.join(" · "), page, |page| {
            if may_ask && !is_outside {
                button(&format!("ask-{id}"), tr!("Ask Again"), "ghost", page);
            }
            switch(id, is_on, page);
        });
        self.draw_change(id, page);
    }

    fn draw_sandbox(&self, sandbox: &Object, label: &str, has_icon: bool, page: &mut Page) {
        let id = local(sandbox);
        let is_wanted = text(sandbox, "wanted") != "false";
        let lacks = describe_lacks(text(sandbox, "lacks"));
        let note = match text(sandbox, "state") {
            _ if !is_wanted => tr!("Can access everything that you can").to_owned(),
            "on" => tr!("Running in a sandbox").to_owned(),
            "partly" =>
            // Translators: {things} is such as “files and networks”.
            {
                tr!(
                    "This computer can’t restrict access to {things}",
                    things = lacks
                )
            }
            "none" => {
                tr!("This computer doesn’t support sandboxes, so the app can access everything")
                    .to_owned()
            }
            _ => tr!("Takes effect the next time the app opens").to_owned(),
        };
        let icon = icon_of(sandbox, has_icon);
        row_with_icon(id, &icon, label, &note, page, |page| {
            switch(id, is_wanted, page)
        });
        self.draw_change(id, page);
    }

    /// The question whether to end an app, below what someone has changed
    fn draw_change(&self, id: &str, page: &mut Page) {
        let change = self.change.as_ref();
        if !change.is_some_and(|c| c.id == id && c.is_running) {
            return;
        }
        let class = "w-full flex flex-row items-center gap-2";
        plain_row("privacy-end-row", page, |page| {
            page.view("privacy-end", class, |page| {
                let text = tr!("Quit the app to apply this change.");
                page.text("privacy-end-t", text, "flex-1 text-sm text-warning");
                button("privacy-quit", tr!("Quit App"), "danger", page);
                button("privacy-cancel", tr!("Cancel"), "default", page);
            })
        });
    }

    /// The object with this local ID
    fn object(&self, id: &str) -> Option<&Object> {
        let mut kinds = OBSERVED[1..].iter();
        kinds.find_map(|kind| {
            let mut all = self.tree.objects_of_type(kind).into_iter();
            all.find(|o| local(o) == id)
        })
    }

    /// Returns whether it was about this page.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        match (kind, id) {
            ("press", "privacy-cancel") => self.change = None,
            ("press", "privacy-quit") => {
                if let Some(change) = self.change.take() {
                    self.decide(&change.id, Some(change.is_allowed), true, out);
                }
            }
            ("press", id) if let Some(id) = id.strip_prefix("ask-choice-") => {
                self.decide(&format!("choice-{id}"), None, false, out);
            }
            ("change", id) if id.starts_with("choice-") || id.starts_with("sandbox-") => {
                let is_allowed = get(props, "checked") == Some("true");
                self.decide(id, Some(is_allowed), false, out);
            }
            _ => return false,
        }
        true
    }

    /// Tell the orchestrator, which changes the object if it does it.
    fn decide(&mut self, id: &str, allowed: Option<bool>, ends: bool, out: &SharedOut) {
        let Some(object) = self.object(id) else {
            return;
        };
        let permission = match text(object, "permission") {
            "" => "sandbox",
            name => name,
        };
        let answer = match allowed {
            Some(true) => "allow",
            Some(false) => "deny",
            None => "ask",
        };
        let mut props = vec![
            val("app", text(object, "app")),
            val("permission", permission),
            val("answer", answer),
        ];
        props.extend(ends.then(|| flag("end")));
        let seq = self.next;
        self.next += 1;
        out.batch(|em| em.request("decide", seq, SESSION, props.as_slice()));
        self.change = allowed.map(|is_allowed| Change {
            id: id.to_owned(),
            is_allowed,
            seq,
            is_running: false,
        });
    }

    /// The orchestrator has done it, or not.
    pub fn answer(&mut self, seq: u64, props: &[Prop]) {
        let Some(change) = self.change.as_mut().filter(|c| c.seq == seq) else {
            return;
        };
        match get(props, "error") {
            Some("running") => change.is_running = true,
            _ => self.change = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever adds a permission there has to add its texts here.
    #[test]
    fn all_permissions_have_words() {
        let rules = include_str!("../../../system/orchestrator/src/firewall.toml");
        let permissions = rules.split("\n[permission.").skip(1);
        let mut count = 0;
        for permission in permissions {
            let text = |key: &str| {
                let value = permission.lines().find_map(|l| l.strip_prefix(key));
                value.and_then(|v| v.strip_suffix('"')).unwrap()
            };
            let (label, note) = (text("label = \""), text("note = \""));
            assert!(NAMES.contains(&label), "{label}");
            assert!(NOTES.contains(&note), "{note}");
            count += 1;
        }
        assert_eq!((count, count), (NAMES.len(), NOTES.len()));
    }

    #[test]
    fn times() {
        for (seconds, expected) in [
            (-5, "Used just now"),
            (59, "Used just now"),
            (60, "Used 1 minute ago"),
            (59 * 60, "Used 59 minutes ago"),
            (3600, "Used 1 hour ago"),
            (47 * 3600, "Used 1 day ago"),
            (72 * 3600, "Used 3 days ago"),
        ] {
            assert_eq!(ago(1_000_000, 1_000_000 + seconds), expected);
        }
    }
}
