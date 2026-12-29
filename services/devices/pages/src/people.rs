//! Choosing contacts for people, and answering their requests.

use super::*;

impl Pages {
    pub(crate) fn find_contacts(&mut self, text: &str) {
        let Some(contacts) = self.contacts.clone() else {
            return;
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // Some only have a number.
        for kind in ["email", "phone"] {
            let props = [val("text", text), val("kind", kind), val("limit", "8")];
            self.ask(
                &contacts,
                "complete",
                &props,
                Asked::Contacts(text.to_owned()),
            );
        }
    }

    pub(crate) fn take_contacts(&mut self, text: &str, props: &[Prop]) {
        let Some(Sheet::Contact { typed, found, .. }) = &mut self.sheet else {
            return;
        };
        if typed.trim() != text {
            return;
        }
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
            Asked::Other("Can’t choose this contact"),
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
                Asked::Other("Can’t accept the request"),
            ),
            "decline" => self.ask(
                LINK,
                "cancel",
                &[person],
                Asked::Other("Can’t decline the request"),
            ),
            _ => {
                let props = [person, val("on", "false")];
                self.ask(
                    LINK,
                    "block",
                    &props,
                    Asked::Other("Can’t unblock this person"),
                );
            }
        }
        true
    }
}
