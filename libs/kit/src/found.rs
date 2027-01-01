//! What `search-all` of `byo-search` finds in files, apps and on other devices, see `services/search/SEARCH.md`

use byo::Prop;
use serde_json::Value;

use crate::out::val;
use crate::props::get;
use crate::{here, tr_later};

/// More than that in one answer isn't looked at.
const MOST: usize = 500;

/// Something that was found. All of it is text from others: it is only for showing, except for `path`, `place` and `uri`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hit {
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub snippet: String,
    /// A file here
    pub path: String,
    /// One on another device
    pub place: String,
    /// What `app` opens
    pub uri: String,
    /// The ID of the only app that gets `uri`
    pub app: String,
    /// What its app or device is called
    pub label: String,
}

/// The lines of `results`. Those that nobody could open are left out.
pub fn read(props: &[Prop]) -> Vec<Hit> {
    let lines = get(props, "results").unwrap_or_default().lines();
    let read = |line: &str| {
        let all: Value = serde_json::from_str(line).ok()?;
        let of = |name: &str| {
            all.get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let thing = Hit {
            kind: of("kind"),
            title: of("title").replace(char::is_control, " "),
            detail: of("detail").replace(char::is_control, " "),
            snippet: of("snippet").replace(char::is_control, " "),
            path: of("path"),
            place: of("place"),
            uri: of("uri"),
            app: of("app"),
            label: of("label").replace(char::is_control, " "),
        };
        thing.can_open().then_some(thing)
    };
    lines.take(MOST).filter_map(read).collect()
}

/// What to ask `?more` with, if some haven't answered yet
pub fn more(props: &[Prop]) -> Option<String> {
    get(props, "more").map(str::to_owned)
}

/// What there is, and the headings, in their order. Everything else is a file.
const HEADINGS: [(&str, &str); 11] = [
    ("file", tr_later!("Files")),
    ("setting", tr_later!("Settings")),
    ("contact", tr_later!("Contacts")),
    // Translators: Events in a calendar
    ("event", tr_later!("Events")),
    ("reminder", tr_later!("Reminders")),
    ("mail", tr_later!("Mail")),
    ("message", tr_later!("Messages")),
    ("bookmark", tr_later!("Bookmarks")),
    ("history", tr_later!("History")),
    ("item", tr_later!("Other")),
    ("elsewhere", tr_later!("Other Devices")),
];

impl Hit {
    fn can_open(&self) -> bool {
        std::path::Path::new(&self.path).is_absolute()
            || self.place.starts_with("remote://")
            || !self.uri.is_empty()
    }

    /// The heading above those of its kind
    pub fn heading(&self) -> &'static str {
        here!().of(HEADINGS[self.order()].1)
    }

    /// Where its heading comes. That is always the same, so that people know where to look.
    pub fn order(&self) -> usize {
        let kind = match &*self.kind {
            _ if !self.place.is_empty() => "elsewhere",
            kind => kind,
        };
        HEADINGS.iter().position(|(k, _)| *k == kind).unwrap_or(0)
    }

    /// The name of an icon. Files here have one of their own.
    pub fn icon(&self) -> &'static str {
        match self.kind.as_str() {
            "folder" => "sf:folder fd:folder",
            "contact" => "sf:person.crop.circle fd:avatar-default",
            "event" => "sf:calendar fd:x-office-calendar",
            "reminder" => "sf:checklist fd:view-list-bullet",
            "mail" => "sf:envelope fd:mail-message",
            "message" => "sf:bubble.left fd:internet-chat",
            "bookmark" => "sf:bookmark fd:user-bookmarks",
            "history" => "sf:clock fd:document-open-recent",
            "setting" => "sf:gearshape fd:preferences-system",
            _ => "sf:doc fd:text-x-generic",
        }
    }

    /// The line below the title
    pub fn more(&self) -> String {
        let label = if self.place.is_empty() {
            ""
        } else {
            self.label.as_str()
        };
        let parts = [label, self.detail.as_str(), self.snippet.as_str()];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" — ")
    }

    /// `.used`, so that it comes first the next time
    pub fn used(&self, typed: &str) -> Vec<Prop> {
        let what = match (self.path.as_str(), self.place.as_str()) {
            ("", "") => val("uri", self.uri.as_str()),
            ("", place) => val("uri", place),
            (path, _) => val("path", path),
        };
        vec![what, val("text", typed)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_what_makes_sense() {
        let lines = "{\"kind\":\"mail\",\"title\":\"Hi\\nyou\",\"detail\":\"Ana\",\"uri\":\"byo-mail:message/a1-5\",\"app\":\"byo-mailbox\",\"score\":3.5}\n\
                     nonsense\n[1]\n{\"kind\":\"text\",\"title\":\"no way to open it\"}\n{\"kind\":\"text\",\"path\":\"relative\"}\n\
                     {\"kind\":\"text\",\"title\":\"a\",\"place\":\"remote://x/a\",\"label\":\"Laptop\",\"detail\":\"home\"}";
        let all = read(&[val("results", lines)]);
        assert_eq!(all.len(), 2);
        assert_eq!(
            (all[0].title.as_str(), all[0].heading()),
            ("Hi you", "Mail")
        );
        assert_eq!(
            (all[1].more().as_str(), all[1].heading()),
            ("Laptop — home", "Other Devices")
        );
        assert!(all[0].order() < all[1].order());
        assert_eq!(more(&[val("more", "17")]).as_deref(), Some("17"));
    }
}
