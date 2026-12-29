//! Asks for the password of a file. Nobody else ever gets to see it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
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
            Kind::Unlock => &[("old", "Password")],
            Kind::Create => &[("new", "Password"), ("again", "Verify password")],
            Kind::Change => &[
                ("old", "Current password"),
                ("new", "New password"),
                ("again", "Verify password"),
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
            () if new.is_empty() => Some("Enter a password."),
            () if new.chars().count() < 8 => Some("Use at least 8 characters."),
            () if new != again => Some("The passwords don’t match."),
            () => None,
        }
    }

    pub fn draw(&mut self, page: &mut Page) {
        let label = &self.label;
        let (title, note, accept) = match self.kind {
            Kind::Unlock => {
                let note = match self.who.as_str() {
                    "" => "Enter the password for this vault.".to_owned(),
                    who => format!("“{who}” wants to access your passwords."),
                };
                (format!("Unlock “{label}”"), note, "Unlock")
            }
            Kind::Create => (
                format!("Create a password for “{label}”"),
                "You need this password to unlock your other passwords. If you forget it, it can’t \
                 be recovered."
                    .to_owned(),
                "Create",
            ),
            Kind::Change => (
                format!("Change the password for “{label}”"),
                "Existing copies of the file keep the old password.".to_owned(),
                "Change",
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
                "w-full h-full flex-row gap-3 p-4 skin-window-content skin-dialog rounded-concentric overflow-clip",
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
                page.view("ask-main", "flex-1 min-w-0 flex-col gap-2", |page| {
                    // What has the focus isn't cut off.
                    let outside = "flex-1 min-h-0 -mx-1 -my-1";
                    let inside = "flex-col gap-2 px-1 py-1";
                    page.scroll_fit("ask-all", outside, inside, |page| {
                        page.text("ask-title", &title, "text-base font-semibold text-fg");
                        page.text("ask-note", &note, "text-sm text-fg-muted");
                        for (i, (field, name)) in self.fields().iter().enumerate() {
                            let mut props = vec![
                                val("purpose", "password"),
                                val("placeholder", *name),
                                val("class", "w-full"),
                                val("events", "input,change"),
                            ];
                            flag_if(&mut props, "autofocus", i == 0 && !self.is_shown);
                            flag_if(&mut props, "disabled", self.is_busy);
                            page.put("text-field", &format!("ask-{field}"), &props);
                        }
                        page.view("ask-error-box", "w-full min-h-5", |page| {
                            let (text, class) = match self.is_busy {
                                true => ("One moment…", "text-sm text-fg-muted"),
                                false => (&*self.error, "text-sm text-danger"),
                            };
                            page.text("ask-error", text, class);
                        });
                    });
                    let class = "shrink-0 flex-row justify-end gap-buttons";
                    page.view("ask-row", class, |page| {
                        let button = |label: &str, variant: &str| -> Vec<Prop> {
                            vec![val("label", label), val("variant", variant)]
                        };
                        page.put("button", "ask-cancel", &button("Cancel", "default"));
                        let mut props = button(accept, "primary");
                        flag_if(&mut props, "disabled", self.is_busy);
                        page.put("button", "ask-accept", &props);
                    });
                });
            });
        });
        self.is_shown = true;
    }
}
