//! Trusted people, and the page with the recovery kit.

use super::*;
use byo_kit::tr;

impl Pages {
    /// The kit is there. It is only shown on the page itself.
    pub(crate) fn take_kit(&mut self, props: &[Prop], is_printed: bool) {
        self.end_paper();
        let words = get(props, "words").and_then(paper::read);
        let (Some(words), true) = (words, self.is_open) else {
            let why = tr!("The service gave an answer that this app doesn’t understand.");
            return self.tell(tr!("Can’t make a recovery kit"), why);
        };
        let kit = paper::Kit {
            text: get(props, "text").unwrap_or_default().to_owned(),
            words,
            server: Some(get(props, "server").unwrap_or_default())
                .filter(|s| crate::steps::is_server(s))
                .unwrap_or_default()
                .to_owned(),
        };
        let parent = val("parent", self.parent());
        if !is_printed {
            self.paper = Some(Printed {
                kit,
                dialog: ["file-dialog", "dp-save"],
                _kept: None,
            });
            let props = [
                val("mode", "save"),
                val("title", tr!("Save Recovery Kit")),
                val("name", "Recovery Kit.pdf"),
                parent,
            ];
            return self.page(|page| page.put("file-dialog", "dp-save", &props));
        }
        match paper::store(&kit) {
            Ok(kept) => {
                let path = kept.path().to_string_lossy().into_owned();
                self.paper = Some(Printed {
                    kit,
                    dialog: ["print-dialog", "dp-print"],
                    _kept: Some(kept),
                });
                let props = [val("path", path), val("title", tr!("Recovery Kit")), parent];
                self.page(|page| page.put("print-dialog", "dp-print", &props));
            }
            Err(e) => self.tell(tr!("Can’t print the recovery kit"), &format!("{e}.")),
        }
    }

    /// Someone has chosen the file with their kit, or none.
    pub(crate) fn open_kit(&mut self, path: &str) {
        self.end_opening();
        let Some(Sheet::Kit {
            typed,
            server,
            error,
            is_busy,
            ..
        }) = &mut self.sheet
        else {
            return;
        };
        if path.is_empty() || *is_busy {
            return;
        }
        let words = Some(path).filter(|p| p.starts_with('/'));
        let Some((words, place)) = words.and_then(|p| paper::open(p.as_ref())) else {
            *error =
                tr!("This file isn’t a recovery kit, or was changed. Enter the words instead.")
                    .to_owned();
            return self.draw();
        };
        *typed = words.join(" ");
        if !place.is_empty() {
            *server = place;
        }
        if server.trim().is_empty() {
            *error = tr!(
                "This file doesn’t say where your account is. Enter the address of your server."
            )
            .to_owned();
            return self.draw();
        }
        *is_busy = true;
        error.clear();
        let props = [val("words", &**typed), val("server", server.trim())];
        self.ask(LINK, "recover", &props, Asked::Finished);
        self.draw();
    }

    pub(crate) fn end_opening(&mut self) {
        if let Some(Sheet::Kit { is_opening, .. }) = &mut self.sheet
            && std::mem::take(is_opening)
        {
            self.page(|page| page.remove("file-dialog", "dp-kit"));
        }
    }

    pub(crate) fn trust(&mut self, at: usize) -> bool {
        if !matches!(&self.sheet, Some(Sheet::Trust)) {
            return false;
        }
        // In the order of the sheet
        let mut people = self.model.could_be_trusted();
        people.sort_by_key(|p| self.model.adult_in(&p.id).is_none());
        let person = people.get(at).map(|p| p.id.clone());
        let Some(person) = person else {
            return false;
        };
        let title = tr!("Can’t choose this person");
        self.ask(LINK, "trust", &[val("person", person)], Asked::Other(title));
        self.close_sheet();
        true
    }

    pub(crate) fn distrust(&mut self, at: usize) -> bool {
        let Some(person) = self.model.trusted().get(at).map(|p| p.id.clone()) else {
            return false;
        };
        self.page(|page| page.message("distrust", LINK, &[val("person", person)]));
        true
    }

    pub(crate) fn choose_wait(&mut self, days: u32) {
        let props = [val("days", days.to_string())];
        let title = tr!("Can’t change the waiting time");
        self.ask(LINK, "recovery-wait", &props, Asked::Other(title));
    }

    /// The dialogs for the recovery kit are done.
    pub(crate) fn end_paper(&mut self) {
        if let Some(Printed {
            dialog: [kind, id], ..
        }) = self.paper.take()
        {
            self.page(|page| page.remove(kind, id));
        }
    }

    pub(crate) fn save_kit(&mut self, path: &str) {
        let Some(kit) = self.paper.as_ref().map(|p| p.kit.clone()) else {
            return;
        };
        self.end_paper();
        if !path.starts_with('/') {
            return self.tell(
                tr!("Can’t save the recovery kit"),
                tr!("Choose a folder on this device."),
            );
        }
        // Nobody else on this computer can read the file.
        if let Err(e) = byo_kit::files::store(path.as_ref(), paper::pdf(&kit)) {
            self.tell(tr!("Can’t save the recovery kit"), &format!("{e}."));
        }
    }

    /// The camera has seen a code, while it looks for that of a recovery kit.
    pub(crate) fn scanned_kit(&mut self, text: &str) {
        const START: &str = "BYO-RECOVERY1:";
        let Some(Sheet::Kit { error, is_busy, .. }) = &mut self.sheet else {
            return;
        };
        if *is_busy {
            return;
        }
        let is_kit = text.starts_with(START) && text.len() < 400;
        // Those from before don't say where the account is.
        *error = match is_kit && text.contains('/') {
            true => String::new(),
            false if is_kit => tr!("This code doesn’t say where your account is. Enter the words and the address of your server.").to_owned(),
            false => tr!("This code is for something else.").to_owned(),
        };
        if error.is_empty() {
            *is_busy = true;
            self.ask(LINK, "recover", &[val("words", text)], Asked::Finished);
        }
        self.draw();
    }
}
