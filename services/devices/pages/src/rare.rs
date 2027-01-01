//! What is seldom needed: lost and replaced devices, refusals, guest passes.

use super::*;
use byo_kit::{tr, tr_now};

impl Pages {
    pub(crate) fn lose(&mut self, device: &str, what: &str) {
        let Some(Sheet::Lost(lost)) = &mut self.sheet else {
            return;
        };
        if lost.is_busy || lost.device != device {
            return;
        }
        lost.is_busy = true;
        lost.error.clear();
        let mut props = vec![val("device", device), val("do", what)];
        if what == "lock" {
            props.push(val("message", model::clean(&lost.message)));
        }
        self.ask(LINK, "lost", &props, Asked::Lost);
        self.draw();
    }

    pub(crate) fn replace(&mut self, at: usize) -> bool {
        if !matches!(&self.sheet, Some(Sheet::Replace { is_busy: false, .. })) {
            return false;
        }
        let old = sheets::old_devices(self)
            .get(at)
            .map(|d| (d.id.clone(), d.name.clone()));
        let Some((id, name)) = old else {
            return false;
        };
        let title = tr!("Replace “{name}” with this device?", name);
        let text = tr!(
            "“{name}” is no longer one of your devices. Files that are on it stay there.",
            name
        );
        self.ask_first(Question::Replace(id), &title, &text, tr!("Replace"));
        true
    }

    pub(crate) fn forget_refusal(&mut self, id: &str) {
        let title = tr!("Can’t change this");
        self.ask(
            LINK,
            "forget-refusal",
            &[val("refusal", id)],
            Asked::Other(title),
        );
    }

    /// Someone was refused, maybe by mistake.
    pub(crate) fn reconsider(&mut self, at: usize) -> bool {
        let Some(refusal) = self.model.refusals.get(at) else {
            return false;
        };
        let name = self.model.device(&refusal.device).map(|d| &*d.name);
        let feature = features::find(&refusal.feature);
        let title = tr!(
            "Allow “{name}” to do this?",
            name = name.unwrap_or(tr!("Removed Device"))
        );
        let what = feature.map_or(tr!("This version doesn’t know what it wanted"), |f| {
            tr_now!(f.label)
        });
        let text = tr!(
            "“{what}”. If you’re asked again, you can decide each time.",
            what
        );
        let mut alert = Alert::new(&title)
            .text(&text)
            .button("again", tr!("Ask Me Again"));
        // Nobody should allow for good what this version can't explain, or that isn't there any more.
        let is_known = name.is_some() && feature.is_some();
        if is_known {
            alert = alert.button("yes", tr!("Always Allow"));
        }
        let question = Question::Refused(
            refusal.id.clone(),
            refusal.device.clone(),
            feature.map_or("", |f| f.name),
        );
        self.question(question, alert.cancel().with("only-people", "true"));
        true
    }

    pub(crate) fn refuse_change(&mut self, at: usize) -> bool {
        let Some(change) = self.model.changes.get(at) else {
            return false;
        };
        let text = tr!(
            "Everything stays as it was before. If you didn’t change this yourself, someone else may be using one of your devices."
        );
        let question = Question::RefuseChange(change.id.clone());
        self.ask_first(question, tr!("Refuse this change?"), text, tr!("Refuse"));
        true
    }

    /// A guest whose pass is shown again, or ends
    pub(crate) fn pass(&mut self, at: usize, is_over: bool) -> bool {
        let Some(id) = self.model.passes().get(at).map(|i| i.id.clone()) else {
            return false;
        };
        if is_over {
            self.cancel_invite(&id);
        } else {
            let sheet = Sheet::Pass { invite: id };
            self.open_sheet(sheet, "");
        }
        true
    }

    /// Whether the others in a shared group know this device
    pub(crate) fn make_known(&mut self, at: usize, is_on: bool) -> bool {
        let own = self.model.own_devices();
        let (Some(group), Some(device)) = (self.shown_group(), own.get(at)) else {
            return false;
        };
        if !group.has_choice_of_devices() {
            return false;
        }
        // Those that were removed since then don't count.
        let is_known = |d: &&&model::Device| match d.id == device.id {
            true => is_on,
            false => group.known.contains(&d.id),
        };
        let known: Vec<&str> = own.iter().filter(is_known).map(|d| &*d.id).collect();
        let props = [val("group", &*group.id), val("devices", known.join(" "))];
        self.ask(
            LINK,
            "group-devices",
            &props,
            Asked::Other(tr!("Can’t change what this group knows")),
        );
        true
    }
}
