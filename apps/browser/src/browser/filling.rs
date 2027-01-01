//! Passwords that are filled in.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::tr;

use super::{Asked, Browser, Entry, lines};
use crate::asks::Ask;
use crate::tab::Filling;
use crate::{address, keys, record};

impl Browser {
    /// Look for those of this website.
    pub(super) fn fill(&mut self, t: u64, seat: &str) {
        let Some(tab) = self.tabs.get(&t).filter(|tab| tab.view.is_some()) else {
            return;
        };
        let window = format!("{}:w-{}", self.client, tab.window);
        let site = address::site(&tab.url).to_owned();
        let props = [val("parent", window), val("who", tr!("Browser"))];
        tracing::debug!("looking for passwords of {site}");
        self.request(
            "unlock",
            "passwords:all",
            &props,
            Asked::Unlock(t, seat.to_owned()),
        );
    }

    pub(super) fn found(&mut self, t: u64, props: &[Prop], seat: &str) {
        let Some(url) = self.tabs.get(&t).map(|tab| tab.url.clone()) else {
            return;
        };
        let [ids, titles, names, urls] =
            ["ids", "titles", "usernames", "urls"].map(|name| lines(props, name));
        let all = ids.iter().zip(&titles).zip(names.iter().zip(&urls));
        let fits =
            all.filter(|((id, _), (_, entry))| !id.is_empty() && address::is_for(entry, &url));
        let entry = |((id, title), (name, _)): ((&&str, &&str), (&&str, &&str))| Entry {
            id: (*id).into(),
            name: (*name).into(),
            title: (*title).into(),
            page: url.clone(),
        };
        self.entries = fits.map(entry).collect();
        match self.entries.len() {
            0 => self.wonder(
                t,
                Ask::Note(tr!(
                    "No passwords saved for {site}",
                    site = address::site(&url)
                )),
            ),
            1 => self.use_entry(t, 0),
            _ => {
                let mut at = vec![val("at", format!("spot-{t}"))];
                at.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.put_spot_at_caret(t);
                self.page(|page| {
                    page.put_with("popup", &format!("entries-{t}"), &at, |page| {
                        for (i, entry) in self.entries.iter().enumerate() {
                            let label = if entry.name.is_empty() {
                                &entry.title
                            } else {
                                &entry.name
                            };
                            page.put(
                                "menu-item",
                                &format!("entry-{i}-{t}"),
                                &[val("label", &**label)],
                            );
                        }
                    });
                });
            }
        }
    }

    pub(super) fn use_entry(&mut self, t: u64, at: usize) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let Some(Entry { id, name, page, .. }) = self.entries.get(at) else {
            return;
        };
        if address::parts(&tab.url) != address::parts(page) {
            // The page has gone somewhere else while the menu was open.
            return;
        }
        if tab.is_secret() {
            let props = [val("id", &**id), val("field", "password")];
            let asked = Asked::Secret(t, page.clone());
            return self.request("secret", "passwords:all", &props, asked);
        }
        if !tab.takes_text() {
            return self.wonder(
                t,
                Ask::Note(tr!("Select the user name or password field first").into()),
            );
        }
        // It takes the place of what was there. The password goes into the next field, if that is for one.
        self.view(t, "view_select_all", record! {});
        self.type_text(t, name, 0, 0);
        for is_down in [true, false] {
            let tab_key = [val("key", "Tab"), val("code", "Tab")];
            let id = self.next + 1;
            self.view(
                t,
                "view_enqueue_key_event",
                record! { input_id: id, event: keys::key(is_down, &tab_key) },
            );
            self.next = id;
        }
        let (entry, page) = (id.clone(), page.clone());
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.filling = Some(Filling {
                entry,
                page,
                since: Instant::now(),
            });
        }
    }

    /// Goes on once the field for the password has the focus.
    pub(super) fn go_on_filling(&mut self, t: u64) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        if tab
            .filling
            .as_ref()
            .is_some_and(|f| f.since.elapsed() > Duration::from_secs(2))
        {
            tab.filling = None;
        }
        if tab.is_secret()
            && let Some(filling) = tab.filling.take()
        {
            let props = [val("id", filling.entry), val("field", "password")];
            let asked = Asked::Secret(t, filling.page);
            self.request("secret", "passwords:all", &props, asked);
        }
    }

    pub(super) fn type_text(&self, t: u64, text: &str, before: i32, after: i32) {
        self.view(
            t,
            "view_commit_text_from_input_method",
            record! { text: text, replacement_start: -before, replacement_length: before + after },
        );
    }
}
