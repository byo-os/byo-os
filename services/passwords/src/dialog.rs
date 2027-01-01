//! Asks for the password of a file. Nobody else ever gets to see it.

use byo_kit::dialog::{self, Actions};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::{tr, tr_later, tr_now};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Unlock,
    Create,
    /// Another password
    Change,
}

pub struct Dialog {
    pub kind: Kind,
    pub vault: String,
    pub label: String,
    /// The window that it is about, and who wants it if that isn't clear from it
    pub parent: Option<String>,
    pub who: String,
    /// `old`, `new` and `again`
    typed: [Zeroizing<String>; 3],
    pub error: String,
    /// It is being opened, which takes a moment.
    pub is_busy: bool,
    /// The requests that get an answer when it is done, and what kind each is
    pub waiting: Vec<(String, u64)>,
    is_shown: bool,
}

const FIELDS: [&str; 3] = ["old", "new", "again"];

impl Dialog {
    pub fn new(kind: Kind, vault: String, label: String) -> Self {
        Self {
            kind,
            vault,
            label,
            parent: None,
            who: String::new(),
            typed: Default::default(),
            error: String::new(),
            is_busy: false,
            waiting: Vec::new(),
            is_shown: false,
        }
    }

    pub fn typed(&self, field: &str) -> &Zeroizing<String> {
        let at = FIELDS.iter().position(|f| *f == field);
        &self.typed[at.expect("it is one of them")]
    }

    /// Whether it was one of these fields
    pub fn set_typed(&mut self, field: &str, value: &str) -> bool {
        let at = FIELDS.iter().position(|f| *f == field);
        if let Some(at) = at {
            self.typed[at] = Zeroizing::new(value.to_owned());
        }
        at.is_some()
    }

    /// The field that comes after another one
    pub fn after(&self, field: &str) -> Option<&'static str> {
        let mut fields = self.fields().iter().skip_while(|f| f.0 != field);
        fields.nth(1).map(|f| f.0)
    }

    pub fn fields(&self) -> &'static [(&'static str, &'static str)] {
        match self.kind {
            Kind::Unlock => &[("old", tr_later!("Password"))],
            Kind::Create => &[
                ("new", tr_later!("Password")),
                ("again", tr_later!("Verify password")),
            ],
            Kind::Change => &[
                ("old", tr_later!("Current password")),
                ("new", tr_later!("New password")),
                ("again", tr_later!("Verify password")),
            ],
        }
    }

    /// What is wrong with what was typed, if anything
    pub fn problem(&self) -> Option<&'static str> {
        if self.kind == Kind::Unlock {
            return None;
        }
        let (new, again) = (self.typed("new"), self.typed("again"));
        match () {
            () if new.is_empty() => Some(tr!("Enter a password.")),
            () if new.chars().count() < 8 => Some(tr!("Use at least 8 characters.")),
            () if new != again => Some(tr!("The passwords don’t match.")),
            () => None,
        }
    }

    pub fn draw(&mut self, page: &mut Page) {
        let label = &self.label;
        let (title, note, accept) = match self.kind {
            Kind::Unlock => {
                let note = match self.who.as_str() {
                    "" => tr!("Enter the password for this vault.").to_owned(),
                    who => tr!("“{who}” wants to access your passwords.", who),
                };
                (tr!("Unlock “{label}”", label), note, tr!("Unlock"))
            }
            Kind::Create => (
                tr!("Create a password for “{label}”", label),
                tr!("You need this password to unlock your other passwords. If you forget it, it can’t \
                 be recovered.")
                    .to_owned(),
                tr!("Create"),
            ),
            Kind::Change => (
                tr!("Change the password for “{label}”", label),
                tr!("Existing copies of the file keep the old password.").to_owned(),
                tr!("Change"),
            ),
        };
        let mut window = vec![
            val("title", &*title),
            val("app-id", "org.byo.Passwords"),
            val("width", "380"),
            flag("fixed"),
            flag("fit-height"),
            flag("modal"),
        ];
        if let Some(parent) = &self.parent {
            window.extend([val("parent", &**parent), flag("sheet")]);
        }
        let body = [
            val(
                "class",
                "w-full h-full flex-row gap-3 p-4 skin-window-content dir-auto skin-dialog rounded-concentric overflow-clip",
            ),
            val("events", "keydown"),
        ];
        page.put_with("app-window", "ask", &window, |page| {
            page.put_with("view", "ask-body", &body, |page| {
                let icon = [
                    val("name", "sf:lock.fill fd:dialog-password"),
                    val("size", "36"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "ask-icon", &icon);
                let actions = Actions::new()
                    .cancel("ask-cancel", tr!("Cancel"))
                    .confirm("ask-accept", accept)
                    .disabled_if(self.is_busy);
                // The title is next to the icon.
                let dialog = dialog::Dialog::new("ask-dialog", "", actions);
                let dialog = dialog.fills().question();
                let inside = |page: &mut Page| {
                    // What has the focus isn't cut off.
                    let outside = "flex-1 min-h-0 -mx-1 -my-1";
                    let inside = "flex-col gap-2 px-1 py-1";
                    page.scroll_fit("ask-all", outside, inside, |page| {
                        page.text("ask-title", &title, "text-base font-semibold text-fg");
                        page.text("ask-note", &note, "text-sm text-fg-muted");
                        for (i, (field, name)) in self.fields().iter().enumerate() {
                            let mut props = vec![
                                val("purpose", "password"),
                                val("placeholder", tr_now!(*name)),
                                val("class", "w-full"),
                                val("events", "input,change"),
                            ];
                            flag_if(&mut props, "autofocus", i == 0 && !self.is_shown);
                            flag_if(&mut props, "disabled", self.is_busy);
                            page.put("text-field", &format!("ask-{field}"), &props);
                        }
                        page.view("ask-error-box", "w-full min-h-5", |page| {
                            let (text, class) = match self.is_busy {
                                true => (tr!("One moment…"), "text-sm text-fg-muted"),
                                false => (&*self.error, "text-sm text-danger"),
                            };
                            page.text("ask-error", text, class);
                        });
                    });
                };
                let class = "flex-1 min-w-0 flex-col gap-2";
                page.view("ask-main", class, |page| dialog.draw(page, inside));
            });
        });
        self.is_shown = true;
    }
}
