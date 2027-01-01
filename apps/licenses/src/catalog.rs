//! All that there is to see, and which of it is seen: filters that work together, and how many there are for each.

use std::collections::HashMap;
use std::path::PathBuf;

use byo_kit::find::{compare_names, simplify};
use byo_kit::{tr, trc};

use crate::data::{Group, Shipped};
use crate::spdx::{self, Kind};
use crate::{holders, texts};

/// Where something is from
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Code,
    Art,
    Data,
    Extra,
    Debian,
    Homebrew,
    Pacman,
    Alpine,
}

impl Source {
    pub const ALL: [Self; 8] = [
        Self::Code,
        Self::Art,
        Self::Data,
        Self::Extra,
        Self::Debian,
        Self::Homebrew,
        Self::Pacman,
        Self::Alpine,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Code => trc!("programming", "Code"),
            Self::Art => tr!("Fonts and Images"),
            Self::Data => tr!("Data"),
            Self::Extra => tr!("Optional Software"),
            Self::Debian => tr!("Debian Packages"),
            Self::Homebrew => "Homebrew",
            Self::Pacman => "Pacman",
            Self::Alpine => tr!("Alpine Packages"),
        }
    }

    /// For addresses
    pub fn key(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Art => "art",
            Self::Data => "data",
            Self::Extra => "extra",
            Self::Debian => "debian",
            Self::Homebrew => "homebrew",
            Self::Pacman => "pacman",
            Self::Alpine => "alpine",
        }
    }

    pub fn is_shipped(self) -> bool {
        matches!(self, Self::Code | Self::Art | Self::Data | Self::Extra)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// A place in the texts that we ship
    Shipped(usize),
    File(PathBuf),
    /// The usual text of a license
    Usual(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub label: String,
    pub from: Origin,
    /// The same for all that have this text
    pub hash: u64,
}

/// Something with a license
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub source: Source,
    pub name: String,
    pub version: String,
    /// An expression, what the package says instead, or nothing
    pub license: String,
    /// The package doesn't say it, but its text looks like it.
    pub is_guess: bool,
    pub kind: Kind,
    /// All licenses in the expression
    pub ids: Vec<String>,
    pub holders: Vec<String>,
    pub homepage: String,
    pub summary: String,
    pub note: String,
    pub texts: Vec<Text>,
    /// Those of our programs that it is in
    pub programs: Vec<usize>,
    /// What each name of `holders` is found by
    keys: Vec<String>,
    /// All words that it can be found by
    words: String,
}

impl Package {
    pub fn new(source: Source, name: &str) -> Self {
        Self {
            source,
            name: name.to_owned(),
            version: String::new(),
            license: String::new(),
            is_guess: false,
            kind: Kind::Other,
            ids: Vec::new(),
            holders: Vec::new(),
            homepage: String::new(),
            summary: String::new(),
            note: String::new(),
            texts: Vec::new(),
            programs: Vec::new(),
            keys: Vec::new(),
            words: String::new(),
        }
    }

    pub fn set_license(&mut self, license: &str, is_guess: bool) {
        license.trim().clone_into(&mut self.license);
        self.is_guess = is_guess;
        let parsed = spdx::parse(license).filter(|_| !is_guess);
        (self.kind, self.ids) = match parsed {
            Some(all) => (all.kind(), all.ids()),
            // Whether later versions count can't be seen in a text, so the names stay as they are.
            None if is_guess => {
                let ids: Vec<_> = license.split(" AND ").map(str::to_owned).collect();
                let known = ids.iter().map(|id| spdx::kind_of(id));
                let known = known.filter(|k| *k != Kind::Other).max();
                (known.unwrap_or(Kind::Other), ids)
            }
            None if self.license.is_empty() => (Kind::Other, Vec::new()),
            None => (spdx::kind_of(&self.license), vec![self.license.clone()]),
        };
    }

    pub fn set_holders(&mut self, names: Vec<String>) {
        let mut all: Vec<(String, String)> = Vec::new();
        let mut known = std::collections::HashSet::new();
        for name in names {
            let key = holders::key(&name);
            if !key.is_empty() && known.insert(key.clone()) {
                all.push((key, name));
            }
        }
        (self.keys, self.holders) = all.into_iter().unzip();
    }

    /// The usual texts, for something that has none of its own
    pub fn add_usual_texts(&mut self) {
        let names = self.ids.iter().flat_map(|id| texts::standard_names(id));
        for name in names.collect::<Vec<_>>() {
            if self.texts.iter().any(|t| t.from == Origin::Usual(name)) {
                continue;
            }
            let text = texts::standard(name).unwrap_or_default();
            self.texts.push(Text {
                label: tr!("{name} (standard text)", name),
                from: Origin::Usual(name),
                hash: texts::hash(text),
            });
        }
    }

    fn index(&mut self) {
        let parts = [&self.name, &self.license, &self.summary, &self.version];
        let mut words = parts.map(String::as_str).join("\n");
        for holder in &self.holders {
            words.push('\n');
            words.push_str(holder);
        }
        self.words = simplify(&words);
    }
}

/// One of the places at the side. Only one counts at a time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Everything,
    /// All that BYO/OS comes with
    Shipped,
    /// All that was installed on this computer
    Computer,
    Source(Source),
    /// One of our programs
    Program(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum License {
    Kind(Kind),
    Id(String),
}

/// What is shown. All parts count together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub place: Place,
    pub license: Option<License>,
    /// The key of a name
    pub holder: Option<String>,
    pub text: String,
}

/// A part of a filter
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facet {
    Place,
    License,
    Holder,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.place == Place::Everything && self.license.is_none() && self.holder.is_none()
    }

    fn has_place(&self, package: &Package) -> bool {
        match self.place {
            Place::Everything => true,
            Place::Shipped => package.source.is_shipped(),
            Place::Computer => !package.source.is_shipped(),
            Place::Source(source) => package.source == source,
            Place::Program(program) => package.programs.contains(&program),
        }
    }

    fn has_license(&self, package: &Package) -> bool {
        match &self.license {
            None => true,
            Some(License::Kind(kind)) => package.kind == *kind,
            Some(License::Id(id)) => package.ids.contains(id),
        }
    }

    fn has_holder(&self, package: &Package) -> bool {
        let is_it = |key: &String| package.keys.contains(key);
        self.holder.as_ref().is_none_or(is_it)
    }

    /// Whether something is shown, or would be without one part of the filter
    fn has(&self, package: &Package, words: &[String], without: Option<Facet>) -> bool {
        (without == Some(Facet::Place) || self.has_place(package))
            && (without == Some(Facet::License) || self.has_license(package))
            && (without == Some(Facet::Holder) || self.has_holder(package))
            && words.iter().all(|w| package.words.contains(w))
    }

    fn words(&self) -> Vec<String> {
        let text = simplify(&self.text);
        text.split_whitespace().map(str::to_owned).collect()
    }
}

/// How many there would be if someone chose something else in one part of the filter
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub everything: usize,
    pub shipped: usize,
    pub computer: usize,
    pub sources: Vec<(Source, usize)>,
    /// One for each of our programs
    pub programs: Vec<usize>,
    /// Those that there are, in the order of [`Kind::ALL`]
    pub kinds: Vec<(Kind, usize)>,
    /// The most common come first.
    pub ids: Vec<(String, usize)>,
    /// Their keys. The most common come first.
    pub holders: Vec<(String, usize)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub name: String,
    pub label: String,
    pub app_id: String,
    pub version: String,
}

#[derive(Default)]
pub struct Catalog {
    /// By name
    packages: Vec<Package>,
    pub programs: Vec<Program>,
    pub copyright: String,
    texts: Vec<String>,
    /// How many have a text, by its hash
    users: HashMap<u64, usize>,
    /// How often each holder is written in which way
    names: HashMap<String, HashMap<String, usize>>,
    /// The one of these that is shown
    best: HashMap<String, String>,
}

fn by_count(counts: HashMap<&str, usize>) -> Vec<(String, usize)> {
    let mut all: Vec<_> = counts.into_iter().map(|(k, n)| (k.to_owned(), n)).collect();
    all.sort_by(|(a, m), (b, n)| n.cmp(m).then_with(|| a.cmp(b)));
    all
}

impl Catalog {
    pub fn add(&mut self, new: Vec<Package>) {
        for mut package in new {
            package.index();
            let mut hashes: Vec<_> = package.texts.iter().map(|t| t.hash).collect();
            hashes.sort_unstable();
            hashes.dedup();
            for hash in hashes {
                *self.users.entry(hash).or_default() += 1;
            }
            for (key, name) in package.keys.iter().zip(&package.holders) {
                let ways = self.names.entry(key.clone()).or_default();
                *ways.entry(name.clone()).or_default() += 1;
                let best = ways.iter().max_by_key(|(name, n)| (**n, *name));
                let best = best.map(|(name, _)| name.clone());
                self.best.insert(key.clone(), best.unwrap_or_default());
            }
            self.packages.push(package);
        }
        self.packages.sort_by(|a, b| {
            let order = compare_names(&a.name, &b.name);
            order.then_with(|| compare_names(&a.version, &b.version))
        });
    }

    /// Take what we ship. `find` looks for a download, by its path in the user's folder.
    pub fn add_shipped(&mut self, shipped: Shipped, find: impl Fn(&str) -> Option<PathBuf>) {
        // Looking for names in a text takes a moment, and many have the same.
        let names: Vec<_> = shipped.texts.iter().map(|t| holders::of_text(t)).collect();
        let hashes: Vec<_> = shipped.texts.iter().map(|t| texts::hash(t)).collect();
        let mut programs = vec![Vec::new(); shipped.items.len()];
        for (i, program) in shipped.programs.iter().enumerate() {
            for item in &program.items {
                programs[*item].push(i);
            }
        }
        let mut packages = Vec::new();
        for (item, programs) in shipped.items.into_iter().zip(programs) {
            let source = match item.group {
                Group::Code => Source::Code,
                Group::Art => Source::Art,
                Group::Data => Source::Data,
                Group::Extra => Source::Extra,
            };
            let mut package = Package::new(source, &item.name);
            package.set_license(&item.license, false);
            let mut found: Vec<String> = Vec::new();
            for (label, at) in item.texts {
                found.extend(names[at].iter().cloned());
                package.texts.push(Text {
                    label,
                    from: Origin::Shipped(at),
                    hash: hashes[at],
                });
            }
            let files: Vec<_> = item.downloads.iter().map(|d| (d, find(d))).collect();
            if files.first().is_some_and(|(_, file)| file.is_none()) {
                continue;
            }
            for file in files.into_iter().filter_map(|(_, file)| file) {
                if let Some((text, names)) = crate::installed::text_of(&file, None) {
                    package.texts.push(text);
                    found.extend(names);
                }
            }
            if found.is_empty() {
                found = item.authors;
            }
            package.set_holders(found);
            package.version = item.version;
            package.homepage = item.homepage;
            package.summary = item.summary;
            package.note = item.note;
            package.programs = programs;
            packages.push(package);
        }
        self.programs = shipped
            .programs
            .into_iter()
            .map(|p| Program {
                name: p.name,
                label: p.label,
                app_id: p.app_id,
                version: p.version,
            })
            .collect();
        self.copyright = shipped.project.copyright;
        self.texts = shipped.texts;
        self.add(packages);
    }

    /// Take what we ship from a catalog that has only that, and keep what is installed.
    pub fn replace_shipped(&mut self, new: Self) {
        let old = std::mem::replace(self, new);
        let installed = old.packages.into_iter().filter(|p| !p.source.is_shipped());
        self.add(installed.collect());
    }

    pub fn len(&self) -> usize {
        self.packages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    pub fn get(&self, at: usize) -> Option<&Package> {
        self.packages.get(at)
    }

    /// The place of something that was seen before. Places change if there is more.
    pub fn place_of(&self, source: Source, name: &str, version: &str) -> Option<usize> {
        let is_it = |p: &Package| p.source == source && p.name == name && p.version == version;
        self.packages.iter().position(is_it)
    }

    /// How a holder is written most often
    pub fn holder<'a>(&'a self, key: &'a str) -> &'a str {
        self.best.get(key).map_or(key, String::as_str)
    }

    pub fn users(&self, text: &Text) -> usize {
        self.users.get(&text.hash).copied().unwrap_or(0)
    }

    pub fn shipped_text(&self, at: usize) -> &str {
        self.texts.get(at).map_or("", String::as_str)
    }

    /// The program of an app
    pub fn program(&self, app_id: &str) -> Option<usize> {
        let is_it = |p: &Program| !app_id.is_empty() && p.app_id == app_id;
        self.programs.iter().position(is_it)
    }

    /// Places of all that a filter lets through, by name. Those with the text in their name come first.
    pub fn find(&self, filter: &Filter) -> Vec<usize> {
        let words = filter.words();
        let all = self.packages.iter().enumerate();
        let mut found: Vec<usize> = all
            .filter(|(_, p)| filter.has(p, &words, None))
            .map(|(i, _)| i)
            .collect();
        if let Some(first) = words.first() {
            found.sort_by_key(|at| {
                let name = simplify(&self.packages[*at].name);
                match name.find(first.as_str()) {
                    Some(0) if name.len() == first.len() => 0,
                    Some(0) => 1,
                    Some(_) => 2,
                    None => 3,
                }
            });
        }
        found
    }

    pub fn counts(&self, filter: &Filter) -> Counts {
        let words = filter.words();
        let without = |facet| {
            let all = self.packages.iter();
            all.filter(|p| filter.has(p, &words, Some(facet)))
                .collect::<Vec<_>>()
        };
        let places = without(Facet::Place);
        let mut programs = vec![0; self.programs.len()];
        for at in places.iter().flat_map(|p| &p.programs) {
            programs[*at] += 1;
        }
        let of = |source: Source| places.iter().filter(|p| p.source == source).count();
        let sources = Source::ALL.map(|s| (s, of(s)));
        let sources: Vec<_> = sources.into_iter().filter(|(_, n)| *n > 0).collect();
        let shipped = places.iter().filter(|p| p.source.is_shipped()).count();

        let licensed = without(Facet::License);
        let of = |kind: Kind| licensed.iter().filter(|p| p.kind == kind).count();
        let kinds = Kind::ALL.map(|k| (k, of(k)));
        let kinds = kinds.into_iter().filter(|(_, n)| *n > 0).collect();
        let mut ids: HashMap<&str, usize> = HashMap::new();
        for id in licensed.iter().flat_map(|p| &p.ids) {
            *ids.entry(id).or_default() += 1;
        }

        let mut holders: HashMap<&str, usize> = HashMap::new();
        let held = without(Facet::Holder);
        for key in held.iter().flat_map(|p| &p.keys) {
            *holders.entry(key).or_default() += 1;
        }
        Counts {
            everything: places.len(),
            shipped,
            computer: places.len() - shipped,
            sources,
            programs,
            kinds,
            ids: by_count(ids),
            holders: by_count(holders),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(source: Source, name: &str, license: &str, holders: &[&str]) -> Package {
        let mut package = Package::new(source, name);
        package.set_license(license, false);
        package.set_holders(holders.iter().map(|h| (*h).to_owned()).collect());
        package
    }

    fn catalog() -> Catalog {
        let mut all = Catalog::default();
        all.add(vec![
            package(
                Source::Code,
                "zebra",
                "MIT OR Apache-2.0",
                &["Ana Lima", "Google Inc."],
            ),
            package(Source::Code, "alpha", "MIT", &["Google, Inc"]),
            package(Source::Art, "font", "OFL-1.1", &["Google Inc."]),
            package(
                Source::Debian,
                "bash",
                "GPL-3.0-or-later",
                &["Free Software Foundation"],
            ),
            package(
                Source::Debian,
                "nano",
                "GPL-3.0-or-later AND MIT",
                &["Ana Lima"],
            ),
            package(Source::Debian, "strange", "", &[]),
        ]);
        all
    }

    fn names(all: &Catalog, filter: &Filter) -> Vec<String> {
        let found = all.find(filter).into_iter();
        found.map(|at| all.get(at).unwrap().name.clone()).collect()
    }

    #[test]
    fn filters_work_together() {
        let all = catalog();
        let mut filter = Filter::default();
        assert_eq!(
            names(&all, &filter),
            ["alpha", "bash", "font", "nano", "strange", "zebra"]
        );
        filter.license = Some(License::Id("MIT".into()));
        assert_eq!(names(&all, &filter), ["alpha", "nano", "zebra"]);
        filter.holder = Some(holders::key("Ana Lima"));
        assert_eq!(names(&all, &filter), ["nano", "zebra"]);
        filter.place = Place::Shipped;
        assert_eq!(names(&all, &filter), ["zebra"]);
        filter.text = "alpha".into();
        assert!(names(&all, &filter).is_empty());
        filter.place = Place::Everything;
        filter.holder = None;
        filter.license = Some(License::Kind(Kind::Copyleft));
        filter.text = String::new();
        assert_eq!(names(&all, &filter), ["bash", "nano"]);
        filter.license = Some(License::Kind(Kind::Other));
        assert_eq!(names(&all, &filter), ["strange"]);
        assert!(!filter.is_empty() && Filter::default().is_empty());
    }

    #[test]
    fn searching() {
        let all = catalog();
        let find = |text: &str| {
            let filter = Filter {
                text: text.into(),
                ..Filter::default()
            };
            names(&all, &filter)
        };
        assert_eq!(find("google"), ["alpha", "font", "zebra"]);
        assert_eq!(find("MIT lima"), ["nano", "zebra"]);
        // The name counts more than the rest.
        assert_eq!(find("an"), ["nano", "strange", "zebra"]);
        assert!(find("nothing").is_empty());
    }

    #[test]
    fn counts_are_about_what_one_would_get() {
        let all = catalog();
        let filter = Filter {
            license: Some(License::Id("MIT".into())),
            place: Place::Source(Source::Code),
            ..Filter::default()
        };
        let counts = all.counts(&filter);
        // In other places, with the same license
        assert_eq!(
            (counts.everything, counts.shipped, counts.computer),
            (3, 2, 1)
        );
        assert_eq!(counts.sources, [(Source::Code, 2), (Source::Debian, 1)]);
        // With other licenses, in the same place
        assert_eq!(counts.kinds, [(Kind::Permissive, 2)]);
        assert_eq!(
            counts.ids,
            [("MIT".to_owned(), 2), ("Apache-2.0".to_owned(), 1)]
        );
        assert_eq!(
            counts.holders,
            [("googleinc".to_owned(), 2), ("analima".to_owned(), 1)]
        );
        // Each number is right.
        for (id, count) in &all.counts(&Filter::default()).ids {
            let filter = Filter {
                license: Some(License::Id(id.clone())),
                ..Filter::default()
            };
            assert_eq!(all.find(&filter).len(), *count, "{id}");
        }
    }

    #[test]
    fn holders_have_the_most_common_name() {
        let all = catalog();
        assert_eq!(all.holder("googleinc"), "Google Inc.");
        assert_eq!(all.holder("nobody"), "nobody");
    }

    #[test]
    fn what_we_ship() {
        use crate::data::{Item, Program as InFile};
        let text = "Copyright 2020 Ana Lima\n\nDo what you want.\n";
        let item = |name: &str, text: Option<usize>| Item {
            name: name.into(),
            license: "MIT".into(),
            authors: vec!["Bo Ek".into()],
            texts: text.map(|t| ("MIT".to_owned(), t)).into_iter().collect(),
            ..Item::default()
        };
        let download = Item {
            downloads: vec!["byo/none.txt".into()],
            ..item("download", None)
        };
        let shipped = Shipped {
            items: vec![
                item("one", Some(0)),
                item("two", Some(0)),
                item("three", None),
                download,
            ],
            programs: vec![InFile {
                name: "byo-x".into(),
                app_id: "org.byo.X".into(),
                items: vec![0, 2],
                ..InFile::default()
            }],
            texts: vec![text.into()],
            ..Shipped::default()
        };
        let mut all = Catalog::default();
        all.add(vec![package(Source::Debian, "bash", "MIT", &[])]);
        all.add_shipped(shipped, |_| None);
        assert_eq!(
            names(&all, &Filter::default()),
            ["bash", "one", "three", "two"]
        );
        let one = all.get(1).unwrap();
        assert_eq!(one.holders, ["Ana Lima"]);
        assert_eq!(all.users(&one.texts[0]), 2);
        assert_eq!(all.shipped_text(0), text);
        assert_eq!(all.get(2).unwrap().holders, ["Bo Ek"]);
        let filter = Filter {
            place: Place::Program(all.program("org.byo.X").unwrap()),
            ..Filter::default()
        };
        assert_eq!(names(&all, &filter), ["one", "three"]);
        all.replace_shipped(Catalog::default());
        assert_eq!(names(&all, &Filter::default()), ["bash"]);
    }

    #[test]
    fn a_guess_stays_one() {
        let mut package = Package::new(Source::Debian, "a");
        package.set_license("GPL-2.0 AND MIT", true);
        assert_eq!(package.ids, ["GPL-2.0", "MIT"]);
        assert_eq!(package.kind, Kind::Copyleft);
        package.set_license("custom license", false);
        assert_eq!(package.ids, ["custom license"]);
        package.set_license("", false);
        assert!(package.ids.is_empty() && package.kind == Kind::Other);
        package.set_license("GPL-2.0-only OR MIT", false);
        package.add_usual_texts();
        let labels: Vec<_> = package.texts.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["GPL-2.0 (standard text)", "MIT (standard text)"]);
    }
}
