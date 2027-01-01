//! What could be meant by what someone types into the address field.

use byo_kit::out::val;
use byo_kit::tr;

use super::{Asked, Browser, Guess};
use crate::wire::Value;
use crate::{address, record};

impl Browser {
    pub(super) fn focus_address(&mut self, n: u64, seat: &str) {
        let id = format!("address-{n}");
        let Some(window) = self.window(n) else {
            return;
        };
        window.is_addressing = true;
        if std::mem::take(&mut window.is_compact) {
            self.draw(n);
        }
        let mut all = vec![val("by", "all")];
        all.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.focus(&id, seat));
        self.page(|page| page.message("select", &id, &all));
    }

    /// What could be meant. The first one is what Enter does.
    pub(super) fn guess(&mut self, n: u64) {
        let Some(typed) = self.at(n).and_then(|w| w.typed.clone()) else {
            return;
        };
        let mut guesses = Vec::new();
        if !typed.trim().is_empty() {
            guesses.push(match address::meant(&typed) {
                Some(url) => Guess {
                    icon: "sf:globe fd:applications-internet",
                    label: address::show(&url),
                    note: tr!("Open website").into(),
                    url,
                },
                None => Guess {
                    icon: "sf:magnifyingglass fd:system-search",
                    label: typed.trim().to_owned(),
                    note: tr!("Search with {engine}", engine = self.search),
                    url: address::search(&self.search, &typed),
                },
            });
            for mark in self.places.suggest(&typed, 6) {
                if guesses
                    .iter()
                    .all(|g| address::show(&g.url) != address::show(&mark.url))
                {
                    let is_marked = self.places.is_marked(&mark.url);
                    let icon = if is_marked {
                        "sf:bookmark.fill fd:starred"
                    } else {
                        "sf:clock fd:document-open-recent"
                    };
                    let label = if mark.title.is_empty() {
                        address::show(&mark.url)
                    } else {
                        mark.title
                    };
                    guesses.push(Guess {
                        icon,
                        label,
                        note: address::show(&mark.url),
                        url: mark.url,
                    });
                }
            }
        }
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        // What is typed there goes to nobody until it is sent.
        if self.suggests
            && !is_private
            && address::meant(&typed).is_none()
            && typed.trim().len() > 1
        {
            let id = self.id();
            if let Some((old, _)) = self.guessing.replace((id, n)) {
                self.tell("stop_request", record! { request_id: old });
            }
            let query = typed.trim();
            self.tell("fetch_search_suggestions", record! { request_id: id, engine_name: self.search.as_str(), query: query, is_private: "No" });
        }
        // On a phone, they are as wide as the window.
        let is_new = self
            .at(n)
            .is_some_and(|w| w.guesses.is_empty() && !w.is_phone)
            && !guesses.is_empty();
        if let Some(window) = self.window(n) {
            (window.guesses, window.guess) = (guesses, 0);
        }
        if is_new {
            for name in ["body", "address-box"] {
                self.request(
                    "measure",
                    &format!("{name}-{n}"),
                    &[],
                    Asked::Place(n, name),
                );
            }
        }
        self.draw(n);
    }

    /// The search engine has answered.
    pub(super) fn suggested(&mut self, value: &Value) {
        let Some((_, n)) = self
            .guessing
            .take_if(|(id, _)| *id == value.get("request_id").id())
        else {
            return;
        };
        let search = self.search.clone();
        let Value::Bytes(body) = value.get("body") else {
            return;
        };
        let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let Some(window) = self.window(n).filter(|w| !w.guesses.is_empty()) else {
            return;
        };
        let words = body[1]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| w.as_str());
        for word in words.take(5) {
            let label = byo_kit::out::clean(word, 200);
            if window.guesses.iter().all(|g| g.label != label) {
                let url = address::search(&search, &label);
                window.guesses.push(Guess {
                    icon: "sf:magnifyingglass fd:system-search",
                    label,
                    note: String::new(),
                    url,
                });
            }
        }
        self.draw(n);
    }

    pub(super) fn take(&mut self, n: u64, at: usize, seat: &str) {
        let url = self
            .at(n)
            .and_then(|w| w.guesses.get(at))
            .map(|g| g.url.clone());
        let (Some(url), Some(t)) = (url, self.front(n)) else {
            return;
        };
        self.view(
            t,
            "view_set_next_history_visit_transition",
            record! { transition: "Omnibox" },
        );
        self.go(t, &url);
        self.focus_page(t, seat);
    }

    /// Put back what was there, as if nobody had typed anything.
    pub(super) fn leave_address(&mut self, n: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        window.guesses.clear();
        if let Some(typed) = window.typed.take() {
            // The field only takes what is new.
            let id = format!("address-{n}");
            self.page(|page| page.patch("text-field", &id, &[val("value", typed)]));
            if let Some(window) = self.window(n) {
                window.parts.bar.clear();
                window.parts.foot.clear();
                window.address = "\u{0}".into();
            }
        }
        self.draw(n);
    }
}
