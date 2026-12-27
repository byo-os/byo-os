//! What people have decided about apps, which the orchestrator keeps. See `PERMISSIONS.md` there.
//!
//! Everything that is a switch here is enforced. What a sandbox can't hold on this computer isn't one.

use std::time::{SystemTime, UNIX_EPOCH};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::get;

use crate::parts::{
    app_icon, button, card, card_with_note, icon, label, plain_row, row_with_icon, switch,
};

pub const NAME: &str = "privacy";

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
    is_by_app: bool,
    change: Option<Change>,
    next: u64,
}

fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

/// When something was used, from a number of seconds since 1970
fn ago(at: i64, now: i64) -> String {
    let some = |n: i64, one: &str, several: &str| match n {
        1 => format!("Used {one} ago"),
        n => format!("Used {n} {several} ago"),
    };
    match (now - at).max(0) / 60 {
        0 => "Used just now".to_owned(),
        n @ ..60 => some(n, "1 minute", "minutes"),
        n @ ..1440 => some(n / 60, "1 hour", "hours"),
        n => some(n / 1440, "1 day", "days"),
    }
}

/// The notes say what an app can do that has asked: "It can read …". Here they are below a heading.
fn what_it_does(note: &str) -> String {
    let note = note.strip_suffix('.').unwrap_or(note);
    let what = note.strip_prefix("It can ").unwrap_or(note);
    let what = what.replacen("It gets ", "get ", 1);
    let mut letters = what.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// That of the app that something is about, if it isn't clear already
fn icon_of(object: &Object, has_icon: bool) -> String {
    let app = text(object, "app");
    match has_icon {
        true => app_icon(app.strip_prefix("app-").unwrap_or(app)),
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
        "files" => Some("files"),
        "network" => Some("networks"),
        "programs" => Some("other programs"),
        _ => None,
    });
    words.collect::<Vec<_>>().join(", ")
}

impl Privacy {
    /// One of [`OBSERVED`] has changed, or an `application`.
    pub fn update(&mut self, command: Command) {
        self.tree.apply(&[command], str::to_owned, |_, _| ());
    }

    /// Whether anyone keeps it
    pub fn is_there(&self) -> bool {
        !self.tree.objects_of_type(OBSERVED[0]).is_empty()
    }

    fn permissions(&self) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(OBSERVED[0]);
        all.sort_by_key(|p| text(p, "label").to_lowercase());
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
        all.find(|p| local(p).strip_prefix("permission-") == Some(name))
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

    /// What an app is called, or its file if it isn't installed
    fn name(&self, app: &str) -> String {
        let short = app.strip_prefix("app-").unwrap_or(app);
        let id = format!("apps:{short}");
        let named = self.tree.get(&id).map(|a| text(a, "name"));
        cut(named.filter(|n| !n.is_empty()).unwrap_or(short), 60)
    }

    pub fn draw(&self, page: &mut Page) {
        let props = [
            val("options", "permission=By permission\napp=By app"),
            val("value", if self.is_by_app { "app" } else { "permission" }),
            val("size", "sm"),
            val("events", "change"),
            val("class", "self-center mb-2"),
        ];
        page.put("segmented", "privacy-by", &props);
        let choices = self.choices();
        match self.is_by_app {
            true => self.draw_apps(&choices, page),
            false => self.draw_permissions(&choices, page),
        }
    }

    fn draw_permissions(&self, choices: &[&Object], page: &mut Page) {
        for permission in self.permissions() {
            self.draw_permission(permission, choices, false, page);
        }
        self.draw_sandboxes(page);
        self.draw_others(choices, page);
    }

    /// Only who may do one thing, for the page that is about it
    pub fn draw_one(&self, name: &str, page: &mut Page) {
        if let Some(permission) = self.permission(name) {
            self.draw_permission(permission, &self.choices(), true, page);
        }
    }

    fn draw_permission(
        &self,
        permission: &Object,
        choices: &[&Object],
        is_alone: bool,
        page: &mut Page,
    ) {
        let id = local(permission);
        let name = id.strip_prefix("permission-").unwrap_or(id);
        let its = choices.iter().filter(|c| text(c, "permission") == name);
        let its: Vec<_> = its.collect();
        // There is nothing to say about sandboxes if no app has one.
        if its.is_empty() && is(permission, "sandbox") {
            return;
        }
        // Those that nobody has asked for are together at the end.
        if its.is_empty() && !is_alone {
            return;
        }
        let what = what_it_does(text(permission, "note"));
        card_with_note(id, text(permission, "label"), &what, page, |page| {
            if its.is_empty() {
                plain_row(&format!("{id}-none-row"), page, |page| {
                    let none = "No apps have requested this";
                    page.text(&format!("{id}-none"), none, "text-sm text-fg-muted");
                });
            }
            for choice in its {
                let app = self.name(text(choice, "app"));
                self.draw_choice(choice, &app, true, page);
            }
        });
    }

    /// What apps could ask for, but none has yet
    fn draw_others(&self, choices: &[&Object], page: &mut Page) {
        let mut others = self.permissions();
        others.retain(|p| {
            let name = local(p).strip_prefix("permission-").unwrap_or_default();
            !is(p, "sandbox") && !choices.iter().any(|c| text(c, "permission") == name)
        });
        if others.is_empty() {
            return;
        }
        let note = "Apps ask for these when they need them for the first time.";
        card_with_note("others", "Not requested yet", note, page, |page| {
            for permission in others {
                let what = what_it_does(text(permission, "note"));
                let id = format!("other-{}", local(permission));
                plain_row(&id, page, |page| {
                    label(&id, text(permission, "label"), &what, page);
                });
            }
        });
    }

    /// Whether there is something about an app, whose name is that of its `application` object
    pub fn knows(&self, app: &str) -> bool {
        let is_it = |o: &&Object| text(o, "app").strip_prefix("app-") == Some(app);
        self.choices().iter().any(is_it) || self.tree.objects_of_type(OBSERVED[2]).iter().any(is_it)
    }

    /// Show everything app by app. Returns the ID of the card for one of them.
    pub fn show_app(&mut self, app: &str) -> String {
        self.is_by_app = true;
        format!("of-app-{app}")
    }

    fn draw_apps(&self, choices: &[&Object], page: &mut Page) {
        let of = |object: &&Object| text(object, "app").to_owned();
        let sandboxes = self.tree.objects_of_type(OBSERVED[2]);
        let mut apps: Vec<_> = choices.iter().chain(&sandboxes).map(of).collect();
        apps.sort_by_cached_key(|app| (self.name(app).to_lowercase(), app.clone()));
        apps.dedup();
        if apps.is_empty() {
            let none = "No apps have requested permissions yet";
            return page.text("privacy-none", none, "text-sm text-fg-muted");
        }
        for app in &apps {
            let its = choices.iter().filter(|c| text(c, "app") == app.as_str());
            let its: Vec<_> = its.collect();
            let program = its.first().copied().copied().or(self.sandbox(app));
            let program = program.map(|o| text(o, "program")).unwrap_or_default();
            let short = app.strip_prefix("app-").unwrap_or(app);
            let is_installed = self.tree.get(&format!("apps:{short}")).is_some();
            card(&format!("of-{app}"), "", page, |page| {
                let id = format!("of-{app}-about");
                plain_row(&id, page, |page| {
                    icon(&format!("{id}-i"), &app_icon(short), page);
                    // Which file it is only matters if nobody knows it.
                    let note = if is_installed { "" } else { &cut(program, 200) };
                    label(&id, &self.name(app), note, page);
                });
                for choice in its {
                    let permission = self.permission(text(choice, "permission"));
                    let label = permission.map(|p| text(p, "label")).unwrap_or_default();
                    self.draw_choice(choice, label, false, page);
                }
                if let Some(sandbox) = self.sandbox(app) {
                    self.draw_sandbox(sandbox, "Sandbox", false, page);
                }
            });
        }
    }

    fn draw_sandboxes(&self, page: &mut Page) {
        let mut all = self.tree.objects_of_type(OBSERVED[2]);
        if all.is_empty() {
            return;
        }
        all.sort_by_cached_key(|s| self.name(text(s, "app")).to_lowercase());
        let note = "Apps in a sandbox can only access their own files, and nothing else unless it’s allowed \
                    above.";
        card_with_note("sandboxes", "Sandboxes", note, page, |page| {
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
        let is_on = allowed == "true" || (is_once && allowed == "ask");
        let mut notes = Vec::new();
        match allowed {
            "ask" if is_once => notes.push("Asks each time the app opens".to_owned()),
            "ask" => notes.push("Asks next time".to_owned()),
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
                button(&format!("ask-{id}"), "Ask Again", "ghost", page);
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
            _ if !is_wanted => "Can access everything that you can".to_owned(),
            "on" => "Running in a sandbox".to_owned(),
            "partly" => format!("This computer can’t restrict access to {lacks}"),
            "none" => "This computer doesn’t support sandboxes, so the app can access everything"
                .to_owned(),
            _ => "Takes effect the next time the app opens".to_owned(),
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
                let text = "Quit the app to apply this change.";
                page.text("privacy-end-t", text, "flex-1 text-sm text-warning");
                button("privacy-quit", "Quit App", "danger", page);
                button("privacy-cancel", "Cancel", "default", page);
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
            ("change", "privacy-by") => {
                self.is_by_app = get(props, "value") == Some("app");
                self.change = None;
            }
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
