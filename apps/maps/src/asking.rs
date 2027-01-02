//! Asking before something is sent to a server.

use byo::Prop;
use byo_kit::consent as question;
use byo_kit::tr;

use super::{APP, Asked, Maps, Wish};
use crate::consent::{About, Consent, Service};
use crate::geo::Place;
use crate::{search, web};

impl Maps {
    /// The computer that is asked, if there is one
    pub(super) fn host(&self, service: Service) -> Option<String> {
        search::host(match service {
            Service::Search => &self.sources.search,
            Service::Routes => &self.route_server,
        })
    }

    /// That the settings can also allow it for the server that there is now
    pub(super) fn offer(&mut self, service: Service) {
        let host = self.host(service);
        let host = host.as_deref().map(|h| (h, tr!("Allowed")));
        self.settings.offer(service.key(), host, &self.out);
    }

    pub(super) fn wants(&mut self, wish: Wish) {
        self.wish = Some(wish);
        self.go_on();
    }

    /// Nobody wants to know it any more.
    pub(super) fn drop_wish(&mut self) {
        self.wish = None;
        self.close_consent();
    }

    pub(super) fn close_consent(&mut self) {
        if self.consent.take().is_some() {
            self.page(|page| page.remove("app-window", question::SHEET));
        }
    }

    /// Ask for what someone wants to know, or first whether that may be sent. This is the only place that
    /// sends anything about people.
    pub(super) fn go_on(&mut self) {
        self.close_consent();
        if self.waits() {
            return;
        }
        let Some(wish) = self.wish.take() else {
            return;
        };
        let about = match &wish {
            Wish::Search { text, .. } => About::Text(text.clone(), self.view_area().is_some()),
            Wish::What(_) => About::Point,
            Wish::Route => About::Route(self.stops().len()),
        };
        let mut consent = Consent {
            host: String::new(),
            about,
            shows_more: false,
        };
        let Some(host) = self.host(consent.service()) else {
            self.note = tr!("No server is set for this in the settings").into();
            return self.draw();
        };
        if self.settings.get(consent.service().key()) == host {
            return self.send(wish);
        }
        consent.host = host;
        self.page(|page| consent.ask(APP, page, true));
        self.consent = Some(consent);
        self.wish = Some(wish);
    }

    pub(super) fn send(&mut self, wish: Wish) {
        match wish {
            Wish::Search { text, end } => {
                self.chosen = None;
                self.asks_end = end;
                let area = self.view_area();
                let url = search::search_url(&self.sources.search, &text, area, &self.language);
                self.ask(Asked::Search(end), url, tr!("Searching…"));
            }
            Wish::What(place) => {
                self.leave();
                let url = search::reverse_url(&self.sources.search, place, &self.language);
                self.ask(Asked::What(place), url, tr!("Searching…"));
            }
            Wish::Route => {
                self.asks_about = self.stops();
                let places: Vec<Place> = self.asks_about.iter().map(|s| s.place).collect();
                if places.is_empty() {
                    return;
                }
                let url = web::route_url(&self.route_server, self.mode, &places);
                self.ask(Asked::Route, url, tr!("Getting directions…"));
            }
        }
    }

    pub(super) fn agree(&mut self) {
        let Some(consent) = &self.consent else {
            return;
        };
        let (key, host) = (consent.service().key(), consent.host.clone());
        self.settings.set(key, &host, &self.out);
        // If there is another server now, it asks again.
        self.go_on();
    }

    pub(super) fn refuse(&mut self) {
        self.drop_wish();
        self.note = tr!("Nothing was sent").into();
        self.draw();
    }

    pub(super) fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if (id, kind) == (question::SHEET, "configure") {
            self.page(|page| page.resize(id, props));
            return true;
        }
        match question::answer(kind, id, props) {
            Some(question::Answer::Yes) => self.agree(),
            Some(question::Answer::No) => self.refuse(),
            Some(question::Answer::More) => {
                if let Some(mut consent) = self.consent.take() {
                    consent.shows_more = !consent.shows_more;
                    self.page(|page| consent.ask(APP, page, false));
                    self.consent = Some(consent);
                }
            }
            None => return false,
        }
        true
    }
}
