//! Choosing contacts for people, and answering their requests.

use super::*;
use byo_kit::tr;

impl Pages {
    /// What contacts are looked for with: what someone has typed, and before that those with the name of the person
    fn contact_wanted(&self) -> Option<String> {
        let Some(Sheet::Contact { person, typed, .. }) = &self.sheet else {
            return None;
        };
        let name = || self.model.person(person).map(|p| p.name.clone());
        let typed = Some(typed.trim().to_owned()).filter(|t| !t.is_empty());
        typed.or_else(name)
    }

    pub(crate) fn find_contacts(&mut self) {
        let (Some(contacts), Some(text)) = (self.contacts.clone(), self.contact_wanted()) else {
            return;
        };
        // Some only have a number.
        for kind in ["email", "phone"] {
            let props = [val("text", &*text), val("kind", kind), val("limit", "8")];
            self.ask(&contacts, "complete", &props, Asked::Contacts(text.clone()));
        }
    }

    pub(crate) fn take_contacts(&mut self, text: &str, props: &[Prop]) {
        let is_wanted = self.contact_wanted().is_some_and(|w| w == text);
        let Some(Sheet::Contact { found, .. }) = self.sheet.as_mut().filter(|_| is_wanted) else {
            return;
        };
        let lines = |name| get(props, name).unwrap_or_default().lines();
        let all = lines("ids").zip(lines("names")).zip(lines("values"));
        for ((id, name), value) in all.take(8) {
            if id.is_empty() || found.iter().any(|f| f.id == id) {
                continue;
            }
            found.push(Found {
                id: id.to_owned(),
                name: model::clean(name),
                detail: model::clean(value),
            });
        }
    }

    pub(crate) fn choose_contact(&mut self, at: usize) -> bool {
        let Some(Sheet::Contact { person, found, .. }) = &self.sheet else {
            return false;
        };
        let Some(found) = found.get(at) else {
            return false;
        };
        let props = [
            val("person", &**person),
            val("contact", &*found.id),
            val("name", &*found.name),
        ];
        self.ask(
            LINK,
            "put",
            &props,
            Asked::Other(tr!("Can’t choose this contact")),
        );
        self.close_sheet();
        true
    }

    pub(crate) fn act_on_person(&mut self, name: &str) -> bool {
        let Place::Person(id) = self.place.clone() else {
            return false;
        };
        let person = val("person", id);
        match name {
            "accept" => self.ask(
                LINK,
                "confirm",
                &[person],
                Asked::Other(tr!("Can’t accept the request")),
            ),
            "decline" => self.ask(
                LINK,
                "cancel",
                &[person],
                Asked::Other(tr!("Can’t decline the request")),
            ),
            _ => {
                let props = [person, val("on", "false")];
                self.ask(
                    LINK,
                    "block",
                    &props,
                    Asked::Other(tr!("Can’t unblock this person")),
                );
            }
        }
        true
    }
}
