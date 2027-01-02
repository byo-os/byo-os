//! Asking before something is sent to a server. What people have agreed to is the same as in the app Maps.

use byo::Prop;
use byo_kit::consent as question;
use byo_kit::out::val;
use byo_kit::tr;
use byo_map::consent::{About, Consent};
use byo_map::search::{self, Question, Spot};

use super::{APP, Places, Wish};
use crate::pickers::map_key;

impl Places {
    /// Someone wants to know something in a chooser.
    pub(super) fn wants(&mut self, number: u64, wish: Wish, about: About) {
        self.forget_wish(self.wish.as_ref().map(|(n, ..)| *n));
        let Some(host) = search::host(&self.sources.search) else {
            let text = tr!("No server is set for this in the settings");
            return self.note(number, text);
        };
        let consent = Consent {
            host,
            about,
            shows_more: false,
        };
        self.wish = Some((number, wish, consent));
        self.go_on();
    }

    /// Send it, or ask first whether that may be. This is the only place that sends anything about people.
    pub(super) fn go_on(&mut self) {
        let Some((number, wish, mut consent)) = self.wish.take() else {
            return;
        };
        let was_shown = std::mem::take(&mut self.is_asking);
        if was_shown {
            self.out
                .page(|page| page.remove("app-window", question::SHEET));
        }
        // It may be another server than that in the question.
        match search::host(&self.sources.search) {
            Some(host) => consent.host = host,
            None => return,
        }
        if !self.waits_for.is_empty() {
            self.wish = Some((number, wish, consent));
            return;
        }
        if self.allowed == consent.host {
            return self.send(number, wish);
        }
        if let Some(window) = self.window_of(number) {
            self.is_asking = true;
            self.out
                .page(|page| consent.ask_in(&window, APP, page, true));
            self.wish = Some((number, wish, consent));
        }
    }

    fn send(&mut self, number: u64, wish: Wish) {
        let server = &self.sources.search;
        let url = match &wish {
            Wish::Search(text) => {
                let near = self.map_area(&map_key(number));
                search::search_url(server, text, near, &self.language)
            }
            Wish::Address(place) => search::reverse_url(server, *place, &self.language),
        };
        self.questions += 1;
        let id = self.questions;
        self.asked = Some((id, number, wish));
        let _ = self.web.send(Question { id, url });
        self.note(number, tr!("Searching…"));
    }

    /// The chooser with this number is gone, or is about something else.
    pub(super) fn forget_wish(&mut self, number: Option<u64>) {
        let Some(number) = number else {
            return;
        };
        self.asked.take_if(|(_, n, _)| *n == number);
        if self.wish.take_if(|(n, ..)| *n == number).is_some()
            && std::mem::take(&mut self.is_asking)
        {
            self.out
                .page(|page| page.remove("app-window", question::SHEET));
        }
    }

    /// Returns whether it was about the question.
    pub(super) fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if (id, kind) == (question::SHEET, "configure") {
            self.out.page(|page| page.resize(id, props));
            return true;
        }
        let Some(answer) = question::answer(kind, id, props) else {
            return false;
        };
        let Some((number, wish, mut consent)) = self.wish.take() else {
            return true;
        };
        match answer {
            question::Answer::Yes => {
                let host = consent.host.clone();
                let props = [val("value", &*host), val("type", "string")];
                self.out
                    .batch(|em| em.message("set", "opt-search-allowed", &props));
                self.allowed = host;
                self.wish = Some((number, wish, consent));
                self.go_on();
            }
            question::Answer::No => {
                self.wish = Some((number, wish, consent));
                self.forget_wish(Some(number));
                self.note(number, tr!("Nothing was sent"));
            }
            question::Answer::More => {
                consent.shows_more = !consent.shows_more;
                if let Some(window) = self.window_of(number) {
                    self.out
                        .page(|page| consent.ask_in(&window, APP, page, false));
                }
                self.wish = Some((number, wish, consent));
            }
        }
        true
    }

    pub(super) fn answer(&mut self, answer: search::Answer) {
        let Some((_, number, wish)) = self.asked.take_if(|(id, ..)| *id == answer.id) else {
            return;
        };
        let broken = tr!("The server sent an invalid response");
        match (wish, answer.result) {
            (Wish::Search(_), Ok(data)) => match search::read_places(&data) {
                Some(spots) => self.found(number, spots),
                None => self.note(number, broken),
            },
            (Wish::Address(place), Ok(data)) => {
                let spot = search::read_reverse(&data).unwrap_or_else(|| Spot::at(place));
                self.has_address(number, place, spot);
            }
            (_, Err(text)) => self.note(number, &text),
        }
    }
}
