//! What is known about someone, and what a form about them has in it.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has};
use byo_kit::uri::{decode, encode};
use jiff::civil::Date;

/// Someone in the list
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// What they are sorted by
    pub sort: String,
    pub company: String,
    pub email: String,
    pub book: String,
    pub has_photo: bool,
}

impl Person {
    pub fn read_all(props: &[Prop]) -> Vec<Self> {
        let count = get(props, "count").and_then(|c| c.parse().ok());
        let column = |name: &str| get(props, name).unwrap_or_default().split('\n');
        let mut names = column("names");
        let mut sorts = column("sorts");
        let mut companies = column("companies");
        let mut emails = column("emails");
        let mut books = column("books");
        let mut photos = column("photos");
        let mut text = |i: usize| {
            let columns = [
                &mut names,
                &mut sorts,
                &mut companies,
                &mut emails,
                &mut books,
                &mut photos,
            ];
            let next = columns.into_iter().nth(i).and_then(Iterator::next);
            next.unwrap_or_default().to_owned()
        };
        let all = column("ids").take(count.unwrap_or(0));
        all.map(|id| Self {
            id: id.to_owned(),
            name: text(0),
            sort: text(1),
            company: text(2),
            email: text(3),
            book: text(4),
            has_photo: !text(5).is_empty(),
        })
        .collect()
    }

    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => "No name",
            _ => &self.name,
        }
    }
}

/// A line of the list
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Heading(String),
    /// Its place among everyone
    Person(usize),
    /// Those who are probably the same: which of the sets it is, and how many are in it
    Same(usize, usize),
}

/// The letter that someone is below
fn letter(sort: &str) -> String {
    let first = byo_kit::find::simplify(sort.trim()).chars().next();
    match first.filter(|c| c.is_alphabetic()) {
        Some(letter) => letter.to_uppercase().collect(),
        None => "#".to_owned(),
    }
}

/// Everyone who `is_shown`, with a heading for each letter if there is one
pub fn rows(people: &[Person], has_letters: bool, is_shown: impl Fn(&Person) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last = String::new();
    for (i, person) in people.iter().enumerate().filter(|(_, p)| is_shown(p)) {
        if has_letters {
            let letter = letter(&person.sort);
            // Names in other scripts may be in another order than their letters here.
            if letter != last {
                rows.push(Row::Heading(letter.clone()));
                last = letter;
            }
        }
        rows.push(Row::Person(i));
    }
    rows
}

/// A number or an address, with what it is for
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub label: String,
    pub value: String,
}

/// The parts of an address, in the order of the fields, and their places in the value
pub const PARTS: [(&str, usize); 6] = [
    ("Street", 2),
    ("Address line 2", 1),
    ("Postal code", 5),
    ("City", 3),
    ("Region", 4),
    ("Country", 6),
];

/// Kinds of entries, and what they are called
pub const KINDS: [(&str, &str); 4] = [
    ("phones", "Phone"),
    ("emails", "Email"),
    ("addresses", "Address"),
    ("urls", "Website"),
];

/// Names that are in every form, and those that are only there for who has them, or wants them
pub const NAMES: [(&str, &str, bool); 9] = [
    ("prefix", "Prefix", false),
    ("given", "First name", true),
    ("middle", "Middle name", false),
    ("family", "Last name", true),
    ("suffix", "Suffix", false),
    ("nickname", "Nickname", false),
    ("company", "Company", true),
    ("department", "Department", false),
    ("job", "Job title", false),
];

/// What entries of a kind can be for
pub fn labels(kind: &str) -> &'static [&'static str] {
    match kind {
        "phones" => &[
            "mobile",
            "home",
            "work",
            "work mobile",
            "iphone",
            "main",
            "home fax",
            "work fax",
            "pager",
            "car",
            "other",
        ],
        _ => &["home", "work", "other"],
    }
}

/// All about someone
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    /// Empty for someone new
    pub id: String,
    pub book: String,
    pub name: String,
    /// Their names, by those in `NAMES`
    pub names: Vec<(String, String)>,
    /// Numbers and addresses, in the order of `KINDS`
    pub entries: [Vec<Entry>; 4],
    pub birthday: String,
    pub notes: String,
    pub groups: Vec<String>,
    pub has_photo: bool,
    pub is_company: bool,
}

fn read_entries(text: &str) -> Vec<Entry> {
    let lines = text.lines().filter_map(|line| line.split_once('='));
    let read = |(label, value): (&str, &str)| Entry {
        label: decode(label),
        value: decode(value),
    };
    lines.map(read).collect()
}

fn show_entries(all: &[Entry]) -> String {
    let all = all.iter().filter(|e| !is_empty(&e.value));
    let show = |e: &Entry| {
        let label = encode(e.label.as_bytes());
        format!("{label}={}", encode(e.value.trim().as_bytes()))
    };
    all.map(show).collect::<Vec<_>>().join("\n")
}

/// Addresses without anything in them still have semicolons.
fn is_empty(value: &str) -> bool {
    value.chars().all(|c| c == ';' || c.is_whitespace())
}

impl Card {
    pub fn read(props: &[Prop]) -> Self {
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let groups = text("groups");
        Self {
            id: text("id"),
            book: text("book"),
            name: text("name"),
            names: NAMES
                .iter()
                .map(|(name, ..)| ((*name).to_owned(), text(name)))
                .collect(),
            entries: KINDS.map(|(kind, _)| read_entries(&text(kind))),
            birthday: text("birthday"),
            notes: text("notes"),
            groups: groups.lines().map(str::to_owned).collect(),
            has_photo: has(props, "photo"),
            is_company: has(props, "is-company"),
        }
    }

    /// The opposite, for `?put`. Only what is different from `old` is there, so that nothing is
    /// changed that someone else has changed in the meantime. Without that, it is everything.
    pub fn write(&self, old: Option<&Self>) -> Vec<Prop> {
        let mut props = Vec::new();
        let is_new = self.id.is_empty();
        let mut put = |name: &str, new: String, old: Option<String>| {
            if old.as_ref() != Some(&new) && !(is_new && new.is_empty()) {
                props.push(val(name, new));
            }
        };
        for (name, value) in &self.names {
            let old = old.map(|o| o.text(name).to_owned());
            put(name, value.trim().to_owned(), old);
        }
        for (i, (kind, _)) in KINDS.iter().enumerate() {
            let old = old.map(|o| show_entries(&o.entries[i]));
            put(kind, show_entries(&self.entries[i]), old);
        }
        let birthday = |c: &Self| c.birthday.clone();
        put("birthday", birthday(self), old.map(birthday));
        put("notes", self.notes.clone(), old.map(|o| o.notes.clone()));
        let groups = |c: &Self| c.groups.join("\n");
        put("groups", groups(self), old.map(groups));
        if !self.id.is_empty() {
            props.insert(0, val("id", &*self.id));
        }
        props
    }

    pub fn text(&self, name: &str) -> &str {
        let found = self.names.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
    }

    pub fn set_text(&mut self, name: &str, value: &str) {
        if let Some(found) = self.names.iter_mut().find(|(n, _)| n == name) {
            value.clone_into(&mut found.1);
        }
    }

    pub fn title(&self) -> String {
        match self.shown_name() {
            name if name.is_empty() => "No name".to_owned(),
            name => name,
        }
    }

    /// The name, or that of the company, or nothing
    pub fn shown_name(&self) -> String {
        let name = [self.text("given"), self.text("family")].join(" ");
        let all = [&*self.name, &*name, self.text("company")];
        let found = all.into_iter().find(|n| !n.trim().is_empty());
        found.map_or("", |n| n.trim()).to_owned()
    }

    /// Whether there is nothing in it that is worth keeping
    pub fn is_empty(&self) -> bool {
        let has_names = self.names.iter().any(|(_, v)| !v.trim().is_empty());
        let mut entries = self.entries.iter().flatten();
        let has_entries = entries.any(|e| !is_empty(&e.value));
        !has_names && !has_entries && self.notes.trim().is_empty() && self.birthday.is_empty()
    }

    /// Have an empty line at the end of each kind, where the next one can be written.
    pub fn add_lines(&mut self) {
        for (i, (kind, _)) in KINDS.iter().enumerate() {
            let entries = &mut self.entries[i];
            if entries.last().is_none_or(|e| !is_empty(&e.value)) {
                let used = |label: &&&str| entries.iter().any(|e| e.label == **label);
                let mut all = labels(kind).iter();
                let label = all.find(|l| !used(l)).unwrap_or(&"other");
                let label = (*label).to_owned();
                entries.push(Entry {
                    label,
                    value: String::new(),
                });
            }
        }
    }
}

// -- Addresses ------------------------------------------------------------------

/// The seven parts of an address
pub fn split_address(value: &str) -> Vec<String> {
    let mut parts: Vec<_> = value.split(';').map(decode).collect();
    parts.resize(7, String::new());
    parts
}

pub fn set_part(value: &str, part: usize, text: &str) -> String {
    let mut parts = split_address(value);
    if let Some(part) = parts.get_mut(part) {
        text.trim().clone_into(part);
    }
    let parts: Vec<_> = parts.iter().map(|p| encode(p.as_bytes())).collect();
    parts.join(";")
}

/// As it would be on a letter. The code is before the city in most of the world, but after it where
/// there is a region.
pub fn show_address(value: &str) -> Vec<String> {
    let parts = split_address(value);
    let [post_box, more, street, city, region, code, country] = &parts[..] else {
        return Vec::new();
    };
    let place = match region.trim().is_empty() {
        true => [&**code, city].join(" "),
        false => format!("{city}, {region} {code}"),
    };
    let lines = [&**street, more, post_box, &place, country];
    let lines = lines.iter().flat_map(|l| l.lines());
    let lines = lines.map(|l| l.trim().trim_matches(',').trim().to_owned());
    lines.filter(|l| !l.is_empty()).collect()
}

/// Where a click on something goes
pub fn url_of(kind: &str, value: &str) -> Option<String> {
    let value = value.trim();
    if is_empty(value) {
        return None;
    }
    match kind {
        "phones" => {
            let digits = |c: &char| c.is_ascii_digit() || matches!(c, '+' | '*' | '#');
            let number: String = value.chars().filter(digits).collect();
            (!number.is_empty()).then(|| format!("tel:{}", number.replace('#', "%23")))
        }
        "emails" => value.contains('@').then(|| {
            // An at sign and a plus are fine there, and easier to read.
            let address = encode(value.as_bytes());
            let address = address.replace("%40", "@").replace("%2B", "+");
            format!("mailto:{address}")
        }),
        "addresses" => {
            let text = show_address(value).join(", ");
            Some(format!("geo:0,0?q={}", encode(text.as_bytes())))
        }
        // Anything could be in a file from someone else, so only websites are opened.
        _ => {
            let low = value.to_lowercase();
            match low.starts_with("http://") || low.starts_with("https://") {
                true => Some(value.to_owned()),
                false => (!value.contains(':') && value.contains('.'))
                    .then(|| format!("https://{value}")),
            }
        }
    }
}

/// The same place on a website, if there is no app for maps
pub fn map_website(url: &str) -> Option<String> {
    let query = url.strip_prefix("geo:0,0?q=")?;
    Some(format!(
        "https://www.openstreetmap.org/search?query={query}"
    ))
}

// -- Birthdays ------------------------------------------------------------------

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A year, if it is known, a month and a day
fn day_of(birthday: &str) -> Option<(Option<i16>, i8, i8)> {
    if let Some(rest) = birthday.strip_prefix("--") {
        let (month, day) = rest.split_once('-')?;
        // The 29th of February is a day, too.
        let date = Date::new(2000, month.parse().ok()?, day.parse().ok()?).ok()?;
        return Some((None, date.month(), date.day()));
    }
    let date: Date = birthday.parse().ok()?;
    Some((Some(date.year()), date.month(), date.day()))
}

/// `12 April 1985`
pub fn show_birthday(birthday: &str) -> String {
    let Some((year, month, day)) = day_of(birthday) else {
        return birthday.to_owned();
    };
    let month = MONTHS[month as usize - 1];
    match year {
        Some(year) => format!("{day} {month} {year}"),
        None => format!("{day} {month}"),
    }
}

/// How old someone is
pub fn age(birthday: &str, today: Date) -> Option<i16> {
    let (year, month, day) = day_of(birthday)?;
    let is_before = (today.month(), today.day()) < (month, day);
    let age = today.year() - year? - i16::from(is_before);
    (0..150).contains(&age).then_some(age)
}

/// Read a day that someone writes, such as `12 April 1985`, `Apr 12`, `12.4.1985` or `1985-04-12`.
/// With slashes, the month comes first, if it can be one.
pub fn read_birthday(text: &str) -> Option<String> {
    let text = text.trim();
    if day_of(text).is_some() {
        return Some(text.to_owned());
    }
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|w| !w.is_empty()).collect();
    let month_of = |word: &str| {
        let low = word.to_lowercase();
        let is_it = |name: &&str| low.len() >= 3 && name.to_lowercase().starts_with(&low);
        MONTHS.iter().position(is_it).map(|m| m as i16 + 1)
    };
    let named: Vec<_> = words.iter().filter_map(|w| month_of(w)).collect();
    let is_number = |w: &&&str| w.starts_with(|c: char| c.is_ascii_digit());
    let numbers = words.iter().filter(is_number);
    let numbers: Option<Vec<i16>> = numbers
        .map(|w| w.trim_end_matches(char::is_alphabetic).parse().ok())
        .collect();
    let numbers = numbers?;
    if named.len() + numbers.len() != words.len() {
        return None;
    }
    let (day, month, year) = match (&named[..], &numbers[..]) {
        ([month], [day]) => (*day, *month, None),
        ([month], [day, year]) => (*day, *month, Some(*year)),
        ([], [a, b, rest @ ..]) if rest.len() < 2 => {
            let has_month_first = (text.contains('/') && *a <= 12) || *b > 12;
            let (day, month) = if has_month_first { (b, a) } else { (a, b) };
            (*day, *month, rest.first().copied())
        }
        _ => return None,
    };
    let (month, day) = (i8::try_from(month).ok()?, i8::try_from(day).ok()?);
    let Some(year) = year else {
        Date::new(2000, month, day).ok()?;
        return Some(format!("--{month:02}-{day:02}"));
    };
    // Nobody who is in address books was born in the year 85.
    let year = match year {
        0..=29 => year + 2000,
        30..=99 => year + 1900,
        _ => year,
    };
    Some(Date::new(year, month, day).ok()?.to_string())
}

/// Sets of items in lists, such as `0-2 7`
pub fn read_ranges(text: &str, count: usize) -> Vec<usize> {
    if text == "all" {
        return (0..count).collect();
    }
    let read = |part: &str| {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
        Some(from..to.saturating_add(1).min(count))
    };
    text.split_whitespace().filter_map(read).flatten().collect()
}

pub fn show_ranges(all: &[usize]) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for i in all {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == *i => *last = *i,
            _ => ranges.push((*i, *i)),
        }
    }
    let show = |(from, to): &(usize, usize)| match from == to {
        true => from.to_string(),
        false => format!("{from}-{to}"),
    };
    ranges.iter().map(show).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> Vec<Person> {
        Person::read_all(&[
            val("count", "4"),
            val("ids", "a\nb\nc\nd"),
            val("names", "3M\nÉva Ádám\nAna Ash\n"),
            val("sorts", "3M\nÁdám Éva\nAsh Ana\nzoe"),
            val("companies", "\n\nBakery\n"),
            val("emails", "\n\nana@example.org\n"),
            val("books", "x\nx\ny\ny"),
            val("photos", "\n\nyes\n"),
        ])
    }

    #[test]
    fn letters() {
        let people = people();
        assert!(people[2].has_photo && people[2].company == "Bakery");
        assert_eq!(people[3].title(), "No name");
        let heading = |l: &str| Row::Heading(l.into());
        let expected = [
            heading("#"),
            Row::Person(0),
            heading("A"),
            Row::Person(1),
            Row::Person(2),
            heading("Z"),
            Row::Person(3),
        ];
        assert_eq!(rows(&people, true, |_| true), expected);
        let expected = [Row::Person(2), Row::Person(3)];
        assert_eq!(rows(&people, false, |p| p.book == "y"), expected);
        assert!(Person::read_all(&[val("count", "0")]).is_empty());
    }

    #[test]
    fn only_what_is_different() {
        let old = Card::read(&[
            val("id", "a"),
            val("given", "Ana"),
            val("phones", "mobile=%2B351%2091\nBoat=22"),
            val("groups", "Family\nWork"),
            val("birthday", "1985-04-12"),
        ]);
        assert_eq!(old.entries[0][1].label, "Boat");
        assert_eq!(old.write(Some(&old)), [val("id", "a")]);
        let mut new = old.clone();
        new.add_lines();
        assert_eq!(new.entries[0][2].label, "home");
        assert_eq!(new.entries[1][0].label, "home");
        assert_eq!(new.write(Some(&old)), [val("id", "a")]);
        new.set_text("family", "Silva");
        new.entries[0][0].value.clear();
        let expected = [
            val("id", "a"),
            val("family", "Silva"),
            val("phones", "Boat=22"),
        ];
        assert_eq!(new.write(Some(&old)), expected);
        // After a crash, all of it is there again.
        let again = Card::read(&new.write(None));
        assert_eq!(again.write(Some(&old)), expected);
        assert!(Card::default().is_empty() && !new.is_empty());
        assert_eq!(new.title(), "Ana Silva");
    }

    #[test]
    fn addresses() {
        let value = set_part("", 2, "Rua Nova; 5");
        let value = set_part(&set_part(&value, 3, "Porto"), 5, "4000-001");
        assert_eq!(value, ";;Rua%20Nova%3B%205;Porto;;4000-001;");
        assert_eq!(show_address(&value), ["Rua Nova; 5", "4000-001 Porto"]);
        let value = set_part(&value, 4, "TX");
        assert_eq!(show_address(&value)[1], "Porto, TX 4000-001");
        assert!(show_address("").is_empty());
        let url = url_of("addresses", &value).unwrap();
        assert!(
            url.starts_with("geo:0,0?q=Rua%20Nova%3B%205%2C%20Porto"),
            "{url}"
        );
        let site = map_website(&url).unwrap();
        assert!(site.starts_with("https://www.openstreetmap.org/search?query=Rua"));
        assert_eq!(url_of("addresses", ";;;;;;"), None);
    }

    #[test]
    fn where_clicks_go() {
        let url = |kind, value| url_of(kind, value).unwrap_or_default();
        assert_eq!(url("phones", "+351 (912) 34-5"), "tel:+351912345");
        assert_eq!(url("phones", "ask"), "");
        assert_eq!(url("emails", "a+b@example.org"), "mailto:a+b@example.org");
        assert_eq!(url("emails", "a@b?cc=c@d"), "mailto:a@b%3Fcc%3Dc@d");
        assert_eq!(url("urls", "example.org/ana"), "https://example.org/ana");
        assert_eq!(url("urls", "HTTPS://example.org"), "HTTPS://example.org");
        assert_eq!(url("urls", "file:///etc/passwd"), "");
        assert_eq!(url("urls", "javascript:a.b"), "");
    }

    #[test]
    fn birthdays() {
        for (text, expected) in [
            ("12 April 1985", "1985-04-12"),
            ("Apr 12, 1985", "1985-04-12"),
            ("12.4.1985", "1985-04-12"),
            ("4/12/1985", "1985-04-12"),
            ("24/12/85", "1985-12-24"),
            ("1985-04-12", "1985-04-12"),
            ("12 april", "--04-12"),
            ("29 Feb", "--02-29"),
            ("12th apr 2003", "2003-04-12"),
        ] {
            assert_eq!(read_birthday(text).as_deref(), Some(expected), "{text}");
        }
        for text in ["", "soon", "40 April", "April", "12 April or so", "1 2 3 4"] {
            assert_eq!(read_birthday(text), None, "{text}");
        }
        assert_eq!(show_birthday("--04-12"), "12 April");
        let today = "2026-04-11".parse().unwrap();
        assert_eq!(age("1985-04-12", today), Some(40));
        assert_eq!(age("1985-04-11", today), Some(41));
        assert_eq!(age("--04-12", today), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(read_ranges("0-2 7", 9), [0, 1, 2, 7]);
        assert_eq!(read_ranges("all", 2), [0, 1]);
        assert_eq!(read_ranges("5-99", 7), [5, 6]);
        assert!(read_ranges("", 7).is_empty());
        assert_eq!(show_ranges(&[0, 1, 2, 7]), "0-2 7");
    }
}
