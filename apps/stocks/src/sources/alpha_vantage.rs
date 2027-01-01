//! Prices of shares and funds from Alpha Vantage, with a free key that people get themselves.
//!
//! With that, there are 25 requests a day, and new prices once a day. So all that the list and the shorter charts
//! need is in one request for each symbol, which isn't made again before the next closing price is there.

use serde_json::Value;

use super::{
    Ask, Bar, Data, Every, Find, Found, Pace, Source, Trouble, Wanted, day, encoded, json, number,
    text,
};
use crate::item::{Item, Kind, Point, Quote, Range, Unit, When, since};
use crate::store::Store;
use crate::words;
use byo_kit::{tr, trc};

const API: &str = "https://www.alphavantage.co/query";

pub struct AlphaVantage;

fn daily(symbol: &str) -> String {
    format!("shares-daily-{symbol}")
}

fn weekly(symbol: &str) -> String {
    format!("shares-weekly-{symbol}")
}

/// Whatever is wrong comes with the status 200, and in words. The key can be in these, so nobody else gets them.
fn trouble(data: &Value) -> Option<Trouble> {
    if let Some(text) = data["Error Message"].as_str() {
        let is_key = text.contains("apikey");
        return Some(if is_key {
            Trouble::Key
        } else {
            Trouble::Unknown
        });
    }
    let text = data["Information"].as_str().or(data["Note"].as_str())?;
    let text = text.to_lowercase();
    let is_limit = ["rate limit", "per day", "per second", "per minute"];
    Some(match is_limit.iter().any(|l| text.contains(l)) {
        true => Trouble::Limit,
        false if text.contains("premium") => Trouble::Refused,
        false => Trouble::Key,
    })
}

/// The days or weeks in an answer. The oldest comes first in what this returns.
fn series<T>(data: &Value, name: &str, read: impl Fn(i64, &Value) -> Option<T>) -> Option<Vec<T>> {
    let mut all: Vec<_> = data[name].as_object()?.iter().collect();
    // These are dates, so this is right for text, too.
    all.sort_by_key(|(date, _)| *date);
    let all = all.into_iter();
    Some(all.filter_map(|(date, v)| read(day(date)?, v)).collect())
}

fn bar(at: i64, value: &Value) -> Option<Bar> {
    Some(Bar {
        at,
        open: number(&value["1. open"])?,
        high: number(&value["2. high"])?,
        low: number(&value["3. low"])?,
        close: number(&value["4. close"])?,
        volume: number(&value["5. volume"])?,
    })
}

fn week(at: i64, value: &Value) -> Option<Point> {
    // Without the jumps that there are if shares are split
    let value = number(&value["5. adjusted close"])?;
    Some(Point { at, value })
}

fn bars(item: &Item, store: &Store) -> Vec<Bar> {
    let kept = store.get(&daily(&item.symbol));
    match kept.as_ref().map(|k| &k.data) {
        Some(Data::Bars(bars)) => bars.clone(),
        _ => Vec::new(),
    }
}

fn closes(bars: &[Bar]) -> Vec<Point> {
    let point = |b: &Bar| Point {
        at: b.at,
        value: b.close,
    };
    bars.iter().map(point).collect()
}

impl Source for AlphaVantage {
    fn kind(&self) -> Kind {
        Kind::Shares
    }

    fn name(&self) -> &'static str {
        "alpha-vantage"
    }

    fn label(&self) -> &'static str {
        "Alpha Vantage"
    }

    fn host(&self) -> &'static str {
        "www.alphavantage.co"
    }

    fn hears(&self) -> String {
        tr!(
            "The symbols you follow or search for, your key and your IP address are sent to {host}, a server of \
             Alpha Vantage. Nothing is sent until you agree.",
            host = self.host()
        )
    }

    fn credit(&self) -> [&'static str; 2] {
        [
            tr!("Data from Alpha Vantage"),
            "https://www.alphavantage.co",
        ]
    }

    fn pace(&self) -> Pace {
        Pace { most: 1, within: 2 }
    }

    fn needs_key(&self) -> bool {
        true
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
        let secret = encoded(wanted.secret);
        let ask = |item: &Item, is_weekly: bool| {
            let symbol = &item.symbol;
            let (key, function, every) = match is_weekly {
                true => (
                    weekly(symbol),
                    "TIME_SERIES_WEEKLY_ADJUSTED",
                    Every::Seconds(6 * super::DAY),
                ),
                // The exchanges in New York are the last ones that close.
                false => (daily(symbol), "TIME_SERIES_DAILY", Every::Weekday(23, 30)),
            };
            let symbol = encoded(symbol);
            Ask {
                key,
                url: format!("{API}?function={function}&symbol={symbol}&apikey={secret}"),
                about: Vec::new(),
                every,
                // There would be nothing new, and one request less.
                least: None,
            }
        };
        let mut asks: Vec<Ask> = Vec::new();
        if let Some((item, range)) = wanted.shown {
            asks.push(ask(item, false));
            if range > Range::Quarter {
                asks.push(ask(item, true));
            }
        }
        for item in &wanted.items {
            let next = ask(item, false);
            if !asks.contains(&next) {
                asks.push(next);
            }
        }
        asks
    }

    fn read(&self, key: &str, body: &[u8]) -> Result<Data, Trouble> {
        let data = json(body)?;
        if let Some(trouble) = trouble(&data) {
            return Err(trouble);
        }
        let read = match key.starts_with("shares-weekly-") {
            true => series(&data, "Weekly Adjusted Time Series", week).map(Data::Points),
            false => series(&data, "Time Series (Daily)", bar).map(Data::Bars),
        };
        read.ok_or(Trouble::Unknown)
    }

    fn quote(&self, item: &Item, _: &str, store: &Store) -> Option<Quote> {
        let bars = bars(item, store);
        let last = bars.last()?.clone();
        let before = bars.len().checked_sub(2).map(|at| bars[at].clone());
        let unit = Unit::money(&item.currency);
        let mut rows = vec![
            (trc!("price", "Open"), unit.show(last.open)),
            (trc!("price", "High"), unit.show(last.high)),
            (trc!("price", "Low"), unit.show(last.low)),
        ];
        rows.extend(
            before
                .as_ref()
                .map(|b| (tr!("Previous close"), unit.show(b.close))),
        );
        rows.push((trc!("shares", "Volume"), words::large(last.volume)));
        let line = since(&closes(&bars), Range::Month);
        Some(Quote {
            unit,
            price: last.close,
            since: before.as_ref().map_or(String::new(), |b| {
                // Translators: How much the price has changed since {day}, such as “Wed, 23 Dec”
                tr!("since {day}", day = words::day(b.at))
            }),
            before: before.map(|b| b.close),
            when: When::Close(last.at),
            rows,
            line: line.iter().map(|p| p.value).collect(),
        })
    }

    fn points(&self, item: &Item, range: Range, _: &str, store: &Store) -> Vec<Point> {
        let days = closes(&bars(item, store));
        if range <= Range::Quarter {
            return since(&days, range);
        }
        let kept = store.get(&weekly(&item.symbol));
        let Some(Data::Points(weeks)) = kept.as_ref().map(|k| &k.data) else {
            return Vec::new();
        };
        let last = weeks.last().map_or(0, |p| p.at);
        let newer = days.iter().filter(|p| p.at > last);
        let all: Vec<_> = weeks.iter().chain(newer).copied().collect();
        since(&all, range)
    }

    fn find(&self, text: &str, _: &str, secret: &str) -> Find {
        let (text, secret) = (encoded(text), encoded(secret));
        Find::Online(format!(
            "{API}?function=SYMBOL_SEARCH&keywords={text}&apikey={secret}"
        ))
    }

    fn found(&self, body: &[u8]) -> Result<Vec<Found>, Trouble> {
        let data = json(body)?;
        if let Some(trouble) = trouble(&data) {
            return Err(trouble);
        }
        let all = data["bestMatches"].as_array().ok_or(Trouble::Broken)?;
        let one = |found: &Value| {
            let symbol = text(&found["1. symbol"]);
            let parts = [
                symbol.clone(),
                text(&found["4. region"]),
                text(&found["8. currency"]),
            ];
            let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
            (!symbol.is_empty()).then(|| Found {
                detail: parts.join(" · "),
                item: Item {
                    kind: Kind::Shares,
                    short: symbol.clone(),
                    symbol,
                    name: text(&found["2. name"]),
                    currency: text(&found["8. currency"]),
                },
            })
        };
        Ok(all.iter().filter_map(one).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Kept;

    const DAILY: &str = r#"{"Meta Data": {"2. Symbol": "IBM"}, "Time Series (Daily)": {
        "2026-12-24": {"1. open": "281.5900", "2. high": "285.7790", "3. low": "280.9850",
            "4. close": "284.5300", "5. volume": "1722487"},
        "2026-12-23": {"1. open": "281.5", "2. high": "282.4699", "3. low": "278.53",
            "4. close": "280.0800", "5. volume": "2000000"}}}"#;

    const WEEKLY: &str = r#"{"Weekly Adjusted Time Series": {
        "2026-12-18": {"4. close": "276.58", "5. adjusted close": "276.5800"},
        "2026-12-11": {"4. close": "550", "5. adjusted close": "275"}}}"#;

    fn ibm() -> Item {
        Item {
            kind: Kind::Shares,
            symbol: "IBM".into(),
            short: "IBM".into(),
            name: "International Business Machines Corp".into(),
            currency: "USD".into(),
        }
    }

    #[test]
    fn a_share() {
        let mut store = Store::in_memory();
        let data = AlphaVantage.read("shares-daily-IBM", DAILY.as_bytes());
        store.put("shares-daily-IBM", Kept::new(data.unwrap(), 0));
        let quote = AlphaVantage.quote(&ibm(), "eur", &store).unwrap();
        assert_eq!(quote.unit.show(quote.price), "$284.53");
        assert_eq!(quote.change_text().unwrap(), "+4.45 (+1.59%)");
        assert_eq!(quote.since, "since Wed, 23 Dec");
        assert!(quote.rows.contains(&("Volume", "1.72M".into())));
        assert!(
            AlphaVantage
                .points(&ibm(), Range::Year, "", &store)
                .is_empty()
        );
        let data = AlphaVantage.read("shares-weekly-IBM", WEEKLY.as_bytes());
        store.put("shares-weekly-IBM", Kept::new(data.unwrap(), 0));
        let year = AlphaVantage.points(&ibm(), Range::Year, "", &store);
        let year: Vec<_> = year.iter().map(|p| p.value).collect();
        assert_eq!(year, [275.0, 276.58, 280.08, 284.53]);
    }

    #[test]
    fn what_is_wrong() {
        let of = |text: &str| AlphaVantage.read("shares-daily-IBM", text.as_bytes());
        let limit = r#"{"Information": "We have detected your API key as ABC and our standard API rate limit is 25 requests per day."}"#;
        assert_eq!(of(limit), Err(Trouble::Limit));
        let key = r#"{"Information": "The **demo** API key is for demo purposes only."}"#;
        assert_eq!(of(key), Err(Trouble::Key));
        let key = r#"{"Error Message": "the parameter apikey is invalid or missing."}"#;
        assert_eq!(of(key), Err(Trouble::Key));
        let unknown = r#"{"Error Message": "Invalid API call. Please retry."}"#;
        assert_eq!(of(unknown), Err(Trouble::Unknown));
        assert_eq!(of("<html>"), Err(Trouble::Broken));
        assert_eq!(of("{}"), Err(Trouble::Unknown));
    }

    #[test]
    fn what_is_asked() {
        let item = ibm();
        let mut other = ibm();
        other.symbol = "A&B".into();
        let wanted = |range| Wanted {
            items: vec![&other, &item],
            shown: Some((&item, range)),
            currency: "eur",
            secret: "KEY",
        };
        let keys = |range| -> Vec<String> {
            let asks = AlphaVantage.wants(&wanted(range)).into_iter();
            asks.map(|a| a.key).collect()
        };
        assert_eq!(keys(Range::Week), ["shares-daily-IBM", "shares-daily-A&B"]);
        assert_eq!(keys(Range::All).len(), 3);
        let asks = AlphaVantage.wants(&wanted(Range::Week));
        assert!(
            asks[1].url.ends_with("&symbol=A%26B&apikey=KEY"),
            "{}",
            asks[1].url
        );
    }

    #[test]
    fn finding() {
        let body = r#"{"bestMatches": [{"1. symbol": "TSCO.LON", "2. name": "Tesco PLC", "3. type": "Equity",
            "4. region": "United Kingdom", "8. currency": "GBX"}]}"#;
        let found = AlphaVantage.found(body.as_bytes()).unwrap();
        assert_eq!(found[0].detail, "TSCO.LON · United Kingdom · GBX");
        assert_eq!(found[0].item.currency, "GBX");
        let Find::Online(url) = AlphaVantage.find("a b", "", "K") else {
            panic!("it isn't known here")
        };
        assert!(url.ends_with("&keywords=a%20b&apikey=K"), "{url}");
    }
}
