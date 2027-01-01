//! Everything that changes the objects for whole domains, and undoing and redoing all changes. What settings were before
//! is in `settings.rs`, and what a step is in `undo.rs`.

use byo::Prop;
use byo_kit::bar;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{tr, tr_now};

use crate::App;
use crate::colors::Answered;
use crate::undo::Value;

/// Settings that aren't in `settings.rs`, but in the modules for their pages: their IDs and values
type Others = Vec<(String, Value)>;

fn find(others: &Others, id: &str) -> Option<Value> {
    let found = others.iter().find(|(i, _)| i == id);
    found.map(|(_, value)| value.clone())
}

impl App {
    /// Change props of the object for the domain `appearance` or `keys`.
    pub fn set_props(&mut self, domain: &str, props: &[Prop]) {
        let object = if domain == "keys" {
            &self.keys
        } else {
            &self.look
        };
        let Some(id) = object.id.as_ref().filter(|_| !props.is_empty()) else {
            return;
        };
        self.out.batch(|em| em.message("set", id, props));
        self.settings.note(domain, props);
    }

    /// Something that one of the sheets for the look has to say
    pub fn answer(&mut self, answered: Answered) {
        if let Some(page) = answered.page {
            page.send(&self.out);
        }
        self.set_props("appearance", &answered.changes);
        for name in answered.unset {
            self.settings.unset(name, &self.out);
        }
        for (name, value) in answered.set {
            self.settings.set(name, &value, &self.out);
        }
    }

    /// People can change the colors of each theme that has some. That can only be undone if it is known what they were.
    pub fn follow_colors(&mut self) {
        for id in self.themes.with_colors() {
            for key in ["colors", "saved-colors"] {
                let key = format!("{key}-{id}");
                self.settings.follow("appearance", &key, &self.out);
            }
        }
    }

    // -- Undoing it ------------------------------------------------------------------------------

    pub fn others(&self) -> Others {
        [self.typing.values(), self.writing.values()].concat()
    }

    /// People have changed some of these, which were `before`.
    pub fn note_others(&mut self, before: Others) {
        let now = self.others();
        for (id, old) in before {
            let new = find(&now, &id);
            self.settings.note_change(id, Some(old), new);
        }
    }

    /// Undo or redo a step. While people are asked something about a theme, they have to answer that first.
    pub fn step(&mut self, is_undo: bool) {
        if self.themes.is_busy() {
            return;
        }
        let others = self.others();
        let now = |id: &str| find(&others, id);
        let rest = self.settings.step(is_undo, &now, &self.out);
        for (id, value) in rest {
            // As if someone else had changed them
            let props = [val("value", value.text)];
            if !self.typing.event("change", &id, &props, &self.out) {
                self.writing.event("change", &id, &props, &self.out);
            }
        }
        self.draw();
    }

    /// The items of the menu Edit that take the place of the standard ones
    pub fn draw_edit(&mut self, page: &mut Page) {
        let others = self.others();
        let now = |id: &str| find(&others, id);
        let is_busy = self.themes.is_busy();
        let items = [
            ("undo", tr!("Undo"), "Ctrl+Z", true),
            ("redo", tr!("Redo"), "Ctrl+Shift+Z", false),
        ];
        let parts = items.map(|(name, label, keys, is_undo)| {
            let what = self.settings.next_step(is_undo, &now);
            let what = what.filter(|_| !is_busy);
            Part::new("menu-item", format!("do-{name}"), |id, page| {
                let label = match what {
                    // Translators: {setting} is what someone has changed, such as “Accent Color”.
                    Some(what) if is_undo => {
                        tr!("Undo Change of {setting}", setting = tr_now!(what))
                    }
                    // Translators: {setting} is what someone has changed, such as “Accent Color”.
                    Some(what) => tr!("Redo Change of {setting}", setting = tr_now!(what)),
                    None => label.to_owned(),
                };
                let mut props = vec![val("label", label), val("shortcut", keys)];
                props.extend(bar::standard("Edit", name));
                flag_if(&mut props, "disabled", what.is_none());
                page.put("menu-item", id, &props);
            })
        });
        self.edit
            .update_in("menu-item", "title-edit", parts.into(), page);
    }
}
