//! All settings as folders: domains, which are grouped if the starts of their names are the same, and the
//! tables in them.

use std::collections::{BTreeMap, HashSet};

use toml_edit::Value;

use crate::domain::{Domain, Path, read_path, show_path};
use crate::known;
use crate::value::{Look, keys, short};
use byo_kit::{tr, tr_later, tr_now, trn};

/// What the folder is called that everything is in
const ROOT: &str = tr_later!("Computer");

fn root() -> &'static str {
    tr_now!(ROOT)
}

pub type Domains = BTreeMap<String, Domain>;

/// Where something is
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Root,
    /// What the names of several domains begin with, such as `org.byo`
    Group(String),
    Domain(String),
    /// A key of a domain, which is a folder as well if it is a table
    Key(String, Path),
}

impl Place {
    pub fn domain(&self) -> Option<&str> {
        match self {
            Self::Domain(name) | Self::Key(name, _) => Some(name),
            _ => None,
        }
    }

    /// The table that it is
    pub fn path(&self) -> &[String] {
        match self {
            Self::Key(_, path) => path,
            _ => &[],
        }
    }

    pub fn key(domain: &str, path: &[String]) -> Self {
        match path {
            [] => Self::Domain(domain.to_owned()),
            path => Self::Key(domain.to_owned(), path.to_vec()),
        }
    }

    /// To paste it somewhere: `appearance.accent`
    pub fn written(&self) -> String {
        match self {
            Self::Root => root().to_owned(),
            Self::Group(name) | Self::Domain(name) => name.clone(),
            Self::Key(domain, path) => format!("{domain}.{}", show_path(path)),
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Root => root(),
            Self::Group(name) | Self::Domain(name) => name,
            Self::Key(_, path) => path.last().map_or("", String::as_str),
        }
    }

    /// What it is called in the folder `parent`, where the start of its name needn't be said again
    fn name_in(&self, parent: &Self) -> String {
        let name = self.name();
        let inner = match (self, parent) {
            (Self::Group(_) | Self::Domain(_), Self::Group(start) | Self::Domain(start)) => name
                .strip_prefix(start.as_str())
                .and_then(|n| n.strip_prefix('.')),
            _ => None,
        };
        inner.unwrap_or(name).to_owned()
    }
}

/// A line of the tree
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub place: Place,
    pub name: String,
    pub depth: usize,
    /// If there are folders in it
    pub is_open: Option<bool>,
}

/// A line of the table with what is in a folder
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub place: Place,
    pub name: String,
    pub look: Look,
    pub kind: &'static str,
    pub text: String,
    /// Whether someone has chosen it
    pub is_own: bool,
}

pub struct Tree<'a> {
    domains: &'a Domains,
    /// Those that are shown
    names: Vec<&'a str>,
    only_own: bool,
}

impl<'a> Tree<'a> {
    /// With `only_own`, there is only what someone has changed, and the domain that `place` is in.
    pub fn new(domains: &'a Domains, only_own: bool, place: &Place) -> Self {
        let is_shown = |d: &&Domain| {
            let has_own = d.own.is_some() || d.mistake.is_some();
            !only_own || has_own || place.domain() == Some(d.name.as_str())
        };
        let shown = domains.values().filter(is_shown);
        let mut names: Vec<&str> = shown.map(|d| d.name.as_str()).collect();
        names.sort_by_cached_key(|n| n.to_lowercase());
        Self {
            domains,
            names,
            only_own,
        }
    }

    fn inside(&self, group: &str) -> impl Iterator<Item = &'a str> {
        let start = format!("{group}.");
        let names = self.names.iter().copied();
        names.filter(move |n| n.starts_with(&start))
    }

    /// The domains and groups directly in a group, or at the top without one
    fn below(&self, group: Option<&str>) -> Vec<Place> {
        let start = group.map(|g| format!("{g}.")).unwrap_or_default();
        let mut all = Vec::new();
        for name in &self.names {
            let Some(rest) = name.strip_prefix(start.as_str()).filter(|r| !r.is_empty()) else {
                continue;
            };
            let part = rest.split('.').next().unwrap_or_default();
            let whole = format!("{start}{part}");
            let is_domain = self.names.contains(&whole.as_str());
            let count = self.inside(&whole).count() + usize::from(is_domain);
            let place = match (count, is_domain) {
                // A folder with only one in it would be in the way.
                (0 | 1, _) => Place::Domain((*name).to_owned()),
                _ if part.is_empty() => Place::Domain((*name).to_owned()),
                (_, true) => Place::Domain(whole),
                (_, false) => Place::Group(whole),
            };
            if !all.contains(&place) {
                all.push(place);
            }
        }
        all
    }

    /// The keys directly in a domain or table, and whether someone has chosen them
    fn keys(&self, place: &Place) -> Vec<(&'a str, &'a Value, bool)> {
        let Some(domain) = place.domain().and_then(|d| self.domains.get(d)) else {
            return Vec::new();
        };
        let path = place.path();
        let mut all: Vec<_> = if path.is_empty() {
            let entries = domain.entries.iter();
            let entries = entries.map(|e| {
                let path = std::slice::from_ref(&e.name);
                (e.name.as_str(), &e.value, domain.is_own(path))
            });
            entries.collect()
        } else {
            let is_own = domain.is_own(path);
            let table = domain.get(path).and_then(Value::as_inline_table);
            let keys = table.into_iter().flat_map(|t| t.iter());
            keys.map(|(name, value)| (name, value, is_own)).collect()
        };
        all.retain(|(_, _, is_own)| *is_own || !self.only_own);
        all.sort_by_cached_key(|(name, ..)| name.to_lowercase());
        all
    }

    fn key(place: &Place, name: &str) -> Place {
        let mut path = place.path().to_vec();
        path.push(name.to_owned());
        Place::key(place.domain().unwrap_or_default(), &path)
    }

    /// The domains and groups in a folder
    fn domains_in(&self, place: &Place) -> Vec<Place> {
        match place {
            Place::Root => self.below(None),
            Place::Group(name) | Place::Domain(name) => self.below(Some(name)),
            Place::Key(..) => Vec::new(),
        }
    }

    /// The folders in one
    pub fn folders(&self, place: &Place) -> Vec<Place> {
        let tables = self.keys(place).into_iter();
        let tables = tables.filter(|(_, value, _)| value.is_inline_table());
        let tables = tables.map(|(name, ..)| Self::key(place, name));
        tables.chain(self.domains_in(place)).collect()
    }

    /// The folders that something is in, from the root on, and itself
    pub fn trail(&self, place: &Place) -> Vec<Place> {
        let mut all = vec![Place::Root];
        let name = match place {
            Place::Root => return all,
            Place::Group(name) | Place::Domain(name) | Place::Key(name, _) => name.as_str(),
        };
        loop {
            let is_around = |p: &Place| {
                let rest = name.strip_prefix(p.name());
                rest.is_some_and(|r| r.is_empty() || r.starts_with('.'))
            };
            let inside = self.domains_in(&all[all.len() - 1]);
            let Some(next) = inside.into_iter().find(is_around) else {
                // One that isn't shown
                all.push(match place {
                    Place::Group(_) => place.clone(),
                    _ => Place::Domain(name.to_owned()),
                });
                break;
            };
            let is_last = next.name() == name;
            all.push(next);
            if is_last {
                break;
            }
        }
        let path = place.path();
        all.extend((1..=path.len()).map(|n| Place::key(name, &path[..n])));
        all
    }

    /// The folder that something is in
    pub fn parent(&self, place: &Place) -> Place {
        self.trail(place)
            .into_iter()
            .nth_back(1)
            .unwrap_or(Place::Root)
    }

    /// `Computer › org › byo › Notes › window`
    pub fn address(&self, place: &Place) -> String {
        let trail = self.trail(place);
        let mut names = vec![root().to_owned()];
        names.extend(trail.windows(2).map(|two| two[1].name_in(&two[0])));
        names.join(" › ")
    }

    /// Whether there is such a folder
    pub fn has(&self, place: &Place) -> bool {
        match place {
            Place::Root => true,
            Place::Group(name) => self.inside(name).nth(1).is_some(),
            Place::Domain(name) => self.domains.contains_key(name),
            Place::Key(name, path) => {
                let value = self.domains.get(name).and_then(|d| d.get(path));
                value.is_some_and(Value::is_inline_table)
            }
        }
    }

    /// All lines of the tree
    pub fn nodes(&self, open: &HashSet<Place>) -> Vec<Node> {
        let mut all = Vec::new();
        self.add_nodes(&mut all, Place::Root, root().to_owned(), 0, open);
        all
    }

    fn add_nodes(
        &self,
        all: &mut Vec<Node>,
        place: Place,
        name: String,
        depth: usize,
        open: &HashSet<Place>,
    ) {
        let inside = self.folders(&place);
        let is_open = (!inside.is_empty()).then(|| open.contains(&place));
        all.push(Node {
            place: place.clone(),
            name,
            depth,
            is_open,
        });
        if is_open == Some(true) {
            for inner in inside {
                let name = inner.name_in(&place);
                self.add_nodes(all, inner, name, depth + 1, open);
            }
        }
    }

    /// What is in a folder: keys, and then the domains
    pub fn lines(&self, place: &Place) -> Vec<Line> {
        let own = self.keys(place).into_iter().map(|(name, value, is_own)| {
            let look = Look::of(value);
            Line {
                place: Self::key(place, name),
                name: name.to_owned(),
                kind: look.label(),
                look,
                text: short(value),
                is_own,
            }
        });
        let domains = self.domains_in(place).into_iter().map(|inner| {
            let name = inner.name_in(place);
            let has_own = |name: &str| self.domains.get(name).is_some_and(|d| d.count() > 0);
            let (kind, text, is_own) = match &inner {
                Place::Group(group) => {
                    let number = self.inside(group).count();
                    let text = trn!("{count} domain", "{count} domains", number);
                    (tr!("Folder"), text, self.inside(group).any(has_own))
                }
                other => {
                    let domain = other.domain().unwrap_or_default();
                    let number = self.domains.get(domain).map_or(0, |d| d.entries.len());
                    let about = known::about(domain).map(str::to_owned);
                    let text = about.unwrap_or_else(|| keys(number));
                    // Translators: All settings of one app, not an internet domain
                    (tr!("Domain"), text, has_own(domain))
                }
            };
            Line {
                place: inner,
                name,
                look: Look::Folder,
                kind,
                text,
                is_own,
            }
        });
        own.chain(domains).collect()
    }

    /// What someone means with an address: `Computer › dock › edge`, `dock.edge.side` or `dock/edge`
    pub fn find(&self, text: &str) -> Option<Place> {
        let split = |by: &[char]| -> Path {
            let parts = text.split(by).map(str::trim);
            let parts = parts.filter(|p| !p.is_empty());
            parts.map(str::to_owned).collect()
        };
        let mut ways = vec![split(&['›']), split(&['/', '\\'])];
        ways.extend(read_path(text.trim()));
        ways.push(split(&['.']));
        ways.iter().find_map(|parts| self.find_parts(parts))
    }

    fn find_parts(&self, parts: &[String]) -> Option<Place> {
        let parts = match parts.split_first() {
            Some((first, rest)) if first.eq_ignore_ascii_case(ROOT) || first == root() => rest,
            _ => parts,
        };
        if parts.is_empty() {
            return Some(Place::Root);
        }
        // Names of domains have dots in them, so the longest one counts.
        for n in (1..=parts.len()).rev() {
            let name = parts[..n].join(".");
            let same = |d: &&Domain| d.name.eq_ignore_ascii_case(&name);
            let domain = self.domains.get(&name);
            let Some(domain) = domain.or_else(|| self.domains.values().find(same)) else {
                continue;
            };
            let rest = &parts[n..];
            // So can those of keys.
            let whole = vec![rest.join(".")];
            if rest.is_empty() || domain.get(rest).is_some() {
                return Some(Place::key(&domain.name, rest));
            } else if domain.get(&whole).is_some() {
                return Some(Place::key(&domain.name, &whole));
            }
        }
        let group = Place::Group(parts.join("."));
        self.has(&group).then_some(group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domains() -> Domains {
        let domain = |name: &str, own: &str| {
            let mut domain = Domain::new(name);
            domain.read(Some(own), "size = 48\n", "");
            (name.to_owned(), domain)
        };
        [
            domain("deck", "edge = { side = 'left', more = { a = 1 } }\n"),
            domain("org.byo.A", ""),
            domain("org.byo.B", "'x.y' = 1\n"),
            domain("org.gnome.C", ""),
            domain("com.example.D", ""),
        ]
        .into()
    }

    fn show(tree: &Tree, open: &[&str]) -> String {
        let open = open.iter().map(|text| tree.find(text).unwrap()).collect();
        let nodes = tree.nodes(&open).into_iter().map(|n| {
            let sign = match n.is_open {
                None => "",
                Some(true) => "-",
                Some(false) => "+",
            };
            format!("{}{sign}{}", " ".repeat(n.depth), n.name)
        });
        nodes.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn folders() {
        let domains = domains();
        let tree = Tree::new(&domains, false, &Place::Root);
        assert_eq!(show(&tree, &[]), "+Computer");
        // There is only one with `com`, so that is no folder.
        assert_eq!(
            show(&tree, &["", "org"]),
            "-Computer\n com.example.D\n +deck\n -org\n  +byo\n  gnome.C"
        );
        assert_eq!(
            show(&tree, &["", "deck", "deck.edge", "org", "org.byo"]),
            "-Computer\n com.example.D\n -deck\n  -edge\n   more\n -org\n  -byo\n   A\n   B\n  gnome.C"
        );
        let domain = |name: &str| (name.to_owned(), Domain::new(name));
        let both = [domain("a"), domain("a.b"), domain("..c"), domain("..d")].into();
        let tree = Tree::new(&both, false, &Place::Root);
        assert_eq!(show(&tree, &["", "a"]), "-Computer\n ..c\n ..d\n -a\n  b");
    }

    #[test]
    fn only_what_was_changed() {
        let mut domains = domains();
        domains.insert("new".into(), Domain::new("new"));
        let place = Place::Domain("deck".into());
        let tree = Tree::new(&domains, true, &place);
        assert!(!show(&tree, &[""]).contains("new"));
        let names = |place: &Place| {
            let lines = tree.lines(place).into_iter().map(|l| l.name);
            lines.collect::<Vec<_>>()
        };
        assert_eq!(names(&place), ["edge"]);
        let place = Place::Domain("new".into());
        assert!(show(&Tree::new(&domains, true, &place), &[""]).contains("new"));
        assert_eq!(tree.address(&place), "Computer › new");
    }

    #[test]
    fn what_is_in_them() {
        let domains = domains();
        let tree = Tree::new(&domains, false, &Place::Root);
        let show = |text: &str| {
            let lines = tree.lines(&tree.find(text).unwrap()).into_iter();
            let lines = lines.map(|l| format!("{} {} {} {}", l.name, l.kind, l.text, l.is_own));
            lines.collect::<Vec<_>>().join("\n")
        };
        assert_eq!(show("deck"), "edge Table 2 keys true\nsize Number 48 false");
        assert_eq!(
            show("deck.edge"),
            "more Table 1 key true\nside Text left true"
        );
        assert_eq!(
            show("org"),
            "byo Folder 2 domains true\ngnome.C Domain 1 key false"
        );
    }

    #[test]
    fn addresses() {
        let domains = domains();
        let tree = Tree::new(&domains, false, &Place::Root);
        let show = |text: &str| tree.find(text).map(|p| tree.address(&p));
        let side = Some("Computer › deck › edge › side".to_owned());
        for text in [
            "deck.edge.side",
            "Computer › deck › edge › side",
            "computer\\Deck\\edge\\side",
            " deck/edge/side ",
        ] {
            assert_eq!(show(text), side, "{text}");
        }
        assert_eq!(show("").as_deref(), Some("Computer"));
        assert_eq!(show("org.byo").as_deref(), Some("Computer › org › byo"));
        let key = Some("Computer › org › byo › B › x.y");
        assert_eq!(show("org.byo.B.x.y").as_deref(), key);
        assert_eq!(show("org.byo.B.\"x.y\"").as_deref(), key);
        assert_eq!(show("Computer › org › byo › B › x.y").as_deref(), key);
        assert_eq!(show("deck.nothing"), None);
        assert_eq!(show("nothing"), None);
        let place = tree.find("org.byo.B.x.y").unwrap();
        assert_eq!(place.written(), "org.byo.B.\"x.y\"");
        assert_eq!(tree.parent(&place), Place::Domain("org.byo.B".into()));
        assert_eq!(tree.parent(&Place::Root), Place::Root);
    }
}
