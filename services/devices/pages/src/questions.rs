//! Alerts, and what happens if someone says yes.

use super::*;
use byo_kit::tr;

impl Pages {
    pub(crate) fn question(&mut self, question: Question, alert: Alert) {
        self.end_question();
        self.question = Some(question);
        // It has to be above the sheet, if there is one.
        let parent = self.parent();
        let app = self.home.app_id();
        self.page(|page| {
            alert
                .parent(&parent)
                .with("app-id", app)
                .put("dp-ask", page);
        });
    }

    /// The window that something belongs to which opens now
    pub(crate) fn parent(&self) -> String {
        match self.sheet.is_some() {
            true => "dp-sheet".to_owned(),
            false => self.window.clone(),
        }
    }

    pub(crate) fn end_question(&mut self) {
        if self.question.take().is_some() {
            self.page(|page| page.remove("alert", "dp-ask"));
        }
    }

    pub(crate) fn tell(&mut self, title: &str, text: &str) {
        self.question(Question::Note, Alert::new(title).text(text));
    }

    pub(crate) fn answered(&mut self, answer: Answer) {
        let question = self.question.take();
        self.page(|page| page.remove("alert", "dp-ask"));
        if let (Some(Question::Refused(id, ..)), "again") = (&question, answer.button) {
            return self.forget_refusal(id);
        }
        let (Some(question), "yes") = (question, answer.button) else {
            return;
        };
        let name = model::clean(answer.text);
        let is_named = !name.is_empty();
        match question {
            Question::RenameDevice(id) if is_named => {
                let props = [val("device", id), val("name", name)];
                self.ask(
                    LINK,
                    "rename",
                    &props,
                    Asked::Other(tr!("Can’t rename this device")),
                );
            }
            Question::RemoveDevice(id) => {
                let props = [val("device", id)];
                self.ask(
                    LINK,
                    "remove",
                    &props,
                    Asked::Other(tr!("Can’t remove this device")),
                );
            }
            Question::RemovePerson(id) => {
                let props = [val("person", id)];
                self.ask(
                    LINK,
                    "remove",
                    &props,
                    Asked::Other(tr!("Can’t remove this person")),
                );
            }
            Question::Block(id) => {
                let props = [val("person", id)];
                self.ask(
                    LINK,
                    "block",
                    &props,
                    Asked::Other(tr!("Can’t block this person")),
                );
            }
            Question::RenameAccount if is_named => {
                let asked = Asked::Other(tr!("Can’t change your name"));
                self.ask(LINK, "rename-account", &[val("name", name)], asked);
            }
            Question::SignOut => {
                if let Some(id) = self.model.this().map(|d| d.id.clone()) {
                    let asked = Asked::Other(tr!("Can’t sign out"));
                    self.ask(LINK, "remove", &[val("device", id)], asked);
                }
            }
            Question::NewGroup(kind) if is_named => {
                let props = [val("kind", kind), val("name", name)];
                let title = tr!("Can’t create the group");
                self.ask(LINK, "create-group", &props, Asked::Other(title));
            }
            Question::NewList if is_named => {
                let props = [val("name", name)];
                self.ask(
                    LINK,
                    "group",
                    &props,
                    Asked::Other(tr!("Can’t create the list")),
                );
            }
            Question::RenameGroup(id) if self.model.group(&id).is_some_and(|g| g.is_shared) => {
                if is_named {
                    let props = [val("group", id), val("name", name)];
                    self.ask(
                        LINK,
                        "rename",
                        &props,
                        Asked::Other(tr!("Can’t rename this group")),
                    );
                }
            }
            Question::RenameGroup(id) if is_named => {
                let props = [val("id", id), val("name", name)];
                self.ask(
                    LINK,
                    "group",
                    &props,
                    Asked::Other(tr!("Can’t rename this")),
                );
            }
            // One without a name is gone.
            Question::RemoveGroup(id) => {
                let props = [val("id", id), val("name", "")];
                self.ask(
                    LINK,
                    "group",
                    &props,
                    Asked::Other(tr!("Can’t remove the list")),
                );
            }
            Question::Role(group, person, role) => self.set_role(&group, &person, role),
            Question::Expel(group, person) => {
                let props = [val("group", group), val("person", person)];
                self.ask(
                    LINK,
                    "remove-member",
                    &props,
                    Asked::Other(tr!("Can’t remove this person")),
                );
            }
            Question::Leave(group) => {
                let props = [val("group", group)];
                self.ask(
                    LINK,
                    "leave-group",
                    &props,
                    Asked::Other(tr!("Can’t leave this group")),
                );
            }
            Question::NoServer => {
                let props = [val("address", "")];
                self.ask(
                    LINK,
                    "server",
                    &props,
                    Asked::Other(tr!("Can’t remove the server")),
                );
            }
            Question::ForgetPassword => {
                self.page(|page| page.message("forget-password", LINK, &[]));
            }
            Question::ForgetPassphrase => {
                self.page(|page| page.message("forget-passphrase", LINK, &[]));
            }
            Question::Forbid(to) => {
                let title = tr!("Can’t end management");
                self.ask(
                    LINK,
                    "forbid-management",
                    &[val("to", to)],
                    Asked::Other(title),
                );
            }
            Question::Replace(id) => {
                if let Some(Sheet::Replace { error, is_busy }) = &mut self.sheet {
                    *is_busy = true;
                    error.clear();
                    self.ask(LINK, "replace-device", &[val("old", id)], Asked::Finished);
                    self.draw();
                }
            }
            Question::Lose(id, what) => self.lose(&id, what),
            Question::Refused(id, device, feature) => {
                self.grant(&format!("device:{device}"), feature, "always");
                self.forget_refusal(&id);
            }
            Question::RefuseChange(id) => {
                let title = tr!("Can’t refuse the change");
                self.ask(
                    LINK,
                    "refuse-change",
                    &[val("change", id)],
                    Asked::Other(title),
                );
            }
            Question::DeleteAccount => {
                self.ask(
                    LINK,
                    "delete-account",
                    &[],
                    Asked::Other(tr!("Can’t delete your account")),
                );
            }
            Question::Run(task, devices) => self.run(task, devices, ""),
            Question::Install(devices) if is_named => {
                if let Some(task) = tasks::find("install") {
                    self.run(task, devices, &name);
                }
            }
            Question::RefuseRecovery => {
                let title = tr!("Can’t refuse the new device");
                self.ask(LINK, "refuse-recover", &[], Asked::Other(title));
            }
            Question::Allow(to, feature) => self.grant(&to, feature, "always"),
            _ => {}
        }
    }

    pub(crate) fn ask_name(&mut self, question: Question, title: &str, old: &str, yes: &str) {
        let alert = Alert::new(title)
            .field(old, tr!("Name"))
            .button("yes", yes)
            .cancel();
        self.question(question, alert);
    }

    /// Something that can't be taken back easily. Only people can say yes.
    pub(crate) fn ask_first(&mut self, question: Question, title: &str, text: &str, yes: &str) {
        let alert = Alert::new(title).text(text).danger("yes", yes).cancel();
        self.question(question, alert.with("only-people", "true"));
    }

    /// The same for what nobody may decide from another device
    pub(crate) fn ask_here(&mut self, question: Question, title: &str, text: &str, yes: &str) {
        let alert = Alert::new(title).text(text).danger("yes", yes).cancel();
        self.question(question, alert.with("only-people", "here"));
    }
}
