//! What people here see while others look at their screens: an icon in the menu bar whose menu can stop each of them, and a
//! notification when someone begins.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut};

use crate::agent::APP;
use crate::shows::Stage;

const NAME: &str = "Remote Desktop";

/// Someone who sees a screen of this computer
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// What ends it is called `end-` and this.
    id: String,
    /// The notification stays the same as long as this does.
    title: &'static str,
    what: String,
    stop: String,
    /// There is a notification, too.
    is_said: bool,
}

impl Line {
    /// `is_admin`: they may also press what others need the password for.
    pub fn viewer(number: u64, name: &str, has_hands: bool, is_admin: bool) -> Self {
        let name = cut(name, 60);
        let is_admin = has_hands && is_admin;
        Self {
            id: format!("v-{number}"),
            title: match is_admin {
                true => "Administrator access started",
                false => "Screen sharing started",
            },
            what: match (has_hands, is_admin) {
                (_, true) => format!("“{name}” has administrator access"),
                (true, _) => format!("“{name}” can view and control this screen"),
                (false, _) => format!("“{name}” can view this screen"),
            },
            stop: format!("Disconnect “{name}”"),
            is_said: true,
        }
    }

    pub fn show(device: &str, name: &str, stage: Stage) -> Self {
        let name = cut(name, 60);
        Self {
            id: format!("d-{device}"),
            title: "Showing screen",
            what: match stage {
                Stage::Connecting => format!("Connecting to “{name}”…"),
                Stage::Asking => format!("Waiting for approval on “{name}”…"),
                Stage::Shown => format!("“{name}” shows a screen of this computer"),
                Stage::Lost => format!("Waiting for “{name}”…"),
            },
            stop: format!("Stop Showing on “{name}”"),
            // Someone here has started it, and sees it there.
            is_said: stage != Stage::Shown,
        }
    }
}

#[derive(Default)]
pub struct Signs {
    lines: Vec<Line>,
    has_menu: bool,
}

impl Signs {
    /// Have exactly these.
    pub fn show(&mut self, new: Vec<Line>, page: &mut Page) {
        if new == self.lines {
            return;
        }
        // It would show what was before.
        self.close_menu(page);
        for old in self.lines.iter().filter(|l| l.is_said) {
            if !new.iter().any(|l| l.is_said && l.id == old.id) {
                page.remove("notification", &format!("note-{}", old.id));
            }
        }
        let is_new = |l: &&Line| l.is_said && !self.lines.contains(l);
        for line in new.iter().filter(is_new) {
            let id = &line.id;
            let note = [
                val("app", NAME),
                val("app-id", APP),
                val("summary", line.title),
                val("body", line.what.as_str()),
                flag("transient"),
            ];
            page.put_with("notification", &format!("note-{id}"), &note, |page| {
                let stop = [val("label", "Stop Sharing")];
                page.put("action", &format!("end-{id}-now"), &stop);
            });
        }
        self.lines = new;
        if self.lines.is_empty() {
            return page.remove("tray-item", "sign");
        }
        let what = match &self.lines[..] {
            [line] => line.what.clone(),
            lines => format!("Screens are shared with {} devices", lines.len()),
        };
        let sign = [
            val("app-id", APP),
            val("title", "Screen Sharing"),
            val("icon", "sf:rectangle.on.rectangle fd:video-display"),
            val("status", "attention"),
            val("tooltip", what),
            flag("has-menu"),
            flag("menu-only"),
        ];
        page.put("tray-item", "sign", &sign);
    }

    pub fn open_menu(&mut self, page: &mut Page) {
        if self.lines.is_empty() || std::mem::replace(&mut self.has_menu, true) {
            return;
        }
        let line = |id: &str, page: &mut Page| {
            page.put("menu-item", id, &[val("type", "separator")]);
        };
        page.patch_with("tray-item", "sign", |page| {
            page.put_with("menu", "sign-menu", &[], |page| {
                for one in &self.lines {
                    let what = [val("label", one.what.as_str()), flag("disabled")];
                    page.put("menu-item", &format!("sign-what-{}", one.id), &what);
                }
                line("sign-line", page);
                if self.lines.len() > 1 {
                    for one in &self.lines {
                        let stop = [val("label", one.stop.as_str())];
                        page.put("menu-item", &format!("end-{}", one.id), &stop);
                    }
                    line("sign-line-2", page);
                }
                page.put("menu-item", "stop", &[val("label", "Stop Sharing")]);
            });
        });
    }

    pub fn close_menu(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.has_menu) {
            page.remove("menu", "sign-menu");
        }
    }
}

/// Why something can't be shown on another device
pub fn problem(text: &str, page: &mut Page) {
    let note = [
        val("app", NAME),
        val("app-id", APP),
        val("summary", "The screen can’t be shown"),
        val("body", text),
    ];
    page.put("notification", "problem", &note);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(f: impl FnOnce(&mut Page)) -> String {
        let mut page = Page::new(());
        f(&mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn each_can_be_stopped() {
        let mut signs = Signs::default();
        let one = Line::viewer(3, "Ana", false, true);
        let out = drawn(|page| signs.show(vec![one.clone()], page));
        assert!(out.contains("+tray-item sign") && out.contains("+notification note-v-3"));
        assert_eq!(drawn(|page| signs.show(vec![one.clone()], page)), "");
        let out = drawn(|page| signs.open_menu(page));
        assert!(
            out.contains("+menu-item stop") && !out.contains("end-v-3"),
            "{out}"
        );
        assert_eq!(drawn(|page| signs.open_menu(page)), "");

        let two = Line::show("tv", "TV", Stage::Asking);
        let out = drawn(|page| signs.show(vec![one, two.clone()], page));
        assert!(
            out.contains("-menu sign-menu") && !out.contains("note-v-3"),
            "{out}"
        );
        let out = drawn(|page| signs.open_menu(page));
        assert!(
            out.contains("end-v-3") && out.contains("Stop Showing on “TV”"),
            "{out}"
        );
        let out = drawn(|page| signs.show(vec![two], page));
        assert!(out.contains("-notification note-v-3"), "{out}");
        let out = drawn(|page| signs.show(Vec::new(), page));
        assert!(out.contains("-tray-item sign"), "{out}");
    }
}
