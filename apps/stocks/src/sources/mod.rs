//! Who says what something costs. There is one source for each kind, and each has a file.
//!
//! Whoever adds or exchanges one has to read its terms, and say in `STOCKS.md` how they are met.

mod alpha_vantage;
mod coingecko;
mod ecb;

use std::collections::{BTreeMap, HashMap};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::item::{Item, Kind, Point, Quote, Range};
use crate::store::Store;

const DAY: i64 = 86400;

/// Why there is no answer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    Busy,
    /// Nothing more for today
    Limit,
    /// It doesn't like the key.
    Key,
    Refused,
    /// It doesn't know what this was about.
    Unknown,
    Broken,
}

/// When something has to be asked again
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Every {
    Seconds(i64),
    /// There is something new after this time in UTC, from Monday to Friday.
    Weekday(i64, i64),
}

impl Every {
    /// Whether something that was asked for at the time `checked` can be another one at the time `at`
    pub fn is_due(self, checked: i64, at: i64) -> bool {
        let (hour, minute) = match self {
            Self::Seconds(count) => return at - checked >= count,
            Self::Weekday(hour, minute) => (hour, minute),
        };
        let today = at.div_euclid(DAY);
        // The first day was a Thursday.
        let is_weekday = |day: &i64| !matches!((day + 4).rem_euclid(7), 0 | 6);
        let days = (0..5).map(|back| today - back).filter(is_weekday);
        let mut times = days.map(|day| day * DAY + hour * 3600 + minute * 60);
        times.find(|t| *t <= at).is_some_and(|last| checked < last)
    }
}

/// Something that a source can be asked for
#[derive(Clone, PartialEq)]
pub struct Ask {
    /// What it is kept as
    pub key: String,
    /// There can be a key for the source in it, so it must not be in a log.
    pub url: String,
    /// What it has to be about. If something is missing in the last answer, it is asked again at once.
    pub about: Vec<String>,
    pub every: Every,
    /// How old it has to be, in seconds, if someone wants to have a newer one. If nobody can, there is none.
    pub least: Option<i64>,
}

/// What someone looks at
pub struct Wanted<'a> {
    /// Those of the list, only of the kind that the source is for
    pub items: Vec<&'a Item>,
    pub shown: Option<(&'a Item, Range)>,
    /// What people want to have prices in
    pub currency: &'a str,
    pub secret: &'a str,
}

/// What was in an answer, as it is kept
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Data {
    Coins(HashMap<String, Coin>),
    Points(Vec<Point>),
    Bars(Vec<Bar>),
    Rates(Vec<Rates>),
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Coin {
    pub price: f64,
    pub change: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub volume: Option<f64>,
    pub cap: Option<f64>,
    pub best: Option<f64>,
    pub at: i64,
    /// Every hour of the last week
    pub line: Vec<f64>,
}

/// A day at a stock exchange
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub at: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// What a euro was worth on a day
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub at: i64,
    pub rates: BTreeMap<String, f64>,
}

/// One that was found
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub item: Item,
    /// What tells it from others with the same name
    pub detail: String,
}

pub enum Find {
    /// It is known here.
    Here(Vec<Found>),
    /// The address that has to be asked
    Online(String),
}

/// How many requests there can be in how many seconds
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub most: usize,
    pub within: i64,
}

pub trait Source: Sync {
    fn kind(&self) -> Kind;
    /// Also what its settings begin with
    fn name(&self) -> &'static str;
    fn label(&self) -> &'static str;
    /// The only computer that is asked, which people have to agree to
    fn host(&self) -> &'static str;
    /// What it hears about, for the question before the first time
    fn hears(&self) -> &'static str;
    /// Who has to be named next to the prices, and their page
    fn credit(&self) -> [&'static str; 2];
    fn pace(&self) -> Pace;
    /// Whether people need a key of their own
    fn needs_key(&self) -> bool {
        false
    }
    /// Whether it may be asked again while nobody does anything
    fn polls(&self) -> bool {
        true
    }
    /// From the shortest to the longest
    fn ranges(&self) -> &'static [Range];
    /// Everything that is needed for what someone looks at, the most important first
    fn wants(&self, wanted: &Wanted) -> Vec<Ask>;
    /// Read the answer about something with this key.
    fn read(&self, key: &str, body: &[u8]) -> Result<Data, Trouble>;
    fn quote(&self, item: &Item, currency: &str, store: &Store) -> Option<Quote>;
    fn points(&self, item: &Item, range: Range, currency: &str, store: &Store) -> Vec<Point>;
    fn find(&self, text: &str, currency: &str, secret: &str) -> Find;
    fn found(&self, body: &[u8]) -> Result<Vec<Found>, Trouble>;
}

static ALL: [&dyn Source; 3] = [
    &alpha_vantage::AlphaVantage,
    &ecb::Ecb,
    &coingecko::CoinGecko,
];

pub fn all() -> impl Iterator<Item = &'static dyn Source> {
    ALL.iter().copied()
}

/// Who knows about this kind
pub fn of(kind: Kind) -> &'static dyn Source {
    match kind {
        Kind::Shares => ALL[0],
        Kind::Currencies => ALL[1],
        Kind::Crypto => ALL[2],
    }
}

/// The start of a day like `2026-12-24` in UTC
fn day(text: &str) -> Option<i64> {
    let date: Date = text.trim().parse().ok()?;
    let start = date.to_zoned(TimeZone::UTC).ok()?;
    Some(start.timestamp().as_second())
}

/// A number that makes sense, also if it is written as text
fn number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::String(text) => text.trim().parse().ok()?,
        other => other.as_f64()?,
    };
    number.is_finite().then_some(number)
}

fn json(body: &[u8]) -> Result<Value, Trouble> {
    serde_json::from_slice(body).map_err(|_| Trouble::Broken)
}

/// Text of others, as it can be shown in a line
fn text(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default();
    let text = text.chars().filter(|c| !c.is_control()).take(120);
    text.collect::<String>().trim().to_owned()
}

/// Part of an address
fn encoded(text: &str) -> String {
    byo_kit::uri::encode(text.as_bytes()).replace('/', "%2F")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays() {
        let at = |date: &str, hour: i64| day(date).unwrap() + hour * 3600;
        let every = Every::Weekday(15, 15);
        // Thursday, December 24
        let checked = at("2026-12-24", 10);
        assert!(!every.is_due(checked, at("2026-12-24", 15)));
        assert!(every.is_due(checked, at("2026-12-24", 16)));
        // Nothing is new on the weekend.
        let friday = at("2026-12-25", 16);
        assert!(!every.is_due(friday, at("2026-12-27", 23)));
        assert!(!every.is_due(friday, at("2026-12-28", 10)));
        assert!(every.is_due(friday, at("2026-12-28", 16)));
        assert!(Every::Seconds(60).is_due(0, 60));
        assert!(!Every::Seconds(60).is_due(0, 59));
    }

    #[test]
    fn each_kind_has_its_own() {
        for kind in Kind::ALL {
            let source = of(kind);
            assert_eq!(source.kind(), kind);
            assert!(source.ranges().is_sorted());
            assert!(source.credit()[1].starts_with("https://"));
        }
        assert_eq!(all().count(), Kind::ALL.len());
    }

    #[test]
    fn pieces() {
        assert_eq!(encoded("a/b c&d=ü"), "a%2Fb%20c%26d%3D%C3%BC");
        assert_eq!(number(&Value::from("1.5")), Some(1.5));
        assert_eq!(number(&Value::from("NaN")), None);
        assert_eq!(number(&Value::Null), None);
        assert_eq!(day("2026-12-24"), Some(1_798_070_400));
        assert_eq!(day("x"), None);
    }
}
