//! All icons that there are, in groups, and finding some of them.

use std::collections::{BTreeMap, HashMap};

use byo_kit::localized::source;
use byo_kit::{find, types};
use byo_kit::{tr, tr_later, tr_now, trc_later};

/// Where icons are from. Each has names of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Set {
    Symbols,
    Material,
    Fluent,
    Theme,
    Kinds,
    Apps,
    /// Pictures in a folder that someone has opened. They have a path instead of a name.
    Files,
}

/// Those that the icon daemon knows
pub const ASKED: [Set; 6] = [
    Set::Symbols,
    Set::Material,
    Set::Fluent,
    Set::Theme,
    Set::Kinds,
    Set::Apps,
];
const ALL: [Set; 7] = [
    Set::Symbols,
    Set::Material,
    Set::Fluent,
    Set::Theme,
    Set::Kinds,
    Set::Apps,
    Set::Files,
];

/// Groups that aren't folders of a theme
pub const MISSING: &str = "missing";
const SYMBOLIC: &str = "symbolic";

impl Set {
    /// What it is called in requests, and in front of names
    pub fn key(self) -> &'static str {
        match self {
            Self::Symbols => "sf",
            Self::Material => "md",
            Self::Fluent => "fluent",
            Self::Theme => "fd",
            Self::Kinds => "mime",
            Self::Apps => "app",
            Self::Files => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Symbols => tr!("Symbols"),
            Self::Material => "Material Symbols", // Not translated
            Self::Fluent => "Fluent Icons",       // Not translated
            Self::Theme => tr!("Icon Theme"),
            Self::Kinds => tr!("File Types"),
            Self::Apps => tr!("Apps"),
            Self::Files => tr!("Folder"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub set: Set,
    /// Without the prefix, or the path of a file
    pub name: String,
    groups: Vec<String>,
    /// Which themes have it, as places in the list of those
    themes: Vec<usize>,
    /// Other names to find it by
    others: String,
}

impl Icon {
    pub fn file(path: String, group: String) -> Self {
        let groups = (!group.is_empty()).then_some(group);
        Self {
            set: Set::Files,
            name: path,
            groups: groups.into_iter().collect(),
            themes: Vec::new(),
            others: String::new(),
        }
    }

    /// As in the `name` of an `icon`
    pub fn full(&self) -> String {
        match self.set {
            Set::Files => self.name.clone(),
            set => format!("{}:{}", set.key(), self.name),
        }
    }

    /// What people see
    pub fn label(&self) -> &str {
        match self.set {
            Set::Files => self.name.rsplit('/').next().unwrap_or(&self.name),
            _ => &self.name,
        }
    }
}

/// Words that say what a symbol is about. One with several of them is in several groups.
const TOPICS: &[(&str, &str)] = &[
    (
        tr_later!("Arrows"),
        "arrow arrows arrowshape arrowtriangle chevron return",
    ),
    (
        tr_later!("Communication"),
        "message bubble phone envelope video mic quote teletype antenna megaphone paperplane",
    ),
    (
        tr_later!("Devices"),
        "desktopcomputer pc laptopcomputer display tv printer scanner keyboard computermouse \
         headphones earbuds hifispeaker externaldrive internaldrive opticaldiscdrive cpu memorychip \
         camera server watch ipad iphone macbook macmini gamecontroller webcam faxmachine sdcard \
         simcard battery cable powerplug",
    ),
    (
        // Translators: A group of symbols, such as a pencil and scissors
        tr_later!("Editing"),
        "pencil scissors paintbrush paintpalette eraser lasso crop wand eyedropper highlighter \
         slider ruler scribble selection",
    ),
    (
        tr_later!("Files and Folders"),
        "doc document folder tray archivebox book books bookmark clipboard paperclip newspaper note \
         magazine",
    ),
    (
        trc_later!("medicine", "Health"),
        "heart cross pills staroflife stethoscope bandage lungs facemask bed syringe medical ivfluid",
    ),
    (
        // Translators: A category of symbols: houses, furniture and so on
        trc_later!("house", "Home"),
        "house lightbulb lamp door window chair sofa sink shower bathtub toilet fan curtains blinds \
         washer dryer oven stove refrigerator spigot key lock",
    ),
    (
        tr_later!("Media"),
        "play pause stop record playpause backward forward shuffle repeat speaker music waveform \
         film photo goforward gobackward guitars pianokeys",
    ),
    (
        tr_later!("Money and Shopping"),
        "cart bag basket creditcard giftcard banknote dollarsign eurosign sterlingsign yensign \
         bitcoinsign tag purchased wallet gift storefront",
    ),
    (
        tr_later!("Nature"),
        "leaf tree mountain bird ant ladybug hare tortoise pawprint fish cat dog lizard carrot flame \
         drop bolt atom globe fossil teddybear",
    ),
    (
        tr_later!("symbols", "People"),
        "person figure hand eye eyes face mouth nose ear brain eyebrow mustache hands",
    ),
    (
        tr_later!("Text"),
        "text textformat list bold italic underline strikethrough character increase decrease \
              paragraphsign textbox abc number",
    ),
    (
        // Translators: A category of icons, such as clocks and calendars
        tr_later!("noun", "Time"),
        "clock timer stopwatch alarm calendar hourglass metronome",
    ),
    (
        // Translators: A category of icons, such as cars and trains
        tr_later!("Transport"),
        "car bus tram train airplane ferry bicycle scooter sailboat fuelpump truck \
         motorcycle parkingsign road map mappin location signpost",
    ),
    (
        tr_later!("Weather"),
        "sun moon cloud wind snowflake tornado hurricane thermometer humidity umbrella rainbow \
         tropicalstorm sparkles aqi",
    ),
];

const LETTERS: &str = tr_later!("Letters and Numbers");
const SHAPES: &str = tr_later!("Shapes");

/// What `square.dashed.fill` and the like consist of
const SHAPE_WORDS: &str = "circle square rectangle triangle diamond hexagon pentagon octagon oval capsule \
                           seal shield rhombus app cube pyramid cylinder cone fill dashed dotted portrait \
                           inset filled bottomhalf tophalf lefthalf righthalf half slash split on grid";

/// The groups of a symbol
fn topics(name: &str) -> Vec<String> {
    let parts: Vec<&str> = name.split('.').collect();
    let is_letter = |part: &str| {
        let is_number = part.bytes().all(|b| b.is_ascii_digit());
        is_number || part.chars().count() == 1
    };
    if parts.first().is_some_and(|p| !p.is_empty() && is_letter(p)) {
        return vec![LETTERS.to_owned()];
    }
    let is_in = |words: &str, part: &str| words.split_whitespace().any(|w| w == part);
    if parts.iter().all(|p| is_in(SHAPE_WORDS, p)) {
        return vec![SHAPES.to_owned()];
    }
    let topics = TOPICS.iter();
    let topics = topics.filter(|(_, words)| parts.iter().any(|p| is_in(words, p)));
    topics.map(|(topic, _)| source(topic).to_owned()).collect()
}

/// What a group is called
fn label_of(set: Set, group: &str) -> String {
    let known = match (set, group) {
        (Set::Files, _) => return group.to_owned(),
        (Set::Symbols, _) => {
            let topic = TOPICS.iter().find(|(topic, _)| source(topic) == group);
            tr_now!(topic.map_or(group, |t| t.0))
        }
        (_, SYMBOLIC) => tr!("Single Color"),
        (Set::Theme, "mimetypes") => tr!("File Types"),
        (Set::Theme, "ui") => tr!("Interface Elements"),
        // Translators: Icons of faces, such as smileys
        (Set::Theme, "emotes") => tr!("Faces"),
        (Set::Kinds, "image") => tr!("Images"),
        (Set::Kinds, "font") => tr!("Fonts"),
        (Set::Kinds, "model") => tr!("3D models"),
        (Set::Kinds, "application") => tr!("App Documents"),
        (Set::Kinds, "inode") => tr!("Folders and Devices"),
        (Set::Kinds, "places") => tr!("Special Folders"),
        (Set::Kinds, "x-content") => tr!("Disks and Cards"),
        _ => {
            let mut chars = group.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string());
            return first.unwrap_or_default() + chars.as_str();
        }
    };
    known.to_owned()
}

/// Which icons are shown: all, a set, or a group of one
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub set: Option<Set>,
    pub group: Option<String>,
}

impl Choice {
    pub fn all() -> Self {
        Self {
            set: None,
            group: None,
        }
    }

    pub fn set(set: Set) -> Self {
        Self {
            set: Some(set),
            group: None,
        }
    }
}

/// A line at the side
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub choice: Choice,
    pub count: usize,
}

#[derive(Default)]
pub struct Catalog {
    /// By set, and then by name
    icons: Vec<Icon>,
    /// The themes of each set
    themes: HashMap<&'static str, Vec<String>>,
    /// The one that people have chosen
    pub theme: String,
    /// Where each is, by its whole name
    places: HashMap<String, usize>,
    rows: Vec<Row>,
}

impl Catalog {
    pub fn get(&self, at: usize) -> Option<&Icon> {
        self.icons.get(at)
    }

    pub fn place(&self, full: &str) -> Option<usize> {
        self.places.get(full).copied()
    }

    pub fn by_name(&self, full: &str) -> Option<&Icon> {
        self.get(self.place(full)?)
    }

    pub fn has(&self, set: Set) -> bool {
        self.icons.iter().any(|i| i.set == set)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row_of(&self, choice: &Choice) -> Option<usize> {
        self.rows.iter().position(|r| r.choice == *choice)
    }

    /// What the daemon says about a set: a line for each icon, with tabs in it
    pub fn read(&mut self, set: Set, text: &str, themes: Vec<String>) {
        let icons = text.lines().filter_map(|line| {
            let mut parts = line.split('\t');
            let name = parts.next().filter(|n| !n.is_empty())?;
            let mut groups: Vec<String> = match set {
                Set::Symbols => topics(name),
                _ => {
                    let groups = parts.next().unwrap_or_default().split(' ');
                    groups
                        .filter(|g| !g.is_empty())
                        .map(str::to_owned)
                        .collect()
                }
            };
            if set == Set::Theme && name.ends_with("-symbolic") {
                groups = vec![SYMBOLIC.to_owned()];
            }
            let numbers = line.split('\t').nth(2).unwrap_or_default().split(' ');
            let others = byo_symbols::equivalents(&format!("{}:{name}", set.key()));
            Some(Icon {
                set,
                name: name.to_owned(),
                groups,
                themes: numbers.filter_map(|n| n.parse().ok()).collect(),
                others: others.join(" "),
            })
        });
        let icons = icons.collect();
        self.themes.insert(set.key(), themes);
        self.replace(set, icons);
    }

    /// Have these in a set.
    pub fn replace(&mut self, set: Set, mut icons: Vec<Icon>) {
        self.icons.retain(|i| i.set != set);
        icons.sort_by(|a, b| find::compare_names(&a.name, &b.name));
        self.icons.append(&mut icons);
        self.icons.sort_by_key(|i| i.set);
        let names = self.icons.iter().enumerate();
        self.places = names.map(|(at, icon)| (icon.full(), at)).collect();
        self.rows = self.make_rows();
    }

    /// Whether the chosen theme doesn't have it, but another one that is looked in
    pub fn is_missing(&self, icon: &Icon) -> bool {
        let themes = self.themes.get(icon.set.key());
        let own = themes.and_then(|all| all.iter().position(|t| *t == self.theme));
        // Kinds of files always have some icon, and those in files are in no theme.
        let is_named = matches!(icon.set, Set::Symbols | Set::Theme);
        is_named && !own.is_some_and(|own| icon.themes.contains(&own))
    }

    /// The themes that are looked in for it, and whether they have it
    pub fn themes_of(&self, icon: &Icon) -> Vec<(&str, bool)> {
        let themes = self.themes.get(icon.set.key()).into_iter().flatten();
        let themes = themes.enumerate();
        themes
            .map(|(i, theme)| (theme.as_str(), icon.themes.contains(&i)))
            .collect()
    }

    /// Have them in another language.
    pub fn translate(&mut self) {
        self.rows = self.make_rows();
    }

    fn make_rows(&self) -> Vec<Row> {
        let mut rows = vec![Row {
            label: tr!("All Icons").to_owned(),
            choice: Choice::all(),
            count: self.icons.len(),
        }];
        for set in ALL {
            let icons = || self.icons.iter().filter(|i| i.set == set);
            let count = icons().count();
            if count == 0 {
                continue;
            }
            rows.push(Row {
                label: set.label().to_owned(),
                choice: Choice::set(set),
                count,
            });
            let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
            for group in icons().flat_map(|i| &i.groups) {
                *groups.entry(group).or_default() += 1;
            }
            let row = |group: &str, label: String, count| Row {
                label,
                choice: Choice {
                    set: Some(set),
                    group: Some(group.to_owned()),
                },
                count,
            };
            let all = groups.into_iter();
            let mut all: Vec<_> = all.map(|(g, n)| row(g, label_of(set, g), n)).collect();
            all.sort_by(|a, b| find::compare_names(&a.label, &b.label));
            rows.append(&mut all);
            let missing = icons().filter(|i| self.is_missing(i)).count();
            if missing > 0 {
                rows.push(row(
                    MISSING,
                    tr!("Not in {theme}", theme = self.theme),
                    missing,
                ));
            }
        }
        rows
    }

    fn is_in(&self, icon: &Icon, choice: &Choice) -> bool {
        choice.set.is_none_or(|set| set == icon.set)
            && choice.group.as_ref().is_none_or(|group| match &**group {
                MISSING if icon.set != Set::Files => self.is_missing(icon),
                group => icon.groups.iter().any(|g| g == group),
            })
    }

    /// The places of those that fit, the best first if someone searches for something
    pub fn find(&self, choice: &Choice, text: &str) -> Vec<usize> {
        // A whole name can be pasted.
        let text = text.trim();
        let (set, text) = match text.split_once(':') {
            Some((key, rest)) => match ASKED.iter().find(|s| s.key() == key) {
                Some(set) => (Some(*set), rest),
                None => (None, text),
            },
            None => (None, text),
        };
        let choice = match set {
            Some(set) if choice.set != Some(set) => Choice::set(set),
            _ => choice.clone(),
        };
        let icons = self.icons.iter().enumerate();
        let icons = icons.filter(|(_, icon)| self.is_in(icon, &choice));
        if text.is_empty() {
            return icons.map(|(at, _)| at).collect();
        }
        let ranked = icons.filter_map(|(at, icon)| {
            let texts = [icon.label(), &icon.others];
            let count = if icon.others.is_empty() { 1 } else { 2 };
            Some((find::rank(&texts[..count], text)?, at))
        });
        let mut ranked: Vec<_> = ranked.collect();
        ranked.sort_by_key(|(rank, at)| (std::cmp::Reverse(*rank), *at));
        ranked.into_iter().map(|(_, at)| at).collect()
    }

    /// Names in other sets that mean the same, and whether there are such icons
    pub fn equivalents(&self, icon: &Icon) -> Vec<(String, bool)> {
        let is_there = |name: &str| self.places.contains_key(name);
        let known = byo_symbols::equivalents(&icon.full());
        let mut all: Vec<_> = known.into_iter().map(|n| (n, true)).collect();
        // These follow from the name, so they are only told if there are some.
        let mut guess = |name: String| {
            if is_there(&name) && !all.iter().any(|(n, _)| *n == name) {
                all.push((name, true));
            }
        };
        match icon.set {
            Set::Theme => {
                guess(match icon.name.strip_suffix("-symbolic") {
                    Some(name) => format!("fd:{name}"),
                    None => format!("fd:{}-symbolic", icon.name),
                });
                if let Some(kind) = types::folder_with(&icon.name) {
                    guess(format!("mime:{kind}"));
                }
                guess(format!("mime:{}", icon.name.replacen('-', "/", 1)));
            }
            Set::Kinds => {
                let names = types::icons_of(&icon.name);
                names.iter().for_each(|n| guess(format!("fd:{n}")));
            }
            _ => {}
        }
        all.iter_mut().for_each(|(name, has)| *has = is_there(name));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let mut all = Catalog {
            theme: "Nudge".into(),
            ..Catalog::default()
        };
        let symbols = "arrow.left\t\t0\ndoc.on.doc\t\t0\n1.circle\t\t0\nsquare.fill\t\t0";
        all.read(Set::Symbols, symbols, vec!["Nudge".into()]);
        let theme = "edit-copy\tactions\t0 1\nedit-copy-symbolic\tactions\t1\n\
                     go-previous\tactions apps\t1\nimage-png\tmimetypes\t0";
        all.read(Set::Theme, theme, vec!["Nudge".into(), "Adwaita".into()]);
        all.read(Set::Kinds, "image/png\timage\t0", vec!["Nudge".into()]);
        all
    }

    fn names(all: &Catalog, choice: &Choice, text: &str) -> Vec<String> {
        let found = all.find(choice, text);
        found
            .iter()
            .map(|at| all.get(*at).unwrap().full())
            .collect()
    }

    #[test]
    fn groups() {
        let all = catalog();
        let rows: Vec<_> = all.rows().iter().map(|r| (&*r.label, r.count)).collect();
        assert_eq!(
            rows,
            [
                ("All Icons", 9),
                ("Symbols", 4),
                ("Arrows", 1),
                ("Files and Folders", 1),
                ("Letters and Numbers", 1),
                ("Shapes", 1),
                ("Icon Theme", 4),
                ("Actions", 2),
                ("Apps", 1),
                ("File Types", 1),
                ("Single Color", 1),
                ("Not in Nudge", 2),
                ("File Types", 1),
                ("Images", 1),
            ]
        );
        let missing = Choice {
            set: Some(Set::Theme),
            group: Some(MISSING.into()),
        };
        assert_eq!(
            names(&all, &missing, ""),
            ["fd:edit-copy-symbolic", "fd:go-previous"]
        );
        assert_eq!(all.row_of(&missing), Some(11));
        let copy = all.by_name("fd:go-previous").unwrap();
        assert_eq!(all.themes_of(copy), [("Nudge", false), ("Adwaita", true)]);
    }

    #[test]
    fn searching() {
        let all = catalog();
        let find = |text| names(&all, &Choice::all(), text);
        assert_eq!(find("left arrow")[0], "sf:arrow.left");
        // The symbol is found by what it is called elsewhere.
        assert_eq!(
            find("edit-copy"),
            ["fd:edit-copy", "fd:edit-copy-symbolic", "sf:doc.on.doc"]
        );
        assert_eq!(find("sf:doc"), ["sf:doc.on.doc"]);
        assert!(find("nothing like that").is_empty());
        let theme = Choice::set(Set::Theme);
        assert_eq!(names(&all, &theme, "sf:doc"), ["sf:doc.on.doc"]);
        assert_eq!(names(&all, &theme, "arrow"), ["fd:go-previous"]);
    }

    #[test]
    fn what_symbols_are_about() {
        assert_eq!(topics("a.circle"), [LETTERS]);
        assert_eq!(topics("square.lefthalf.filled"), [SHAPES]);
        assert_eq!(
            topics("folder.badge.person.crop"),
            ["Editing", "Files and Folders", "People"]
        );
        assert!(topics("something").is_empty());
    }

    #[test]
    fn the_same_elsewhere() {
        let all = catalog();
        let of = |name: &str| all.equivalents(all.by_name(name).unwrap());
        assert!(of("sf:doc.on.doc").contains(&("fd:edit-copy".into(), true)));
        assert!(of("fd:edit-copy").contains(&("fd:edit-copy-symbolic".into(), true)));
        assert_eq!(of("fd:image-png"), [("mime:image/png".into(), true)]);
        assert_eq!(of("mime:image/png"), [("fd:image-png".into(), true)]);
        assert_eq!(of("sf:1.circle"), [("md:counter_1".into(), false)]);
    }
}
