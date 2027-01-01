//! Exchange rates from the European Central Bank, which has new ones on each working day.
//!
//! It only has files with all currencies, so it never hears which ones someone looks at. All rates are for one euro,
//! and those between two others follow from that.

use std::collections::BTreeMap;

use super::{Ask, Data, Every, Find, Found, Pace, Rates, Source, Trouble, Wanted, day};
use crate::item::{Item, Kind, Point, Quote, Range, Unit, When, since};
use crate::store::Store;
use byo_kit::{tr, tr_later, tr_now};

const FILES: &str = "https://www.ecb.europa.eu/stats/eurofxref";
/// The last 90 days, and everything since 1999
const RECENT: &str = "ecb-recent";
const HISTORY: &str = "ecb-history";

/// How many days of the long file are kept in full. Of those before, there is one for each week.
const FULL: usize = 280;

/// How many are shown for a search
const MOST: usize = 16;

/// Those that the bank has rates for now
const CURRENCIES: [(&str, &str); 30] = [
    ("EUR", tr_later!("euro")),
    ("USD", tr_later!("US dollar")),
    ("GBP", tr_later!("British pound")),
    ("JPY", tr_later!("Japanese yen")),
    ("CHF", tr_later!("Swiss franc")),
    ("AUD", tr_later!("Australian dollar")),
    ("BRL", tr_later!("Brazilian real")),
    ("CAD", tr_later!("Canadian dollar")),
    ("CNY", tr_later!("Chinese yuan")),
    ("CZK", tr_later!("Czech koruna")),
    ("DKK", tr_later!("Danish krone")),
    ("HKD", tr_later!("Hong Kong dollar")),
    ("HUF", tr_later!("Hungarian forint")),
    ("IDR", tr_later!("Indonesian rupiah")),
    ("ILS", tr_later!("Israeli shekel")),
    ("INR", tr_later!("Indian rupee")),
    ("ISK", tr_later!("Icelandic króna")),
    ("KRW", tr_later!("South Korean won")),
    ("MXN", tr_later!("Mexican peso")),
    ("MYR", tr_later!("Malaysian ringgit")),
    ("NOK", tr_later!("Norwegian krone")),
    ("NZD", tr_later!("New Zealand dollar")),
    ("PHP", tr_later!("Philippine peso")),
    ("PLN", tr_later!("Polish złoty")),
    ("RON", tr_later!("Romanian leu")),
    ("SEK", tr_later!("Swedish krona")),
    ("SGD", tr_later!("Singapore dollar")),
    ("THB", tr_later!("Thai baht")),
    ("TRY", tr_later!("Turkish lira")),
    ("ZAR", tr_later!("South African rand")),
];

pub struct Ecb;

type Currency = (&'static str, &'static str);

/// The name of a pair such as `USD/EUR`, in the language of whoever reads it
pub fn pair_name(symbol: &str) -> Option<String> {
    let (from, to) = symbol.split_once('/')?;
    let name = |code: &str| {
        CURRENCIES
            .iter()
            .find(|c| c.0 == code)
            .map(|c| tr_now!(c.1))
    };
    // Translators: What one currency is worth in another
    let name = tr!("{from} to {to}", from = name(from)?, to = name(to)?);
    Some(byo_kit::formats::capital(&name))
}

/// A pair, such as what a dollar is in euros
fn pair(from: Currency, to: Currency) -> Found {
    let symbol = format!("{}/{}", from.0, to.0);
    Found {
        detail: symbol.clone(),
        item: Item {
            kind: Kind::Currencies,
            short: symbol.clone(),
            name: pair_name(&symbol).unwrap_or_default(),
            symbol,
            currency: to.0.to_owned(),
        },
    }
}

/// Pairs for a text such as `usd`, `pound`, or `USD/JPY`
fn search(text: &str, home: &str) -> Vec<Found> {
    let text = text.trim().to_lowercase();
    let code = |code: &str| {
        CURRENCIES
            .into_iter()
            .find(|c| c.0.eq_ignore_ascii_case(code))
    };
    let words = text.split(|c: char| !c.is_alphanumeric());
    let codes: Vec<_> = words.filter_map(code).collect();
    if let [from, to] = codes[..]
        && from != to
    {
        return vec![pair(from, to), pair(to, from)];
    }
    // “EURUSD” is usual, too.
    if text.is_ascii() && text.len() == 6 {
        let (from, to) = text.split_at(3);
        if let (Some(from), Some(to)) = (code(from), code(to))
            && from != to
        {
            return vec![pair(from, to), pair(to, from)];
        }
    }
    let home = code(home).unwrap_or(CURRENCIES[0]);
    let fits = |c: &Currency| {
        let has = |name: &str| name.to_lowercase().contains(&text);
        c.0.to_lowercase().starts_with(&text) || has(c.1) || has(tr_now!(c.1))
    };
    let found = CURRENCIES.into_iter().filter(fits);
    let found = found.map(|c| match c == home {
        // What is home is worth in something else
        true if c.0 == "USD" => pair(c, CURRENCIES[0]),
        true => pair(c, CURRENCIES[1]),
        false => pair(c, home),
    });
    found.take(MOST).collect()
}

/// The value of something like `rate='1.0695'` in a tag
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}="))? + name.len() + 2;
    let quote = tag[at..]
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))?;
    tag[at + 1..].split(quote).next()
}

/// The file is always written in the same way, so there is no need for all of XML. The oldest day comes first in
/// the answer.
fn read(text: &str) -> Vec<Rates> {
    let mut days: Vec<Rates> = Vec::new();
    for tag in text.split("<Cube").skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        if let Some(at) = attribute(tag, "time").and_then(day) {
            days.push(Rates {
                at,
                rates: BTreeMap::new(),
            });
        }
        let rate = attribute(tag, "rate").and_then(|r| r.parse().ok());
        let rate = rate.filter(|r: &f64| r.is_finite() && *r > 0.0);
        if let (Some(code), Some(rate), Some(day)) =
            (attribute(tag, "currency"), rate, days.last_mut())
        {
            day.rates.insert(code.to_owned(), rate);
        }
    }
    days.retain(|d| !d.rates.is_empty());
    days.sort_by_key(|d| d.at);
    days
}

/// Without most of what is long ago, as nobody could see it in a chart
fn thin(days: Vec<Rates>) -> Vec<Rates> {
    let full = days.len().saturating_sub(FULL);
    let kept = days.into_iter().enumerate();
    let kept = kept.filter(|(i, _)| *i >= full || i.is_multiple_of(5));
    kept.map(|(_, day)| day).collect()
}

/// What one of the first currency was in the second one
fn rate(day: &Rates, item: &Item) -> Option<f64> {
    let (from, to) = item.symbol.split_once('/')?;
    let of = |code: &str| match code {
        "EUR" => Some(1.0),
        code => day.rates.get(code).copied(),
    };
    Some(of(to)? / of(from)?)
}

fn points_of(key: &str, item: &Item, store: &Store) -> Vec<Point> {
    let Some(kept) = store.get(key) else {
        return Vec::new();
    };
    let Data::Rates(days) = &kept.data else {
        return Vec::new();
    };
    let point = |day: &Rates| {
        Some(Point {
            at: day.at,
            value: rate(day, item)?,
        })
    };
    days.iter().filter_map(point).collect()
}

impl Source for Ecb {
    fn kind(&self) -> Kind {
        Kind::Currencies
    }

    fn name(&self) -> &'static str {
        "ecb"
    }

    fn label(&self) -> &'static str {
        tr!("The European Central Bank")
    }

    fn host(&self) -> &'static str {
        "www.ecb.europa.eu"
    }

    fn hears(&self) -> String {
        tr!(
            "Your IP address, but not which currencies you follow, is sent to {host}, a server of the European \
             Central Bank. Nothing is sent until you agree.",
            host = self.host()
        )
    }

    fn credit(&self) -> [&'static str; 2] {
        [
            tr!("Source: European Central Bank"),
            "https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html",
        ]
    }

    fn pace(&self) -> Pace {
        Pace {
            most: 2,
            within: 10,
        }
    }

    fn ranges(&self) -> &'static [Range] {
        &[
            Range::Week,
            Range::Month,
            Range::Quarter,
            Range::Year,
            Range::Five,
            Range::All,
        ]
    }

    fn wants(&self, wanted: &Wanted) -> Vec<Ask> {
        let mut asks = Vec::new();
        if !wanted.items.is_empty() || wanted.shown.is_some() {
            asks.push(Ask {
                key: RECENT.into(),
                url: format!("{FILES}/eurofxref-hist-90d.xml"),
                about: Vec::new(),
                // They are there at about 16:00 in Frankfurt.
                every: Every::Weekday(15, 15),
                least: Some(300),
            });
        }
        if wanted
            .shown
            .is_some_and(|(_, range)| range > Range::Quarter)
        {
            asks.push(Ask {
                key: HISTORY.into(),
                url: format!("{FILES}/eurofxref-hist.xml"),
                about: Vec::new(),
                // The last days are in the other file, which goes back for longer than this.
                every: Every::Seconds(30 * super::DAY),
                least: None,
            });
        }
        asks
    }

    fn read(&self, key: &str, body: &[u8]) -> Result<Data, Trouble> {
        let text = std::str::from_utf8(body).map_err(|_| Trouble::Broken)?;
        let days = read(text);
        match days.is_empty() {
            true => Err(Trouble::Broken),
            false if key == HISTORY => Ok(Data::Rates(thin(days))),
            false => Ok(Data::Rates(days)),
        }
    }

    fn quote(&self, item: &Item, _: &str, store: &Store) -> Option<Quote> {
        let points = points_of(RECENT, item, store);
        let last = *points.last()?;
        let before = points.len().checked_sub(2).map(|at| points[at]);
        let (from, to) = item.symbol.split_once('/')?;
        let unit = |code: &str| Unit {
            currency: code.to_owned(),
            is_rate: true,
        };
        let line: Vec<_> = points.iter().map(|p| p.value).collect();
        let high = line.iter().copied().fold(f64::MIN, f64::max);
        let low = line.iter().copied().fold(f64::MAX, f64::min);
        let to_unit = unit(to);
        let mut rows = vec![
            (
                tr!("Inverse rate"),
                format!("1 {to} = {} {from}", unit(from).show(1.0 / last.value)),
            ),
            (tr!("90-day high"), to_unit.show(high)),
            (tr!("90-day low"), to_unit.show(low)),
        ];
        rows.extend(before.map(|b| (tr!("Previous rate"), to_unit.show(b.value))));
        Some(Quote {
            unit: to_unit,
            price: last.value,
            before: before.map(|b| b.value),
            since: before.map_or(String::new(), |b| {
                // Translators: How much the price has changed since {day}, such as “Wed, 23 Dec”
                tr!("since {day}", day = crate::words::day(b.at))
            }),
            when: When::Rate(last.at),
            rows,
            line: since(&points, Range::Month)
                .iter()
                .map(|p| p.value)
                .collect(),
        })
    }

    fn points(&self, item: &Item, range: Range, _: &str, store: &Store) -> Vec<Point> {
        let recent = points_of(RECENT, item, store);
        if range <= Range::Quarter {
            return since(&recent, range);
        }
        let mut all = points_of(HISTORY, item, store);
        // Without it, there would only be a piece of what was asked for.
        let Some(last) = all.last().map(|p| p.at) else {
            return Vec::new();
        };
        all.extend(recent.into_iter().filter(|p| p.at > last));
        since(&all, range)
    }

    fn find(&self, text: &str, currency: &str, _: &str) -> Find {
        Find::Here(search(text, currency))
    }

    fn found(&self, _: &[u8]) -> Result<Vec<Found>, Trouble> {
        Err(Trouble::Broken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Kept;

    const FILE: &str = r#"<?xml version="1.0"?><gesmes:Envelope><gesmes:subject>Reference rates</gesmes:subject>
        <Cube><Cube time="2026-12-24"><Cube currency="USD" rate="1.0695"/><Cube currency='JPY' rate='173.21'/></Cube>
        <Cube time="2026-12-23"><Cube currency="USD" rate="1.0700"/><Cube currency="JPY" rate="N/A"/></Cube>
        </Cube></gesmes:Envelope>"#;

    fn item(symbol: &str) -> Item {
        search(symbol, "eur").swap_remove(0).item
    }

    #[test]
    fn rates() {
        let mut store = Store::in_memory();
        let data = Ecb.read(RECENT, FILE.as_bytes()).unwrap();
        store.put(RECENT, Kept::new(data, 0));
        let quote = Ecb.quote(&item("eur/usd"), "eur", &store).unwrap();
        assert_eq!((quote.price, quote.before), (1.0695, Some(1.07)));
        assert_eq!(quote.when, When::Rate(1_798_070_400));
        assert_eq!(quote.since, "since Wed, 23 Dec");
        assert_eq!(quote.rows[0].1, "1 USD = 0.93502 EUR");
        assert_eq!(quote.change_text().unwrap(), "−0.0005 (−0.05%)");
        // Between two that aren't the euro
        let quote = Ecb.quote(&item("usd/jpy"), "eur", &store).unwrap();
        assert_eq!(quote.unit.show(quote.price), "161.95");
        assert_eq!(quote.before, None);
        assert_eq!(Ecb.read(RECENT, b"<html>"), Err(Trouble::Broken));
    }

    #[test]
    fn long_ago() {
        let mut store = Store::in_memory();
        let day = |at: i64, rate: f64| Rates {
            at: at * 86400,
            rates: [("USD".to_owned(), rate)].into(),
        };
        let item = item("eur/usd");
        let recent = Data::Rates(vec![day(1000, 1.0), day(1001, 1.0)]);
        store.put(RECENT, Kept::new(recent, 0));
        assert!(Ecb.points(&item, Range::Year, "eur", &store).is_empty());
        let old: Vec<_> = (0..1001).map(|at| day(at, 2.0)).collect();
        let old = thin(old);
        assert_eq!(old.len(), FULL + (1001 - FULL).div_ceil(5));
        store.put(HISTORY, Kept::new(Data::Rates(old), 0));
        let all = Ecb.points(&item, Range::All, "eur", &store);
        assert_eq!(
            all.last().map(|p| (p.at / 86400, p.value)),
            Some((1001, 1.0))
        );
        assert_eq!(Ecb.points(&item, Range::Month, "eur", &store).len(), 2);
    }

    #[test]
    fn finding() {
        let symbols = |text: &str, home: &str| -> Vec<String> {
            let found = search(text, home).into_iter();
            found.map(|f| f.item.symbol).collect()
        };
        assert_eq!(symbols("USD / jpy", "eur"), ["USD/JPY", "JPY/USD"]);
        assert_eq!(symbols("eurusd", "eur"), ["EUR/USD", "USD/EUR"]);
        assert_eq!(symbols("pound", "eur"), ["GBP/EUR"]);
        assert_eq!(symbols("euro", "eur"), ["EUR/USD"]);
        assert_eq!(symbols("us dollar", "usd"), ["USD/EUR"]);
        assert!(symbols("krone", "eur").len() == 2 && symbols("xyz", "eur").is_empty());
        let found = search("usd", "eur").swap_remove(0);
        assert_eq!(found.item.name, "US dollar to euro");
        assert_eq!(item("eur/usd").name, "Euro to US dollar");
    }

    #[test]
    fn what_is_asked() {
        let item = item("eur/usd");
        let wanted = |range| Wanted {
            items: vec![&item],
            shown: Some((&item, range)),
            currency: "eur",
            secret: "",
        };
        assert_eq!(Ecb.wants(&wanted(Range::Month)).len(), 1);
        let asks = Ecb.wants(&wanted(Range::All));
        assert_eq!(asks.len(), 2);
        // Nothing says what it is about.
        assert!(asks.iter().all(|a| !a.url.contains("USD")));
    }
}
