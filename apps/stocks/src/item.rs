//! What one can follow, and what is known about it.

use serde::{Deserialize, Serialize};

use crate::words;
use byo_kit::tr;

/// Each kind has its own source of prices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Shares,
    Currencies,
    Crypto,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Shares, Self::Currencies, Self::Crypto];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shares => "shares",
            Self::Currencies => "currencies",
            Self::Crypto => "crypto",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shares => tr!("Shares and funds"),
            Self::Currencies => tr!("Currencies"),
            Self::Crypto => tr!("Crypto"),
        }
    }

    pub fn find(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    /// What the source calls it: `IBM`, `USD/EUR` or `bitcoin`
    pub symbol: String,
    /// What people call it, such as `BTC`
    pub short: String,
    pub name: String,
    /// What its price is in, if that is always the same
    #[serde(default)]
    pub currency: String,
}

/// Which one it is, as everything else can change
pub type Id = (Kind, String);

impl Item {
    /// Its name as people see it. Those of currencies are in their language, even if it was another one when it was added.
    pub fn title(&self) -> String {
        match self.kind {
            Kind::Currencies => crate::sources::pair_name(&self.symbol),
            _ => None,
        }
        .unwrap_or_else(|| self.name.clone())
    }

    pub fn id(&self) -> Id {
        (self.kind, self.symbol.clone())
    }

    pub fn is(&self, id: &Id) -> bool {
        self.kind == id.0 && self.symbol == id.1
    }
}

/// How much time a chart is about
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Range {
    Day,
    Week,
    Month,
    Quarter,
    Year,
    Five,
    All,
}

impl Range {
    pub const ALL: [Self; 7] = [
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::Year,
        Self::Five,
        Self::All,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
            Self::Five => "five",
            Self::All => "all",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => {
                // Translators: 1 day, as short as possible, for a button
                tr!("1D")
            }
            Self::Week => {
                // Translators: 1 week, as short as possible, for a button
                tr!("1W")
            }
            Self::Month => {
                // Translators: 1 month, as short as possible, for a button
                tr!("1M")
            }
            Self::Quarter => {
                // Translators: 3 months, as short as possible, for a button
                tr!("3M")
            }
            Self::Year => {
                // Translators: 1 year, as short as possible, for a button
                tr!("1Y")
            }
            Self::Five => {
                // Translators: 5 years, as short as possible, for a button
                tr!("5Y")
            }
            Self::All => tr!("All"),
        }
    }

    pub fn find(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }

    /// How many days it goes back
    pub fn days(self) -> i64 {
        match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 31,
            Self::Quarter => 92,
            Self::Year => 366,
            Self::Five => 5 * 366,
            Self::All => 366_000,
        }
    }

    /// This one, or the nearest one that a source has
    pub fn within(self, all: &[Self]) -> Self {
        match (all.first(), all.last()) {
            (Some(first), Some(last)) => self.clamp(*first, *last),
            _ => self,
        }
    }
}

/// What a price is in
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub currency: String,
    /// It says what one currency is worth in another, which has more digits.
    pub is_rate: bool,
}

/// When a price was right, in seconds. Of days, it is their start in UTC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    At(i64),
    Close(i64),
    Rate(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub unit: Unit,
    pub price: f64,
    /// The price that it is compared with, and since when that was, in words
    pub before: Option<f64>,
    pub since: String,
    pub when: When,
    /// More about it, with labels
    pub rows: Vec<(&'static str, String)>,
    /// The last days or weeks, for the small chart
    pub line: Vec<f64>,
}

impl Quote {
    pub fn change(&self) -> Option<f64> {
        self.before.map(|b| self.price - b)
    }

    pub fn percent(&self) -> Option<f64> {
        percent(self.before?, self.price)
    }

    /// Like “+1.23 (+0.45%)”
    pub fn change_text(&self) -> Option<String> {
        let change = self.unit.change(self.change()?, self.price);
        Some(match self.percent() {
            Some(percent) => format!("{change} ({})", words::percent(percent)),
            None => change,
        })
    }
}

/// How much more something is than before
pub fn percent(from: f64, to: f64) -> Option<f64> {
    let share = (to - from) / from * 100.0;
    (from > 0.0 && share.is_finite()).then_some(share)
}

/// A price at some moment, in seconds
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: i64,
    pub value: f64,
}

/// The points from this many days before the last one
pub fn since(points: &[Point], range: Range) -> Vec<Point> {
    let Some(last) = points.last() else {
        return Vec::new();
    };
    let first = last.at - range.days() * 86400;
    points.iter().filter(|p| p.at >= first).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let some = [Range::Week, Range::Month, Range::Year];
        assert_eq!(Range::Day.within(&some), Range::Week);
        assert_eq!(Range::All.within(&some), Range::Year);
        assert_eq!(Range::Month.within(&some), Range::Month);
        assert_eq!(Range::find("quarter"), Some(Range::Quarter));
        let points: Vec<_> = (0..40)
            .map(|day| Point {
                at: day * 86400,
                value: 1.0,
            })
            .collect();
        assert_eq!(since(&points, Range::Week).len(), 8);
        assert_eq!(since(&points, Range::Year).len(), 40);
        assert!(since(&[], Range::Week).is_empty());
    }

    #[test]
    fn changes() {
        assert_eq!(percent(50.0, 51.0), Some(2.0));
        assert_eq!(percent(0.0, 51.0), None);
    }
}
