//! The tabs at the bottom of a `navigation-view` on a phone, which are made from the `source-list` in its
//! sidebar. See “Tabs at the bottom” in `CONTROLS.md`.

use std::io;

use byo::protocol::Prop;

use crate::bars::Em;
use crate::forms::{class, text};
use byo_kit::tr;

/// How many entries have a tab. If there are more, the last tab shows all of them.
pub const MOST: usize = 5;

/// How high the bar is, without what covers the bottom of the screen
const HEIGHT: &str = "49px";

/// The parts of tabs begin like this, with the index of the entry after it, or [`MORE`].
pub const PART: &str = "tab";
const MORE: &str = "more";

/// What one can go to
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub index: usize,
    pub label: String,
    pub icon: String,
    /// Something new, such as how many messages
    pub badge: String,
    /// How many things there are in it
    pub count: String,
}

/// What a source-list has
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entries {
    pub list: String,
    pub all: Vec<Entry>,
    /// There are more, which aren't good for a tab, as they are in others or can't be chosen now.
    pub has_others: bool,
    /// All that the app has are there.
    pub is_complete: bool,
    pub selected: Option<usize>,
}

/// Who says what a narrow `navigation-view` looks like
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Compact {
    #[default]
    Pages,
    Tabs,
    Auto,
}

impl Compact {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pages" => Some(Self::Pages),
            "tabs" => Some(Self::Tabs),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    /// What the setting says about an app: `tabs org.notes=pages`, where the first one is for all others. `names` are
    /// all that the app is known as.
    pub fn chosen(setting: &str, names: &[&str]) -> Option<Self> {
        let all = || setting.split([' ', ',', '\n']);
        let is_it = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let own = all().find_map(|entry| match entry.split_once('=')? {
            (name, value) if is_it(name) => Self::parse(value),
            _ => None,
        });
        own.or_else(|| all().find_map(Self::parse))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tabs {
    pub entries: Entries,
    /// The sidebar is there as a page.
    pub is_more: bool,
}

/// What one tab is
#[derive(Debug, PartialEq)]
pub enum Target {
    Entry(usize),
    More,
}

impl Tabs {
    /// Those that a list should have, if it can have some
    pub fn new(entries: Entries, compact: Compact) -> Option<Self> {
        let can = entries.is_complete && entries.all.len() > 1;
        let fits = !entries.has_others
            && entries.all.len() <= MOST
            && entries.all.iter().all(|e| !e.icon.is_empty());
        let wants = match compact {
            Compact::Pages => false,
            Compact::Tabs => true,
            Compact::Auto => fits,
        };
        (can && wants).then_some(Self {
            entries,
            is_more: false,
        })
    }

    fn has_more(&self) -> bool {
        self.entries.has_others || self.entries.all.len() > MOST
    }

    /// The entries that have a tab
    fn shown(&self) -> &[Entry] {
        let most = if self.has_more() { MOST - 1 } else { MOST };
        &self.entries.all[..self.entries.all.len().min(most)]
    }

    /// Whether what is selected has a tab
    pub fn has_selected(&self) -> bool {
        let selected = self.entries.selected;
        self.shown().iter().any(|e| Some(e.index) == selected)
    }

    /// Whether the sidebar is there instead of the content
    pub fn shows_side(&self) -> bool {
        self.is_more || self.entries.selected.is_none()
    }

    pub fn target(part: &str) -> Option<Target> {
        match part.strip_prefix(PART)? {
            MORE => Some(Target::More),
            index => index.parse().ok().map(Target::Entry),
        }
    }

    /// Classes for a page that ends above the bar
    pub fn page() -> String {
        format!("absolute left-0 top-0 w-full bottom-safe-offset-[{HEIGHT}]")
    }

    /// What kind of object the bar is
    pub fn kind(is_native: bool) -> &'static str {
        if is_native { "native" } else { "view" }
    }

    /// That of the platform, which says what was chosen with its `!change`
    fn draw_native(&self, em: &mut Em, prefix: &str) -> io::Result<()> {
        let more = self.has_more().then(more_entry);
        let all: Vec<(String, &Entry)> = self
            .shown()
            .iter()
            .map(|entry| (entry.index.to_string(), entry))
            .chain(more.iter().map(|entry| (MORE.to_owned(), entry)))
            .collect();
        let lines = |line: &dyn Fn(&(String, &Entry)) -> String| {
            all.iter().map(line).collect::<Vec<_>>().join("\n")
        };
        let badge = |entry: &Entry| match (&*entry.badge, &*entry.count) {
            ("", "0") => String::new(),
            ("", count) => count.to_owned(),
            (badge, _) => badge.to_owned(),
        };
        let selected = self.entries.selected.filter(|_| !self.shows_side());
        let value = match selected.filter(|_| self.has_selected()) {
            Some(index) => index.to_string(),
            None if self.has_more() => MORE.to_owned(),
            None => String::new(),
        };
        let props = [
            class("absolute left-0 bottom-0 w-full"),
            Prop::val("widget", "tab-bar"),
            Prop::val(
                "options",
                lines(&|(name, entry)| format!("{name}={}", entry.label)),
            ),
            Prop::val("icons", lines(&|(_, entry)| entry.icon.clone())),
            Prop::val("badges", lines(&|(_, entry)| badge(entry))),
            Prop::val("value", value),
        ];
        em.upsert("native", &format!("{prefix}-tabs"), &props)
    }

    /// Which one someone has chosen in that of the platform
    pub fn chosen_in(value: &str) -> Option<Target> {
        match value {
            MORE => Some(Target::More),
            index => index.parse().ok().map(Target::Entry),
        }
    }

    pub fn draw(&self, em: &mut Em, prefix: &str, is_native: bool) -> io::Result<()> {
        if is_native {
            return self.draw_native(em, prefix);
        }
        let part = |name: &str| format!("{prefix}-{name}");
        let look = format!(
            "absolute left-0 bottom-0 w-full h-safe-bottom-offset-[{HEIGHT}] pb-safe px-safe \
             flex flex-row items-stretch skin-bottom-bar"
        );
        em.upsert_with("view", &part("tabs"), &[class(look)], |em| {
            let shows_side = self.shows_side();
            for entry in self.shown() {
                let is_selected = !shows_side && self.entries.selected == Some(entry.index);
                draw_tab(em, prefix, &entry.index.to_string(), entry, is_selected)?;
            }
            if self.has_more() {
                let more = more_entry();
                let is_selected = shows_side || !self.has_selected();
                draw_tab(em, prefix, MORE, &more, is_selected)?;
            }
            Ok(())
        })
    }
}

/// The last tab, for all that there is no space for
fn more_entry() -> Entry {
    Entry {
        index: 0,
        label: tr!("More").to_owned(),
        icon: "sf:ellipsis.circle fd:view-more-symbolic fd:view-more".to_owned(),
        badge: String::new(),
        count: String::new(),
    }
}

fn draw_tab(
    em: &mut Em,
    prefix: &str,
    name: &str,
    entry: &Entry,
    is_selected: bool,
) -> io::Result<()> {
    let part = |what: &str| format!("{prefix}-{PART}{name}{what}");
    let skin = match is_selected {
        true => "skin-bottom-bar-item skin-bottom-bar-item-selected",
        false => "skin-bottom-bar-item",
    };
    let props = [
        class(format!(
            "relative flex flex-1 min-w-0 flex-col items-center justify-center gap-[2px] {skin}"
        )),
        Prop::val("events", "click"),
        Prop::val("aria-label", entry.label.clone()),
    ];
    em.upsert_with("view", &part(""), &props, |em| {
        let icon = match entry.icon.as_str() {
            "" => "sf:circle.fill fd:folder",
            icon => icon,
        };
        let (color, faint) = match is_selected {
            true => ("text-accent", ""),
            false => ("text-fg-muted", "opacity-60"),
        };
        let look = "relative flex pointer-events-none";
        em.upsert_with("view", &part("-pic"), &[class(look)], |em| {
            let mut props = vec![
                Prop::val("name", icon.to_owned()),
                Prop::val("size", "24"),
                class(faint),
            ];
            props.extend(is_selected.then(|| Prop::flag("accent")));
            em.upsert("icon", &part("-icon"), &props)?;
            let (what, look, words) = match (&*entry.badge, &*entry.count) {
                ("", "" | "0") => return Ok(()),
                ("", count) => (count, "bg-control", "text-fg-muted"),
                (badge, _) => (badge, "bg-accent", "text-on-accent"),
            };
            let look = format!(
                "absolute start-[16px] top-[-4px] h-4 min-w-4 px-1 rounded-full flex items-center \
                 justify-center {look}"
            );
            em.upsert_with("view", &part("-badge"), &[class(look)], |em| {
                let look = format!("text-[10px] {words}");
                text(em, &part("-badge-text"), what, &look)
            })
        })?;
        let look = format!(
            "w-full px-0.5 text-[10px] text-center truncate {color} \
             pointer-events-none"
        );
        text(em, &part("-label"), &entry.label, &look)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(count: usize) -> Entries {
        let entry = |index| Entry {
            index,
            label: format!("L{index}"),
            icon: "sf:star".to_owned(),
            badge: String::new(),
            count: String::new(),
        };
        Entries {
            list: "a:l".to_owned(),
            all: (0..count).map(entry).collect(),
            has_others: false,
            is_complete: true,
            selected: Some(0),
        }
    }

    #[test]
    fn who_decides() {
        let setting = "org.byo.Notes=tabs mail=pages\nmaps=what";
        let notes = ["notes", "org.byo.Notes"];
        assert_eq!(Compact::chosen(setting, &notes), Some(Compact::Tabs));
        assert_eq!(Compact::chosen(setting, &["mail"]), Some(Compact::Pages));
        assert_eq!(Compact::chosen(setting, &["maps"]), None);
        assert_eq!(Compact::chosen("", &notes), None);
        let all = "tabs mail=pages";
        assert_eq!(Compact::chosen(all, &["maps"]), Some(Compact::Tabs));
        assert_eq!(Compact::chosen(all, &["mail"]), Some(Compact::Pages));
    }

    #[test]
    fn which_have_tabs() {
        let tabs = |count, compact| Tabs::new(entries(count), compact);
        assert!(tabs(5, Compact::Pages).is_none());
        let five = tabs(5, Compact::Auto).unwrap();
        assert!(!five.has_more() && five.shown().len() == 5);
        assert!(tabs(6, Compact::Auto).is_none());
        let six = tabs(6, Compact::Tabs).unwrap();
        assert!(six.has_more() && six.shown().len() == 4);
        // One alone leads nowhere.
        assert!(tabs(1, Compact::Tabs).is_none());
        let mut some = entries(3);
        some.is_complete = false;
        assert!(Tabs::new(some, Compact::Tabs).is_none());
        let mut some = entries(3);
        some.all[1].icon.clear();
        assert!(Tabs::new(some, Compact::Auto).is_none());
    }

    #[test]
    fn parts() {
        assert_eq!(Tabs::target("tab3"), Some(Target::Entry(3)));
        assert_eq!(Tabs::target("tabmore"), Some(Target::More));
        assert_eq!(Tabs::target("tabs"), None);
        assert_eq!(Tabs::target("back"), None);
    }
}
