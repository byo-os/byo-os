//! What others may do on this device: the table of `CONNECTED.md`, and what someone has said about it in `devices.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, Date, Datetime, DocumentMut, Item, Offset, Table, Time, value};

use crate::{AccountId, DeviceId, Error, Result};

macro_rules! names {
    ($(#[$doc:meta])* $name:ident { $($(#[$inner:meta])* $one:ident $text:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$inner])* #[serde(rename = $text)] $one,)*
        }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$one),*];

            pub fn name(self) -> &'static str {
                match self {
                    $($name::$one => $text,)*
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().find(|one| one.name() == text).copied()
            }
        }
    };
}

names! {
    Feature {
        Presence "presence",
        Clipboard "clipboard",
        Send "send",
        Continue "continue",
        Notifications "notifications",
        Settings "settings",
        Chat "chat",
        Print "print",
        Shares "shares",
        Sync "sync",
        Media "media",
        Play "play",
        Screen "screen",
        Control "control",
        App "app",
        Manage "manage",
        Shell "shell",
        Agents "agents",
        Search "search",
        Store "store",
    }
}

names! {
    /// Later ones are stricter.
    Answer {
        Always "always",
        /// Asked the first time for each device.
        Once "once",
        Ask "ask",
        Never "never",
    }
}

names! {
    Kind {
        Family "family",
        Household "household",
        Team "team",
        /// A private list, such as friends.
        List "list",
    }
}

names! {
    Role {
        Organizer "organizer",
        /// Of a team.
        Administrator "administrator",
        Adult "adult",
        Child "child",
        /// Of a team, a household or a list.
        Member "member",
    }
}

impl Feature {
    /// What can do so much that each device decides about it by itself. No other device can allow it by sending its grants.
    pub fn is_decided_here(self) -> bool {
        matches!(self, Feature::Manage) || usual_own(self) == Answer::Once
    }

    /// What says or changes so much about someone that others can at most ask for it each time.
    fn is_private(self) -> bool {
        use Feature::*;
        matches!(
            self,
            Clipboard | Notifications | Settings | Continue | Agents | Search
        )
    }
}

/// The table, for own devices.
pub fn usual_own(feature: Feature) -> Answer {
    use Feature::*;
    match feature {
        Notifications | Screen | Control | Shell | Agents | Search => Answer::Once,
        Manage => Answer::Never,
        _ => Answer::Always,
    }
}

/// The table, for everyone else in a group. Children and adults have the same for now.
pub fn usual(feature: Feature, kind: Kind, _role: Role) -> Answer {
    use Feature::*;
    match feature {
        Presence | Chat | Shares | Sync => Answer::Always,
        Clipboard | Continue | Notifications | Settings | Manage | Shell | Agents | Search => {
            Answer::Never
        }
        Print if kind != Kind::List => Answer::Always,
        Media if kind != Kind::Family => Answer::Never,
        _ => Answer::Ask,
    }
}

/// Whom a grant is for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// `own` are the devices of the account.
    Group(String),
    Role(String, Role),
    Person(AccountId),
    Device(DeviceId),
}

/// The group that all own devices are in.
pub const OWN: &str = "own";

pub(crate) fn is_group_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.starts_with(|one: char| one.is_ascii_alphabetic())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Subject::Group(group) => write!(f, "group:{group}"),
            Subject::Role(group, role) => write!(f, "group:{group}/{}", role.name()),
            Subject::Person(person) => write!(f, "person:{person}"),
            Subject::Device(device) => write!(f, "device:{device}"),
        }
    }
}

impl FromStr for Subject {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let wrong = Error::Malformed("whom this is for");
        let (kind, rest) = text.split_once(':').ok_or(wrong.clone())?;
        match kind {
            "person" => rest.parse().map(Subject::Person),
            "device" => rest.parse().map(Subject::Device),
            "group" => {
                let (group, role) = match rest.split_once('/') {
                    Some((group, role)) => (group, Some(Role::parse(role).ok_or(wrong.clone())?)),
                    None => (rest, None),
                };
                if !is_group_id(group) {
                    return Err(wrong);
                }
                Ok(role.map_or_else(
                    || Subject::Group(group.to_owned()),
                    |role| Subject::Role(group.to_owned(), role),
                ))
            }
            _ => Err(wrong),
        }
    }
}

/// The time, and how far local time is ahead of UTC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Seconds since 1970.
    pub time: u64,
    /// In seconds.
    pub offset: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Until {
    /// The end of that day, wherever this device is then.
    Day { year: u16, month: u8, day: u8 },
    /// The same with a time: seconds since 1970 of a clock on the wall.
    Local(i64),
    /// Seconds since 1970.
    At(i64),
}

/// Days since 1970, after Howard Hinnant.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The other way round.
fn date(days: i64) -> Option<Date> {
    let days = days.checked_add(719_468)?;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let year = u16::try_from(year).ok().filter(|year| *year <= 9999)?;
    Some(Date {
        year,
        month: month as u8,
        day: day as u8,
    })
}

impl Until {
    fn is_over(self, now: Now) -> bool {
        let time = i64::try_from(now.time).unwrap_or(i64::MAX);
        let local = time.saturating_add(i64::from(now.offset));
        match self {
            Until::Day { year, month, day } => {
                local >= (days(year.into(), month.into(), day.into()) + 1) * 86_400
            }
            Until::Local(end) => local >= end,
            Until::At(end) => time >= end,
        }
    }

    fn from_toml(datetime: &Datetime) -> Option<Until> {
        let Date { year, month, day } = datetime.date?;
        let Some(time) = datetime.time else {
            // A day in another place isn't something that TOML has.
            return datetime
                .offset
                .is_none()
                .then_some(Until::Day { year, month, day });
        };
        let of_day =
            i64::from(time.hour) * 3600 + i64::from(time.minute) * 60 + i64::from(time.second);
        let seconds = days(year.into(), month.into(), day.into()) * 86_400 + of_day;
        Some(match datetime.offset {
            None => Until::Local(seconds),
            Some(Offset::Z) => Until::At(seconds),
            Some(Offset::Custom { minutes }) => Until::At(seconds - i64::from(minutes) * 60),
        })
    }

    /// None if it is too far away to be written.
    fn to_toml(self) -> Option<Datetime> {
        let at = |seconds: i64, offset| {
            let of_day = seconds.rem_euclid(86_400);
            let (hour, minute, second) = (
                (of_day / 3600) as u8,
                (of_day / 60 % 60) as u8,
                (of_day % 60) as u8,
            );
            let time = Some(Time {
                hour,
                minute,
                second,
                nanosecond: 0,
            });
            Some(Datetime {
                date: Some(date(seconds.div_euclid(86_400))?),
                time,
                offset,
            })
        };
        match self {
            Until::Day { year, month, day } => {
                let there_is = (1..=9999).contains(&year)
                    && date(days(year.into(), month.into(), day.into()))
                        == Some(Date { year, month, day });
                there_is.then_some(Datetime {
                    date: Some(Date { year, month, day }),
                    time: None,
                    offset: None,
                })
            }
            Until::Local(seconds) => at(seconds, None),
            Until::At(seconds) => at(seconds, Some(Offset::Z)),
        }
    }
}

impl fmt::Display for Until {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.to_toml() {
            Some(datetime) => fmt::Display::fmt(&datetime, f),
            None => f.write_str("?"),
        }
    }
}

impl FromStr for Until {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let datetime = text.parse::<Datetime>().ok();
        datetime
            .and_then(|datetime| Until::from_toml(&datetime))
            .ok_or(Error::Malformed("a date"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub to: Subject,
    pub feature: Feature,
    pub answer: Answer,
    pub until: Option<Until>,
    /// For `shell`: the user of this computer that others get. Without one, they get nothing.
    pub user: Option<String>,
}

impl Grant {
    pub fn new(to: Subject, feature: Feature, answer: Answer) -> Grant {
        Grant {
            to,
            feature,
            answer,
            until: None,
            user: None,
        }
    }
}

/// Names of users as systems have them. Not root, which nobody gets this way.
fn is_user(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.starts_with(|one: char| one.is_ascii_lowercase() || one == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
        && name != "root"
}

/// Someone's place in a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Membership {
    pub group: String,
    pub kind: Kind,
    pub role: Role,
}

/// Who is at the other end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub device: DeviceId,
    pub person: AccountId,
    pub own: bool,
    /// Of one's own: whether someone has agreed to it here. Without that, it gets nothing.
    pub confirmed: bool,
    /// Used by several people, so it counts as someone in the family, also if it is one's own.
    pub shared: bool,
    /// Of others: their account was recovered since both have compared the digits, so whoever it is has to be asked about each time.
    pub doubted: bool,
    pub groups: Vec<Membership>,
}

impl Who {
    /// Whether the passphrase is a way to answer what is `once`. For others, only someone in front of this device can do that.
    pub fn can_use_passphrase(&self) -> bool {
        self.own && self.confirmed && !self.shared
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// `once`: after that, `Memory::agreed` remembers it.
    Ask {
        once: bool,
    },
    Refuse,
}

/// `devices.toml`, with its comments and whatever else is in it.
#[derive(Clone, Debug)]
pub struct Grants {
    doc: DocumentMut,
    list: Vec<Grant>,
    problems: Vec<String>,
    is_locked: bool,
}

impl Default for Grants {
    fn default() -> Self {
        Grants::new()
    }
}

const TABLE: &str = "grant";

/// The largest file, and the most grants in it.
const LARGEST_FILE: usize = 1 << 20;
const MOST_GRANTS: usize = 4096;

/// What a table says. None if it is about a feature that this version doesn't have.
fn read(table: &Table, number: usize, problems: &mut Vec<String>) -> Result<Option<Grant>> {
    let text = |key: &str| table.get(key).and_then(Item::as_str);
    // Not knowing whom something was about could mean that someone keeps what they shouldn't have any more.
    let to = text("to").and_then(|to| to.parse().ok());
    let to: Subject =
        to.ok_or_else(|| Error::Grants(format!("entry {number} doesn’t say whom it is for")))?;
    let feature =
        text("feature").ok_or_else(|| Error::Grants(format!("entry {number} has no feature")))?;
    let Some(feature) = Feature::parse(feature) else {
        problems.push(format!("Entry {number}: there is no feature {feature:?}"));
        return Ok(None);
    };
    let mut grant = Grant::new(to, feature, Answer::Never);
    match text("answer").and_then(Answer::parse) {
        Some(answer) => grant.answer = answer,
        None => problems.push(format!(
            "Entry {number}: the answer has to be always, once, ask or never"
        )),
    }
    if let Some(until) = table.get("until") {
        grant.until = until.as_datetime().and_then(Until::from_toml);
        if grant.until.is_none() {
            problems.push(format!(
                "Entry {number}: “until” has to be a date, such as 2027-01-15"
            ));
            grant.answer = Answer::Never;
        }
    }
    if let Some(user) = table.get("as") {
        grant.user = user
            .as_str()
            .filter(|user| is_user(user))
            .map(str::to_owned);
        if grant.user.is_none() {
            problems.push(format!("Entry {number}: this can’t be a user"));
            grant.answer = Answer::Never;
        }
    }
    for (key, _) in table
        .iter()
        .filter(|(key, _)| !["to", "feature", "answer", "until", "as"].contains(key))
    {
        // It could be a condition.
        problems.push(format!("Entry {number}: {key:?} isn’t known"));
        grant.answer = grant.answer.max(Answer::Ask);
    }
    let is_group = matches!(&grant.to, Subject::Group(_))
        || matches!(&grant.to, Subject::Role(_, role) if *role != Role::Administrator);
    if feature == Feature::Manage && is_group && grant.answer != Answer::Never {
        problems.push(format!(
            "Entry {number}: only a person, a device or administrators can manage this device"
        ));
        grant.answer = Answer::Never;
    }
    Ok(Some(grant))
}

impl Grants {
    pub fn new() -> Grants {
        Grants {
            doc: DocumentMut::new(),
            list: Vec::new(),
            problems: Vec::new(),
            is_locked: false,
        }
    }

    /// Nobody gets anything, until the file can be read again.
    pub fn locked() -> Grants {
        Grants {
            is_locked: true,
            ..Grants::new()
        }
    }

    pub fn parse(text: &str) -> Result<Grants> {
        if text.len() > LARGEST_FILE {
            return Err(Error::TooLarge);
        }
        let doc: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| Error::Grants(error.message().to_owned()))?;
        let mut grants = Grants {
            doc,
            ..Grants::new()
        };
        grants.look()?;
        Ok(grants)
    }

    /// Reads what is in the document now.
    fn look(&mut self) -> Result<()> {
        let (mut list, mut problems) = (Vec::new(), Vec::new());
        for (key, item) in self.doc.iter() {
            if key != TABLE {
                problems.push(format!("{key:?} isn’t known"));
                continue;
            }
            let tables = item
                .as_array_of_tables()
                .ok_or_else(|| Error::Grants("grants have to begin with [[grant]]".into()))?;
            if tables.len() > MOST_GRANTS {
                return Err(Error::TooLarge);
            }
            for (at, table) in tables.iter().enumerate() {
                list.extend(read(table, at + 1, &mut problems)?);
            }
        }
        (self.list, self.problems) = (list, problems);
        Ok(())
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.is_locked
    }

    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    pub fn list(&self) -> &[Grant] {
        &self.list
    }

    /// What is wrong in the file, one line for each.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    fn tables(&mut self) -> Option<&mut ArrayOfTables> {
        self.doc
            .entry(TABLE)
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
    }

    /// Does nothing with a file that couldn't be read, as it would be overwritten.
    pub fn set(&mut self, grant: Grant) {
        if self.is_locked {
            return;
        }
        let is_that = |table: &Table| is_about(table, &grant.to, Some(grant.feature));
        let until = grant.until.and_then(Until::to_toml);
        // An end that can't be written must not become none.
        let answer = if grant.until.is_some() && until.is_none() {
            Answer::Never
        } else {
            grant.answer
        };
        let user = grant.user.as_deref().filter(|user| is_user(user));
        let Some(tables) = self.tables() else { return };
        let mut is_there = false;
        tables.retain(|table| !is_that(table) || !std::mem::replace(&mut is_there, true));
        if !is_there {
            let mut table = Table::new();
            table.insert("to", value(grant.to.to_string()));
            table.insert("feature", value(grant.feature.name()));
            tables.push(table);
        }
        let Some(table) = tables.iter_mut().find(|table| is_that(table)) else {
            return;
        };
        put(table, "answer", Some(answer.name().into()));
        put(table, "until", until.map(Into::into));
        put(table, "as", user.map(Into::into));
        self.look_again();
    }

    /// Back to what is usual. Whether there was something.
    pub fn clear(&mut self, to: &Subject, feature: Feature) -> bool {
        self.clear_some(to, Some(feature))
    }

    pub fn clear_all(&mut self, to: &Subject) {
        self.clear_some(to, None);
    }

    fn clear_some(&mut self, to: &Subject, feature: Option<Feature>) -> bool {
        if self.is_locked
            || !self.list.iter().any(|grant| {
                grant.to == *to && feature.is_none_or(|feature| grant.feature == feature)
            })
        {
            return false;
        }
        if let Some(tables) = self.tables() {
            tables.retain(|table| !is_about(table, to, feature));
        }
        self.look_again();
        true
    }

    /// A new device takes the place of an old one.
    pub fn replace(&mut self, old: &DeviceId, new: &DeviceId) {
        let old = Subject::Device(*old);
        for grant in self
            .list
            .clone()
            .into_iter()
            .filter(|grant| grant.to == old)
        {
            // What is `once` has to be agreed to for each device, and so does whatever is even more.
            if !grant.feature.is_decided_here() || grant.answer >= Answer::Ask {
                self.set(Grant {
                    to: Subject::Device(*new),
                    ..grant
                });
            }
        }
        self.clear_all(&old);
    }

    /// What we have written can be read.
    fn look_again(&mut self) {
        if self.look().is_err() {
            *self = Grants::locked();
        }
    }

    /// The closest one that says something, and of several that are as close the strictest.
    fn closest(&self, who: &Who, feature: Feature, now: Now) -> Option<&Grant> {
        // An own device that several people use isn't one of `own`.
        let is_own = who.own && !who.shared;
        let level = |to: &Subject| match to {
            Subject::Device(device) => (*device == who.device).then_some(0),
            Subject::Person(person) => (*person == who.person && (is_own || !who.own)).then_some(1),
            Subject::Role(group, role) => who
                .groups
                .iter()
                .any(|one| one.group == *group && one.role == *role)
                .then_some(2),
            Subject::Group(group) if group == OWN => is_own.then_some(3),
            Subject::Group(group) => who
                .groups
                .iter()
                .any(|one| one.group == *group)
                .then_some(3),
        };
        let valid = self.list.iter().filter(|grant| {
            grant.feature == feature && !grant.until.is_some_and(|until| until.is_over(now))
        });
        let found = valid.filter_map(|grant| level(&grant.to).map(|level| (level, grant)));
        found
            .min_by_key(|(level, grant)| (*level, std::cmp::Reverse(grant.answer)))
            .map(|(_, grant)| grant)
    }

    pub fn answer(&self, who: &Who, feature: Feature, now: Now) -> Answer {
        if self.is_locked || (who.own && !who.confirmed) {
            return Answer::Never;
        }
        let is_own = who.own && !who.shared;
        let grant = self.closest(who, feature, now);
        let answer = match grant {
            Some(grant) => grant.answer,
            None if is_own => usual_own(feature),
            None if who.own => usual(feature, Kind::Family, Role::Adult),
            // Of several groups, the strictest. Whoever is in none can only ask to be a contact.
            None => who
                .groups
                .iter()
                .map(|one| usual(feature, one.kind, one.role))
                .max()
                .unwrap_or(Answer::Never),
        };
        if is_own {
            return answer;
        }
        let least = match feature {
            // They would be the user that this device belongs to.
            Feature::Shell if grant.is_none_or(|grant| grant.user.is_none()) => Answer::Never,
            Feature::Shell | Feature::Manage if who.doubted => Answer::Never,
            _ if who.doubted || feature.is_private() => Answer::Ask,
            _ => Answer::Always,
        };
        answer.max(least)
    }

    /// The user of this computer that someone else gets with `shell`.
    pub fn user(&self, who: &Who, now: Now) -> Option<&str> {
        self.closest(who, Feature::Shell, now)
            .and_then(|grant| grant.user.as_deref())
    }

    pub fn decide(&self, who: &Who, feature: Feature, now: Now, memory: &Memory) -> Decision {
        match self.answer(who, feature, now) {
            Answer::Always => Decision::Allow,
            Answer::Never => Decision::Refuse,
            Answer::Once if memory.has(who, feature) => Decision::Allow,
            Answer::Once | Answer::Ask if memory.silent(who, now) => Decision::Refuse,
            answer => Decision::Ask {
                once: answer == Answer::Once,
            },
        }
    }
}

fn is_about(table: &Table, to: &Subject, feature: Option<Feature>) -> bool {
    let text = |key: &str| table.get(key).and_then(Item::as_str);
    text("to")
        .and_then(|to| to.parse::<Subject>().ok())
        .as_ref()
        == Some(to)
        && feature.is_none_or(|feature| text("feature") == Some(feature.name()))
}

/// Changes a value, but not the comment behind it.
fn put(table: &mut Table, key: &str, new: Option<toml_edit::Value>) {
    let Some(mut new) = new else {
        table.remove(key);
        return;
    };
    if let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) {
        *new.decor_mut() = old.decor().clone();
        *old = new;
    } else {
        table.insert(key, value(new));
    }
}

const HOUR: u64 = 3600;

/// To what someone has agreed, and what they have refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    agreed: BTreeMap<DeviceId, Agreed>,
    /// When someone was refused, in seconds since 1970, by whom.
    refused: BTreeMap<String, Vec<u64>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Agreed {
    /// A device can't take this with it into another account.
    person: AccountId,
    features: BTreeSet<Feature>,
}

/// A person who was refused can't go on with another device.
fn asker(who: &Who) -> String {
    if who.own {
        Subject::Device(who.device).to_string()
    } else {
        Subject::Person(who.person).to_string()
    }
}

impl Memory {
    pub fn agreed(&mut self, who: &Who, feature: Feature) {
        let new = Agreed {
            person: who.person,
            features: BTreeSet::new(),
        };
        let agreed = self.agreed.entry(who.device).or_insert_with(|| new.clone());
        if agreed.person != who.person {
            *agreed = new;
        }
        agreed.features.insert(feature);
        self.forgive(who);
    }

    fn has(&self, who: &Who, feature: Feature) -> bool {
        self.agreed
            .get(&who.device)
            .is_some_and(|agreed| agreed.person == who.person && agreed.features.contains(&feature))
    }

    pub fn refused(&mut self, who: &Who, now: Now) {
        let times = self.refused.entry(asker(who)).or_default();
        times.retain(|time| time.abs_diff(now.time) < HOUR);
        times.push(now.time);
        if times.len() > 2 {
            times.remove(0);
        }
        // So that it doesn't grow with everyone who ever asked.
        self.refused
            .retain(|_, times| times.iter().any(|time| time.abs_diff(now.time) < 24 * HOUR));
    }

    /// Two refusals within an hour: there are no more questions for an hour.
    pub fn silent(&self, who: &Who, now: Now) -> bool {
        self.refused
            .get(&asker(who))
            .is_some_and(|times| match times[..] {
                [first, second] => {
                    second.abs_diff(first) < HOUR && second.abs_diff(now.time) < HOUR
                }
                _ => false,
            })
    }

    /// Someone wants to hear from them again.
    pub fn forgive(&mut self, who: &Who) {
        self.refused.remove(&asker(who));
    }

    pub fn forget(&mut self, device: &DeviceId) {
        self.agreed.remove(device);
        self.refused.remove(&Subject::Device(*device).to_string());
    }

    /// After grants have changed: what isn't `once` any more has to be asked again if it is later.
    pub fn tidy(&mut self, still_once: impl Fn(&DeviceId, Feature) -> bool) {
        self.agreed.retain(|device, agreed| {
            agreed
                .features
                .retain(|feature| still_once(device, *feature));
            !agreed.features.is_empty()
        });
    }
}

/// What no grant changes.
pub mod limits {
    /// Files with what others may do. They stay on each device.
    const HERE: [&str; 3] = ["permissions.toml", "rules.toml", "devices.toml"];

    /// Whether a file may go to another device. `path` can be of any system.
    pub fn file_may_leave(path: &str) -> bool {
        let parts: Vec<&str> = path
            .split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let Some(name) = parts.last() else {
            return true;
        };
        // Some systems don't care about capitals, and ignore dots and spaces at the end.
        let name = name.trim_end_matches(['.', ' ']).to_lowercase();
        let is_ours = parts
            .iter()
            .any(|part| part.to_lowercase().starts_with("byo"));
        !(is_ours && HERE.contains(&&name[..]))
    }

    /// Whether others may see an object. `flags` are its props without a value.
    pub fn object_may_leave(kind: &str, flags: &[&str]) -> bool {
        if flags.contains(&"secret") {
            return false;
        }
        // What is about permissions and passwords is only for whoever is here.
        !matches!(
            kind,
            "permission-question" | "rules-question" | "state" | "elevation"
        ) && !kind.starts_with("password")
    }

    /// Whether someone from elsewhere may press something.
    pub fn may_press(flags: &[&str]) -> bool {
        !flags
            .iter()
            .any(|flag| *flag == "only-people" || flag.starts_with("only-people="))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Now = Now {
        time: 1_800_000_000,
        offset: 3600,
    };

    fn own() -> Who {
        Who {
            device: DeviceId([1; 32]),
            person: AccountId([1; 32]),
            own: true,
            confirmed: true,
            shared: false,
            doubted: false,
            groups: Vec::new(),
        }
    }

    fn of(groups: &[(&str, Kind, Role)]) -> Who {
        let groups = groups.iter().map(|(group, kind, role)| Membership {
            group: (*group).to_owned(),
            kind: *kind,
            role: *role,
        });
        Who {
            device: DeviceId([2; 32]),
            person: AccountId([2; 32]),
            own: false,
            confirmed: false,
            groups: groups.collect(),
            ..own()
        }
    }

    fn friend() -> Who {
        of(&[("friends", Kind::List, Role::Member)])
    }

    fn child() -> Who {
        of(&[("home", Kind::Family, Role::Child)])
    }

    fn grants(text: &str) -> Grants {
        Grants::parse(text).unwrap()
    }

    fn grant(to: &str, feature: &str, answer: &str) -> String {
        format!("[[grant]]\nto = \"{to}\"\nfeature = \"{feature}\"\nanswer = \"{answer}\"\n")
    }

    /// The table of `CONNECTED.md`: own, family, friends.
    #[test]
    fn the_table() {
        let table = "presence always always always
            clipboard always never never
            send always ask ask
            continue always never never
            notifications once never never
            settings always never never
            chat always always always
            print always always ask
            shares always always always
            sync always always always
            media always ask never
            play always ask ask
            screen once ask ask
            control once ask ask
            app always ask ask
            manage never never never
            shell once never never
            agents once never never
            search once never never
            store always ask ask";
        let none = Grants::new();
        assert_eq!(table.lines().count(), Feature::ALL.len());
        for line in table.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            let feature = Feature::parse(words[0]).unwrap();
            for (who, expected) in [own(), child(), friend()].iter().zip(&words[1..]) {
                assert_eq!(none.answer(who, feature, NOW).name(), *expected, "{line}");
            }
            let adult = of(&[("home", Kind::Family, Role::Organizer)]);
            assert_eq!(
                none.answer(&adult, feature, NOW),
                none.answer(&child(), feature, NOW)
            );
            // Whoever is in no group gets nothing, nor does an own device that nobody has agreed to.
            assert_eq!(none.answer(&of(&[]), feature, NOW), Answer::Never);
            assert_eq!(
                none.answer(
                    &Who {
                        confirmed: false,
                        ..own()
                    },
                    feature,
                    NOW
                ),
                Answer::Never
            );
            assert_eq!(Grants::locked().answer(&own(), feature, NOW), Answer::Never);
            // A TV is like someone in the family.
            assert_eq!(
                none.answer(
                    &Who {
                        shared: true,
                        ..own()
                    },
                    feature,
                    NOW
                ),
                none.answer(&child(), feature, NOW)
            );
        }
        let team = of(&[("work", Kind::Team, Role::Member)]);
        assert_eq!(none.answer(&team, Feature::Print, NOW), Answer::Always);
        assert_eq!(none.answer(&team, Feature::Media, NOW), Answer::Never);
    }

    #[test]
    fn the_closest_counts() {
        let who = child();
        let person = Subject::Person(who.person).to_string();
        let device = Subject::Device(who.device).to_string();
        let mut text = grant("group:home", "send", "never");
        let answer = |text: &str| grants(text).answer(&who, Feature::Send, NOW);
        assert_eq!(answer(&text), Answer::Never);
        text += &grant("group:home/child", "send", "always");
        assert_eq!(answer(&text), Answer::Always);
        text += &grant("group:home/adult", "send", "never");
        assert_eq!(answer(&text), Answer::Always);
        text += &grant(&person, "send", "ask");
        assert_eq!(answer(&text), Answer::Ask);
        text += &grant(&device, "send", "always");
        assert_eq!(answer(&text), Answer::Always);
        // Of two that are as close, the stricter one, in whatever order.
        text += &grant(&device, "send", "never");
        assert_eq!(answer(&text), Answer::Never);
        text += &grant(&device, "send", "always");
        assert_eq!(answer(&text), Answer::Never);
        assert_eq!(
            grants(&text).answer(&friend(), Feature::Screen, NOW),
            Answer::Ask
        );
    }

    #[test]
    fn some_things_stay_as_they_are() {
        let who = friend();
        let person = Subject::Person(who.person).to_string();
        for feature in [
            "clipboard",
            "notifications",
            "settings",
            "agents",
            "search",
            "continue",
        ] {
            let grants = grants(&grant(&person, feature, "always"));
            assert_eq!(
                grants.answer(&who, Feature::parse(feature).unwrap(), NOW),
                Answer::Ask,
                "{feature}"
            );
        }
        let doubted = Who {
            doubted: true,
            ..friend()
        };
        assert_eq!(
            grants(&grant(&person, "send", "always")).answer(&doubted, Feature::Send, NOW),
            Answer::Ask
        );
        assert_eq!(
            grants(&grant(&person, "send", "never")).answer(&doubted, Feature::Send, NOW),
            Answer::Never
        );
        assert_eq!(
            grants(&grant(&person, "manage", "always")).answer(&doubted, Feature::Manage, NOW),
            Answer::Never
        );
    }

    #[test]
    fn a_shell_for_others_needs_a_user() {
        let who = friend();
        let text = grant(&Subject::Person(who.person).to_string(), "shell", "always");
        assert_eq!(
            grants(&text).answer(&who, Feature::Shell, NOW),
            Answer::Never
        );
        let with = grants(&format!("{text}as = \"guest\"\n"));
        assert_eq!(
            (with.answer(&who, Feature::Shell, NOW), with.user(&who, NOW)),
            (Answer::Always, Some("guest"))
        );
        for wrong in ["root", "", "a b", "-x", "../x"] {
            let grants = grants(&format!("{text}as = \"{wrong}\"\n"));
            assert_eq!(
                (
                    grants.answer(&who, Feature::Shell, NOW),
                    grants.user(&who, NOW)
                ),
                (Answer::Never, None),
                "{wrong}"
            );
        }
    }

    #[test]
    fn who_may_manage() {
        let who = of(&[("work", Kind::Team, Role::Administrator)]);
        let answer = |to: &str, who: &Who| {
            grants(&grant(to, "manage", "always")).answer(who, Feature::Manage, NOW)
        };
        assert_eq!(answer("group:work/administrator", &who), Answer::Always);
        assert_eq!(answer("group:work", &who), Answer::Never);
        assert_eq!(
            answer(
                "group:work/member",
                &of(&[("work", Kind::Team, Role::Member)])
            ),
            Answer::Never
        );
        assert_eq!(answer("group:own", &own()), Answer::Never);
        assert_eq!(
            answer(&Subject::Device(own().device).to_string(), &own()),
            Answer::Always
        );
    }

    #[test]
    fn ends() {
        let text = |until: &str| {
            format!(
                "{}until = {until}\n",
                grant("group:friends", "send", "always")
            )
        };
        // 2027-01-15 08:00 UTC, which is 09:00 here.
        let answer = |until: &str| grants(&text(until)).answer(&friend(), Feature::Send, NOW);
        for later in [
            "2027-01-15",
            "2027-01-15T09:00:01",
            "2027-01-15T08:00:01Z",
            "2027-01-15T10:00:01+02:00",
            "9999-12-31",
        ] {
            assert_eq!(answer(later), Answer::Always, "{later}");
        }
        for over in [
            "2027-01-14",
            "2027-01-15T09:00:00",
            "2027-01-15T08:00:00Z",
            "2027-01-15T10:00:00+02:00",
            "1970-01-01",
        ] {
            assert_eq!(answer(over), Answer::Ask, "{over}");
        }
        for wrong in ["09:00:00", "\"2027-01-15\"", "5"] {
            assert_eq!(answer(wrong), Answer::Never, "{wrong}");
            assert_eq!(grants(&text(wrong)).problems().len(), 1);
        }
        for text in [
            "2027-01-15",
            "2027-01-15T09:00:00",
            "2027-01-15T08:00:00Z",
            "2024-02-29",
        ] {
            assert_eq!(text.parse::<Until>().unwrap().to_string(), text);
        }
        for day in (-800_000..2_900_000).step_by(997) {
            if let Some(Date {
                year,
                month,
                day: of_month,
            }) = date(day)
            {
                assert_eq!(days(year.into(), month.into(), of_month.into()), day);
            }
        }
    }

    #[test]
    fn mistakes_never_allow_more() {
        let to = "group:friends";
        let read = |text: &str| grants(text).answer(&friend(), Feature::Send, NOW);
        assert_eq!(read(&grant(to, "send", "allways")), Answer::Never);
        assert_eq!(
            read("[[grant]]\nto = \"group:friends\"\nfeature = \"send\""),
            Answer::Never
        );
        assert_eq!(
            read(&format!("{}when = \"home\"", grant(to, "send", "always"))),
            Answer::Ask
        );
        assert_eq!(read(&grant(to, "teleport", "always")), Answer::Ask);
        for broken in [
            "[[grant]",
            "grant = 5",
            "[grant]\nto = \"group:friends\"",
            "[[grant]]\nfeature = \"send\"\nanswer = \"never\"",
            "[[grant]]\nto = \"person:ana\"\nfeature = \"send\"\nanswer = \"never\"",
            "[[grant]]\nto = \"group:home/king\"\nfeature = \"send\"\nanswer = \"never\"",
            "[[grant]]\nto = \"group:friends\"\nanswer = \"never\"",
        ] {
            assert!(Grants::parse(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn writing_keeps_the_rest() {
        let text = "# Mine\nother = 1\n\n[[grant]]\nto = \"group:friends\" # all of them\nfeature = \"print\"\nanswer = \"always\" # for now\nuntil = 2027-01-15\n";
        let mut grants = grants(text);
        assert_eq!(grants.problems().len(), 1);
        let friends = Subject::Group("friends".into());
        grants.set(Grant::new(friends.clone(), Feature::Print, Answer::Ask));
        let written = grants.text();
        for kept in [
            "# Mine",
            "other = 1",
            "# all of them",
            "answer = \"ask\" # for now",
        ] {
            assert!(written.contains(kept), "{kept} in {written}");
        }
        assert!(!written.contains("until"));
        let until = Some(Until::Day {
            year: 2027,
            month: 2,
            day: 1,
        });
        let more = Grant {
            until,
            user: Some("guest".into()),
            ..Grant::new(
                Subject::Role("home".into(), Role::Child),
                Feature::Shell,
                Answer::Ask,
            )
        };
        grants.set(more.clone());
        let again = Grants::parse(&grants.text()).unwrap();
        assert_eq!(again.list(), grants.list());
        assert_eq!(again.list()[1], more);
        assert!(grants.clear(&friends, Feature::Print) && !grants.clear(&friends, Feature::Print));
        assert_eq!(grants.list(), [more]);
        assert!(grants.text().contains("other = 1"));
        // A day that doesn't exist isn't forever.
        let until = Some(Until::Day {
            year: 2027,
            month: 2,
            day: 30,
        });
        grants.set(Grant {
            until,
            ..Grant::new(friends, Feature::Send, Answer::Always)
        });
        assert_eq!(grants.answer(&friend(), Feature::Send, NOW), Answer::Never);
    }

    #[test]
    fn several_that_are_the_same_become_one() {
        let mut grants = grants(&grant("group:friends", "send", "never").repeat(3));
        grants.set(Grant::new(
            Subject::Group("friends".into()),
            Feature::Send,
            Answer::Always,
        ));
        assert_eq!(
            (
                grants.list().len(),
                grants.answer(&friend(), Feature::Send, NOW)
            ),
            (1, Answer::Always)
        );
    }

    #[test]
    fn a_new_device_for_an_old_one() {
        let (old, new) = (DeviceId([1; 32]), DeviceId([7; 32]));
        let mut grants = Grants::new();
        for (feature, answer) in [
            (Feature::Shell, Answer::Always),
            (Feature::Search, Answer::Never),
            (Feature::Print, Answer::Never),
        ] {
            grants.set(Grant::new(Subject::Device(old), feature, answer));
        }
        grants.replace(&old, &new);
        let mut left: Vec<Feature> = grants.list().iter().map(|grant| grant.feature).collect();
        left.sort();
        assert_eq!(left, [Feature::Print, Feature::Search]);
        assert!(
            grants
                .list()
                .iter()
                .all(|grant| grant.to == Subject::Device(new))
        );
    }

    #[test]
    fn once_and_refused() {
        let (none, mut memory) = (Grants::new(), Memory::default());
        let decide =
            |memory: &Memory, who: &Who, feature, now| none.decide(who, feature, now, memory);
        assert_eq!(
            decide(&memory, &own(), Feature::Shell, NOW),
            Decision::Ask { once: true }
        );
        memory.agreed(&own(), Feature::Shell);
        assert_eq!(
            decide(&memory, &own(), Feature::Shell, NOW),
            Decision::Allow
        );
        assert_eq!(
            decide(&memory, &own(), Feature::Screen, NOW),
            Decision::Ask { once: true }
        );
        let moved = Who {
            person: AccountId([9; 32]),
            ..own()
        };
        assert_eq!(
            decide(&memory, &moved, Feature::Shell, NOW),
            Decision::Ask { once: true }
        );

        let friend = friend();
        assert_eq!(
            decide(&memory, &friend, Feature::Send, NOW),
            Decision::Ask { once: false }
        );
        let at = |time: u64| Now {
            time: NOW.time + time,
            ..NOW
        };
        memory.refused(&friend, NOW);
        memory.refused(&friend, at(4000));
        assert_eq!(
            decide(&memory, &friend, Feature::Send, at(4000)),
            Decision::Ask { once: false }
        );
        memory.refused(&friend, at(5000));
        let another = Who {
            device: DeviceId([8; 32]),
            ..friend.clone()
        };
        assert_eq!(
            decide(&memory, &another, Feature::Send, at(5000)),
            Decision::Refuse
        );
        assert_eq!(
            decide(&memory, &friend, Feature::Print, at(8599)),
            Decision::Refuse
        );
        assert_eq!(
            decide(&memory, &friend, Feature::Send, at(8600)),
            Decision::Ask { once: false }
        );
        memory.refused(&friend, at(8600));
        memory.refused(&friend, at(8601));
        memory.forgive(&friend);
        assert_eq!(
            decide(&memory, &friend, Feature::Send, at(8602)),
            Decision::Ask { once: false }
        );

        let text = serde_json::to_string(&memory).unwrap();
        assert_eq!(serde_json::from_str::<Memory>(&text).unwrap(), memory);
        memory.tidy(|_, feature| feature != Feature::Shell);
        assert_eq!(memory, Memory::default());
    }

    #[test]
    fn subjects() {
        for text in [
            "group:friends",
            "group:home/child",
            &Subject::Person(AccountId([1; 32])).to_string(),
        ] {
            assert_eq!(text.parse::<Subject>().unwrap().to_string(), text);
        }
        for wrong in [
            "friends",
            "group:",
            "group:a b",
            "group:a/b/c",
            "person:x",
            "all:x",
            "group:1a",
        ] {
            assert!(wrong.parse::<Subject>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_never_leaves() {
        use limits::*;
        for path in [
            "/home/ana/.config/byo-os/devices.toml",
            "byo-os\\Rules.TOML",
            "x/byo-os/./permissions.toml.",
        ] {
            assert!(!file_may_leave(path), "{path}");
        }
        assert!(
            file_may_leave("/home/ana/byo-os/theme.toml")
                && file_may_leave("/home/ana/project/rules.toml")
        );
        assert!(!object_may_leave("clipboard", &["secret"]) && object_may_leave("clipboard", &[]));
        assert!(!may_press(&["only-people"]) && may_press(&["disabled"]));
    }
}
