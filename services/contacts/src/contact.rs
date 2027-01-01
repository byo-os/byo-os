//! What a card says about someone, and changing that.

use byo_kit::tr;
use byo_kit::uri;

use crate::vcard::{Card, Line, escape, split, unescape};

/// Something of which there can be several, such as a phone number, and which one it is
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// Such as `mobile`, or what someone has written. Empty if nobody said it
    pub label: String,
    /// An address has its seven parts, see [`join_address`].
    pub value: String,
}

/// A day, with a year if it is known
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub year: Option<i16>,
    pub month: i8,
    pub day: i8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contact {
    pub id: String,
    /// What to call them, whatever there is
    pub name: String,
    pub given: String,
    pub family: String,
    pub middle: String,
    pub prefix: String,
    pub suffix: String,
    pub nickname: String,
    pub company: String,
    pub department: String,
    pub job: String,
    pub phones: Vec<Entry>,
    pub emails: Vec<Entry>,
    pub addresses: Vec<Entry>,
    pub urls: Vec<Entry>,
    pub birthday: Option<Day>,
    pub notes: String,
    pub groups: Vec<String>,
    pub has_photo: bool,
    /// It isn't a person.
    pub is_company: bool,
    /// The address that is best for mails
    pub email: String,
    pub phone: String,
}

/// What to change. Whatever isn't mentioned stays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    /// By the names of [`TEXTS`]
    pub texts: Vec<(&'static str, String)>,
    pub phones: Option<Vec<Entry>>,
    pub emails: Option<Vec<Entry>>,
    pub addresses: Option<Vec<Entry>>,
    pub urls: Option<Vec<Entry>>,
    /// `Some(None)` removes it.
    pub birthday: Option<Option<Day>>,
    pub groups: Option<Vec<String>>,
    /// A JPEG, or nothing to remove it
    pub photo: Option<Option<Vec<u8>>>,
    pub book: Option<String>,
}

/// Everything in a contact that is only a text
pub const TEXTS: [&str; 10] = [
    "given",
    "family",
    "middle",
    "prefix",
    "suffix",
    "nickname",
    "company",
    "department",
    "job",
    "notes",
];

/// What files call kinds of numbers and addresses. The first one that fits counts.
const LABELS: [(&str, &[&str]); 12] = [
    ("home fax", &["home", "fax"]),
    ("work fax", &["work", "fax"]),
    ("fax", &["fax"]),
    ("pager", &["pager"]),
    ("iphone", &["iphone", "cell"]),
    ("work mobile", &["work", "cell"]),
    ("mobile", &["cell"]),
    ("main", &["main"]),
    ("home", &["home"]),
    ("work", &["work"]),
    ("car", &["car"]),
    ("other", &["other"]),
];

/// What Google puts everyone into, which says nothing
const NO_GROUPS: [&str; 2] = ["mycontacts", "my contacts"];

fn is_label_type(kind: &str) -> bool {
    LABELS.iter().any(|(_, types)| types.contains(&kind))
}

impl Day {
    /// All the ways in which files have it: `1985-04-12`, `19850412`, `--0412`, `--04-12` and
    /// `1985-04-12T00:00:00Z`
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.split(['T', ' ']).next().unwrap_or(text);
        let (year, rest) = match text.strip_prefix("--") {
            Some(rest) => (None, rest),
            None => {
                let (year, rest) = text.split_at_checked(4)?;
                (Some(year.parse().ok()?), rest)
            }
        };
        let digits: String = rest.chars().filter(|c| *c != '-').collect();
        let (month, day) = digits.split_at_checked(2)?;
        let (month, day) = (month.parse().ok()?, day.parse().ok()?);
        // The 29th of February is a day, too.
        jiff::civil::Date::new(year.unwrap_or(2000), month, day).ok()?;
        Some(Self { year, month, day })
    }

    pub fn show(self) -> String {
        match self.year {
            Some(year) => format!("{year:04}-{:02}-{:02}", self.month, self.day),
            None => format!("--{:02}-{:02}", self.month, self.day),
        }
    }

    fn read(line: &Line) -> Option<Self> {
        let mut day = Self::parse(&line.content())?;
        // Apple writes a year that means nothing, and says so.
        let without = line.param("X-APPLE-OMIT-YEAR").and_then(|y| y.parse().ok());
        if without.is_some() && without == day.year {
            day.year = None;
        }
        Some(day)
    }

    fn line(self, is_new: bool) -> Line {
        let date = format!("{:02}-{:02}", self.month, self.day);
        match (self.year, is_new) {
            (Some(year), true) => Line::new("BDAY", format!("{year:04}{}", date.replace('-', ""))),
            (None, true) => Line::new("BDAY", format!("--{}", date.replace('-', ""))),
            (Some(year), false) => Line::new("BDAY", format!("{year:04}-{date}")),
            // This version has no other way to say it.
            (None, false) => {
                Line::new("BDAY", format!("1604-{date}")).with("X-APPLE-OMIT-YEAR", "1604")
            }
        }
    }
}

/// The parts of an address: a post office box, more about where it is, the street, city, region,
/// postal code and country. In others they would end a line, so they are encoded.
pub fn join_address(parts: &[String]) -> String {
    let mut parts: Vec<_> = parts.iter().map(|p| uri::encode(p.as_bytes())).collect();
    parts.resize(7, String::new());
    parts.join(";")
}

pub fn split_address(value: &str) -> Vec<String> {
    let mut parts: Vec<_> = value.split(';').map(uri::decode).collect();
    parts.resize(7, String::new());
    parts
}

/// A line with those that say more about it, such as its label
struct Bundle {
    line: Line,
    more: Vec<Line>,
}

/// `_$!<Mobile>!$_` is how Apple writes what it translates.
fn clean_label(label: &str) -> String {
    let known = label
        .strip_prefix("_$!<")
        .and_then(|l| l.strip_suffix(">!$_"));
    let Some(known) = known else {
        return label.trim().to_owned();
    };
    match known.to_lowercase().as_str() {
        "homefax" => "home fax".to_owned(),
        "workfax" => "work fax".to_owned(),
        known => known.to_owned(),
    }
}

impl Bundle {
    fn label(&self) -> String {
        let own = self.more.iter().find(|l| l.name == "X-ABLABEL");
        let own = own.map(|l| clean_label(&l.content()));
        if let Some(own) = own.filter(|l| !l.is_empty()) {
            return own;
        }
        let types = self.line.types();
        let has = |all: &[&str]| all.iter().all(|t| types.iter().any(|own| own == t));
        let found = LABELS.iter().find(|(_, types)| has(types));
        found.map(|l| l.0.to_owned()).unwrap_or_default()
    }

    fn value(&self) -> String {
        match self.line.name.as_str() {
            "ADR" => join_address(&self.line.parts()),
            "TEL" => {
                let text = self.line.content();
                let text = text.strip_prefix("tel:").unwrap_or(&text);
                match self.line.param("VALUE") {
                    Some(kind) if kind.eq_ignore_ascii_case("uri") => uri::decode(text),
                    _ => text.to_owned(),
                }
            }
            "EMAIL" => {
                let text = self.line.content();
                text.strip_prefix("mailto:").unwrap_or(&text).to_owned()
            }
            _ => self.line.content(),
        }
        .trim()
        .to_owned()
    }

    fn entry(&self) -> Entry {
        Entry {
            label: self.label(),
            value: self.value(),
        }
    }

    fn set_value(&mut self, value: &str) {
        self.line.value = match self.line.name.as_str() {
            "ADR" => {
                let parts = split_address(value);
                let parts: Vec<_> = parts.iter().map(|p| escape(p)).collect();
                parts.join(";")
            }
            // It is one, and they have commas that nobody escapes.
            "URL" => value.to_owned(),
            _ => escape(value),
        };
        // The text on an envelope would be the old one.
        let is_old =
            |name: &str| matches!(name, "VALUE" | "LABEL" | "GEO" | "ENCODING" | "CHARSET");
        self.line.params.retain(|p| !is_old(&p.0));
    }

    /// `free` is a group that nothing else is in. Returns whether it is used now.
    fn set_label(&mut self, label: &str, free: &str) -> bool {
        self.more.retain(|l| l.name != "X-ABLABEL");
        let known = LABELS.iter().find(|l| l.0.eq_ignore_ascii_case(label));
        let types = known.map_or(&[][..], |l| l.1);
        self.line.set_types(is_label_type, types);
        if known.is_some() || label.is_empty() {
            return false;
        }
        let is_new = self.line.group.is_empty();
        if is_new {
            free.clone_into(&mut self.line.group);
        }
        let mut line = Line::text("X-ABLABEL", label);
        line.group.clone_from(&self.line.group);
        self.more.push(line);
        is_new
    }
}

fn is_same_group(a: &Line, b: &Line) -> bool {
    !a.group.is_empty() && a.group.eq_ignore_ascii_case(&b.group)
}

fn bundles(card: &Card, name: &str) -> Vec<Bundle> {
    let all = card.all(name).map(|line| {
        let more = card
            .lines
            .iter()
            .filter(|l| l.name != name && is_same_group(l, line));
        Bundle {
            line: line.clone(),
            more: more.cloned().collect(),
        }
    });
    all.collect()
}

fn entries(card: &Card, name: &str) -> Vec<Entry> {
    let all = bundles(card, name);
    let all = all.iter().map(Bundle::entry);
    all.filter(|e| !e.value.trim_matches(';').is_empty())
        .collect()
}

/// The one that is the best, or else the first
fn preferred(card: &Card, name: &str) -> String {
    let all = bundles(card, name);
    let is_best = |b: &&Bundle| b.line.types().iter().any(|t| t == "pref");
    let found = all.iter().find(is_best).or(all.first());
    found.map(Bundle::value).unwrap_or_default()
}

/// Have these instead of those that there are, but keep all that is known about those which stay.
fn set_entries(card: &mut Card, name: &str, new: &[Entry]) {
    let old = bundles(card, name);
    let had: Vec<_> = old.iter().map(Bundle::entry).collect();
    let mut old: Vec<_> = old.into_iter().map(Some).collect();
    let mut found: Vec<Option<Bundle>> = new.iter().map(|_| None).collect();
    let fits: [fn(&Entry, &Entry) -> bool; 3] = [
        |a, b| a == b,
        |a, b| a.value == b.value,
        |a, b| a.label == b.label,
    ];
    for fits in fits {
        for (i, entry) in new.iter().enumerate().filter(|(_, e)| !e.value.is_empty()) {
            if found[i].is_none() {
                let at = (0..old.len()).find(|n| old[*n].is_some() && fits(&had[*n], entry));
                found[i] = at.and_then(|n| old[n].take());
            }
        }
    }
    let at = card.lines.iter().position(|l| l.name == name);
    let gone: Vec<_> = card.all(name).cloned().collect();
    let is_gone = |l: &Line| l.name == name || gone.iter().any(|g| is_same_group(g, l));
    let at = at.map(|at| card.lines[..at].iter().filter(|l| !is_gone(l)).count());
    card.lines.retain(|l| !is_gone(l));
    let at = at.unwrap_or(card.lines.len());

    let number = |l: &Line| l.group.to_lowercase().strip_prefix("item")?.parse().ok();
    let used = card.lines.iter().chain(&gone).filter_map(number);
    let mut free: u64 = used.max().unwrap_or(0);
    let mut lines = Vec::new();
    let new = new.iter().zip(found).filter(|(e, _)| !e.value.is_empty());
    for (entry, bundle) in new {
        let mut bundle = bundle.unwrap_or_else(|| Bundle {
            line: Line::new(name, ""),
            more: Vec::new(),
        });
        let had = bundle.entry();
        if had.value != entry.value {
            bundle.set_value(&entry.value);
        }
        let next = free.saturating_add(1);
        if had.label != entry.label && bundle.set_label(&entry.label, &format!("item{next}")) {
            free = next;
        }
        lines.push(bundle.line);
        lines.extend(bundle.more);
    }
    drop(card.lines.splice(at..at, lines));
}

/// Chinese, Japanese and Korean names have the family first, and no spaces.
fn is_eastern(text: &str) -> bool {
    let is_one = |c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}');
    text.chars().any(is_one)
}

/// The whole name, from its parts
fn whole_name(parts: &[String; 5]) -> String {
    let [family, given, middle, prefix, suffix] = parts;
    if is_eastern(family) || is_eastern(given) {
        return format!("{family}{given}");
    }
    let all = [prefix, given, middle, family, suffix];
    let all: Vec<_> = all.into_iter().filter(|p| !p.is_empty()).collect();
    let all: Vec<_> = all.iter().map(|p| p.as_str()).collect();
    all.join(" ")
}

fn name_parts(card: &Card) -> [String; 5] {
    let mut parts = card.line("N").map(Line::parts).unwrap_or_default();
    // Several names in one part have commas between them.
    for part in &mut parts {
        *part = part.replace(',', " ");
        *part = part.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    parts.resize(5, String::new());
    parts.try_into().unwrap_or_default()
}

pub fn categories(card: &Card) -> Vec<String> {
    let all = card
        .all("CATEGORIES")
        .flat_map(|l| split(&l.plain(), ','))
        .map(|c| unescape(&c).trim().to_owned());
    let mut found: Vec<String> = Vec::new();
    for group in all.filter(|g| !g.is_empty()) {
        let is_known = NO_GROUPS.contains(&&*group.to_lowercase()) || found.contains(&group);
        if !is_known {
            found.push(group);
        }
    }
    found
}

/// Some keep groups as cards of their own.
pub fn is_group(card: &Card) -> bool {
    let kinds = ["KIND", "X-ADDRESSBOOKSERVER-KIND"];
    let mut kinds = kinds.iter().map(|n| card.content(n));
    kinds.any(|k| k.trim().eq_ignore_ascii_case("group"))
}

/// The IDs of those in one
pub fn members(card: &Card) -> Vec<String> {
    let lines = card.lines.iter().filter(|l| is_member(l));
    lines.map(|l| without_urn(&l.content())).collect()
}

fn is_member(line: &Line) -> bool {
    matches!(line.name.as_str(), "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER")
}

pub fn without_urn(id: &str) -> String {
    let id = id.trim();
    id.strip_prefix("urn:uuid:").unwrap_or(id).to_owned()
}

pub fn add_member(card: &mut Card, id: &str) {
    let name = if card.is_new() {
        "MEMBER"
    } else {
        "X-ADDRESSBOOKSERVER-MEMBER"
    };
    card.lines.push(Line::new(name, format!("urn:uuid:{id}")));
}

pub fn remove_member(card: &mut Card, id: &str) {
    card.lines
        .retain(|l| !is_member(l) || without_urn(&l.content()) != id);
}

/// The picture of someone, if it is in the file. Others are on a website, which would get to know
/// that someone looks at it.
pub fn photo(card: &Card) -> Option<Vec<u8>> {
    card.all("PHOTO").find_map(Line::data)
}

impl Contact {
    pub fn read(card: &Card, id: &str) -> Self {
        let parts = name_parts(card);
        let company = card.line("ORG").map(Line::parts).unwrap_or_default();
        let org = |i: usize| company.get(i).cloned().unwrap_or_default();
        let (email, phone) = (preferred(card, "EMAIL"), preferred(card, "TEL"));
        let full = card.content("FN").trim().to_owned();
        let own = whole_name(&parts);
        let nickname = card.content("NICKNAME");
        let choices = [&full, &own, &org(0), &nickname, &email, &phone];
        let name = choices.into_iter().find(|n| !n.is_empty()).cloned();
        let shows_company = card.content("X-ABSHOWAS").eq_ignore_ascii_case("company");
        let kind = card.content("KIND");
        let [family, given, middle, prefix, suffix] = parts;
        let has_name = !family.is_empty() || !given.is_empty();
        let is_company = shows_company
            || kind.eq_ignore_ascii_case("org")
            || (!has_name && !org(0).is_empty() && (full.is_empty() || full == org(0)));
        Self {
            id: id.to_owned(),
            name: name.unwrap_or_default(),
            given,
            family,
            middle,
            prefix,
            suffix,
            nickname,
            company: org(0),
            department: {
                let parts = company.iter().skip(1).map(|p| p.trim());
                parts
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            job: card.content("TITLE"),
            phones: entries(card, "TEL"),
            emails: entries(card, "EMAIL"),
            addresses: entries(card, "ADR"),
            urls: entries(card, "URL"),
            birthday: card.line("BDAY").and_then(Day::read),
            notes: card.content("NOTE"),
            groups: categories(card),
            has_photo: card
                .all("PHOTO")
                .any(|l| l.value.len() > 64 && l.data().is_some()),
            is_company,
            email,
            phone,
        }
    }

    /// What it is sorted by. Someone without a name is where one sees them.
    pub fn sort_key(&self, by_given: bool) -> String {
        let (first, second) = match by_given {
            true => (&self.given, &self.family),
            false => (&self.family, &self.given),
        };
        if self.is_company || (first.is_empty() && second.is_empty()) {
            return self.name.clone();
        }
        let parts = [first, second, &self.middle];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        let parts: Vec<_> = parts.iter().map(|p| p.as_str()).collect();
        parts.join(" ")
    }
}

/// Change a card. What it said about something else stays.
pub fn change(card: &mut Card, change: &Change) {
    card.upgrade();
    let text = |name: &str| {
        let found = change.texts.iter().find(|t| t.0 == name);
        found.map(|t| t.1.trim())
    };
    let before = name_parts(card);
    let mut parts = before.clone();
    for (i, name) in ["family", "given", "middle", "prefix", "suffix"]
        .iter()
        .enumerate()
    {
        if let Some(new) = text(name) {
            new.clone_into(&mut parts[i]);
        }
    }
    let company = card.line("ORG").map(Line::parts).unwrap_or_default();
    let old_company = company.first().cloned().unwrap_or_default();
    if parts != before || card.line("N").is_none() {
        let line: Vec<_> = parts.iter().map(|p| escape(p)).collect();
        card.set(Line::new("N", line.join(";")));
    }
    if text("company").is_some() || text("department").is_some() {
        let name = text("company").unwrap_or(&old_company);
        let rest = company.get(1..).unwrap_or_default().join(", ");
        // Those that nobody has changed are still separate.
        let rest = match text("department") {
            Some(new) if new != rest => vec![new.to_owned()],
            _ => company.get(1..).unwrap_or_default().to_vec(),
        };
        let all = std::iter::once(name.to_owned()).chain(rest);
        let mut all: Vec<_> = all.map(|p| escape(&p)).collect();
        while all.last().is_some_and(String::is_empty) {
            all.pop();
        }
        match all.is_empty() {
            true => card.remove("ORG"),
            false => card.set(Line::new("ORG", all.join(";"))),
        }
    }
    for (name, line) in [
        ("nickname", "NICKNAME"),
        ("job", "TITLE"),
        ("notes", "NOTE"),
    ] {
        if let Some(new) = text(name) {
            let new = match name {
                "notes" => new.to_owned(),
                _ => new.replace(['\n', '\r'], " "),
            };
            card.set_text(line, &new);
        }
    }
    for (new, name) in [
        (&change.phones, "TEL"),
        (&change.emails, "EMAIL"),
        (&change.addresses, "ADR"),
        (&change.urls, "URL"),
    ] {
        if let Some(new) = new {
            set_entries(card, name, new);
        }
    }
    if let Some(day) = change.birthday {
        card.remove("BDAY");
        card.lines.extend(day.map(|d| d.line(card.is_new())));
    }
    if let Some(groups) = &change.groups {
        let groups: Vec<_> = groups.iter().map(|g| escape(g)).collect();
        match groups.is_empty() {
            true => card.remove("CATEGORIES"),
            false => card.set(Line::new("CATEGORIES", groups.join(","))),
        }
    }
    if let Some(photo) = &change.photo {
        // Where the face was in the old one
        card.remove("PHOTO");
        if let Some(photo) = photo {
            let data = byo_kit::out::base64(photo);
            card.lines.push(match card.is_new() {
                true => Line::new("PHOTO", format!("data:image/jpeg;base64,{data}")),
                false => Line::new("PHOTO", data)
                    .with("ENCODING", "b")
                    .with("TYPE", "JPEG"),
            });
        }
    }
    // It has to have a whole name.
    let full = card.content("FN");
    let old = whole_name(&before);
    if parts != before || full.is_empty() || (full == old_company && old.is_empty()) {
        let company = card.line("ORG").map(Line::parts).unwrap_or_default();
        let company = company.into_iter().next().unwrap_or_default();
        let others = [
            whole_name(&parts),
            company,
            card.content("NICKNAME"),
            preferred(card, "EMAIL"),
            preferred(card, "TEL"),
        ];
        let name = others.into_iter().find(|n| !n.is_empty());
        // An empty one would be removed, and then other programs don't read the file.
        card.set(Line::text("FN", &name.unwrap_or_default()));
    }
    touch(card);
}

pub fn touch(card: &mut Card) {
    let now = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
    card.set(Line::new("REV", now.to_string()));
}

/// Digits only, without what is different at home and abroad: `+351 912 345 678` and `912345678`
pub fn plain_number(phone: &str) -> String {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let start = digits.len().saturating_sub(9);
    digits[start..].trim_start_matches('0').to_owned()
}

/// Put everything about someone into one card. What both have, but differently, is in the notes
/// afterwards if there can be only one.
pub fn merge(card: &mut Card, id: &str, other: &Card, other_id: &str) {
    let mut other = other.clone();
    other.upgrade();
    let (a, b) = (Contact::read(card, id), Contact::read(&other, other_id));
    let join = |a: &[Entry], b: &[Entry], key: fn(&str) -> String| {
        let mut all = a.to_vec();
        for entry in b {
            if !all.iter().any(|e| key(&e.value) == key(&entry.value)) {
                all.push(entry.clone());
            }
        }
        (all.len() > a.len()).then_some(all)
    };
    let number = |n: &str| match plain_number(n) {
        short if short.len() < 5 => n.to_owned(),
        plain => plain,
    };
    let mut new = Change {
        phones: join(&a.phones, &b.phones, number),
        emails: join(&a.emails, &b.emails, str::to_lowercase),
        addresses: join(&a.addresses, &b.addresses, str::to_lowercase),
        urls: join(&a.urls, &b.urls, |u| u.trim_end_matches('/').to_lowercase()),
        ..Change::default()
    };
    let mut notes = a.notes.clone();
    let mut note = |text: &str| {
        if !text.is_empty() && !notes.contains(text) {
            if !notes.is_empty() {
                notes.push('\n');
            }
            notes += text;
        }
    };
    let is_same = a.name.is_empty() || a.name.to_lowercase() == b.name.to_lowercase();
    if !is_same && !b.name.is_empty() {
        note(&tr!("Also: {name}", name = b.name));
    } else if a.given.is_empty() && a.family.is_empty() {
        let own = [
            ("given", &b.given),
            ("family", &b.family),
            ("middle", &b.middle),
            ("prefix", &b.prefix),
            ("suffix", &b.suffix),
        ];
        new.texts.extend(own.map(|(n, v)| (n, v.clone())));
    }
    for (name, label, own, their) in [
        ("nickname", tr!("Nickname"), &a.nickname, &b.nickname),
        ("company", tr!("Company"), &a.company, &b.company),
        (
            "department",
            tr!("Department"),
            &a.department,
            &b.department,
        ),
        // Translators: The job title of a person
        ("job", tr!("Job"), &a.job, &b.job),
    ] {
        match own.is_empty() {
            true if their.is_empty() => {}
            true => new.texts.push((name, their.clone())),
            false if own.to_lowercase() == their.to_lowercase() || their.is_empty() => {}
            false => note(&format!("{label}: {their}")),
        }
    }
    match (a.birthday, b.birthday) {
        (None, Some(day)) => new.birthday = Some(Some(day)),
        (Some(own), Some(day))
            if own.year.is_none() && (own.month, own.day) == (day.month, day.day) =>
        {
            new.birthday = Some(Some(day));
        }
        (Some(own), Some(day)) if own != day && day.year.is_some() => {
            note(&tr!("Birthday: {date}", date = day.show()));
        }
        _ => {}
    }
    note(&b.notes);
    if notes != a.notes {
        new.texts.push(("notes", notes));
    }
    let mut groups = a.groups.clone();
    groups.extend(b.groups.into_iter().filter(|g| !a.groups.contains(g)));
    new.groups = (groups != a.groups).then_some(groups);
    change(card, &new);

    // What else there is, with other groups, as theirs mean something else here
    let is_ours = |l: &Line| {
        const OURS: [&str; 20] = [
            "VERSION",
            "PRODID",
            "UID",
            "REV",
            "N",
            "FN",
            "NICKNAME",
            "ORG",
            "TITLE",
            "NOTE",
            "TEL",
            "EMAIL",
            "ADR",
            "URL",
            "BDAY",
            "CATEGORIES",
            "KIND",
            "X-ABSHOWAS",
            "X-ABUID",
            "SOURCE",
        ];
        OURS.contains(&l.name.as_str())
    };
    let ours: Vec<_> = other.lines.iter().filter(|l| is_ours(l)).cloned().collect();
    let has_photo = card.line("PHOTO").is_some();
    let rest = other.lines.into_iter().filter(|l| {
        let is_label = ours.iter().any(|o| is_same_group(o, l));
        let is_there = card
            .lines
            .iter()
            .any(|o| (&o.name, &o.value) == (&l.name, &l.value));
        !is_ours(l)
            && !is_label
            && !(l.name == "PHOTO" && has_photo)
            && (!is_there || !l.group.is_empty())
    });
    let rest: Vec<_> = rest
        .map(|mut l| {
            if !l.group.is_empty() {
                l.group += "m";
            }
            l
        })
        .collect();
    card.lines.extend(rest);
}

#[cfg(test)]
#[path = "contact_tests.rs"]
mod tests;
