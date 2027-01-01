//! Prices of crypto from CoinGecko, whose public API needs no key.
//!
//! It allows about five requests a minute, and nobody should ask it by the clock. So all coins are in one request,
//! and there is only one when someone looks.

use serde_json::Value;

use super::{
    Ask, Coin, Data, Every, Find, Found, Pace, Source, Trouble, Wanted, encoded, json, number, text,
};
use crate::item::{Item, Kind, Point, Quote, Range, Unit, When, since};
use crate::store::Store;
use byo_kit::tr;

const API: &str = "https://api.coingecko.com/api/v3";

/// How many are asked for at once, which is as many as one page has
const MOST: usize = 250;

pub struct CoinGecko;

fn list_key(currency: &str) -> String {
    format!("coins-{currency}")
}

/// Which chart has this range in it, in days. The week is in the list already.
fn chart_days(range: Range) -> Option<u32> {
    match range {
        Range::Day => Some(1),
        Range::Week => None,
        Range::Month | Range::Quarter => Some(90),
        Range::Year | Range::Five | Range::All => Some(365),
    }
}

fn chart_key(coin: &str, currency: &str, days: u32) -> String {
    format!("coin-{coin}-{currency}-{days}")
}

fn coin(value: &Value) -> Option<(String, Coin)> {
    let of = |name: &str| number(&value[name]);
    let time: jiff::Timestamp = value["last_updated"].as_str()?.parse().ok()?;
    let line = value["sparkline_in_7d"]["price"].as_array();
    let coin = Coin {
        price: of("current_price")?,
        change: of("price_change_24h"),
        high: of("high_24h"),
        low: of("low_24h"),
        volume: of("total_volume"),
        cap: of("market_cap").filter(|c| *c > 0.0),
        best: of("ath"),
        at: time.as_second(),
        line: line.into_iter().flatten().filter_map(number).collect(),
    };
    Some((value["id"].as_str()?.to_owned(), coin))
}

impl CoinGecko {
    fn coin(item: &Item, currency: &str, store: &Store) -> Option<Coin> {
        match &store.get(&list_key(currency))?.data {
            Data::Coins(coins) => coins.get(&item.symbol).cloned(),
            _ => None,
        }
    }
}

impl Source for CoinGecko {
    fn kind(&self) -> Kind {
        Kind::Crypto
    }

    fn name(&self) -> &'static str {
        "coingecko"
    }

    fn label(&self) -> &'static str {
        "CoinGecko"
    }

    fn host(&self) -> &'static str {
        "api.coingecko.com"
    }

    fn hears(&self) -> String {
        tr!(
            "The coins you follow or search for and your IP address are sent to {host}, a server of CoinGecko. \
             Nothing is sent until you agree.",
            host = self.host()
        )
    }

    fn credit(&self) -> [&'static str; 2] {
        // The terms want these words.
        [tr!("Powered by CoinGecko"), "https://www.coingecko.com"]
    }

    fn pace(&self) -> Pace {
        Pace {
            most: 4,
            within: 60,
        }
    }

    fn polls(&self) -> bool {
        false
    }

    fn ranges(&self) -> &'static [Range] {
        &[
            Range::Day,
            Range::Week,
            Range::Month,
            Range::Quarter,
            Range::Year,
        ]
    }

    fn wants(&self, wanted: &Wanted) -> Vec<Ask> {
        let currency = wanted.currency;
        let mut asks = Vec::new();
        let mut ids: Vec<_> = wanted.items.iter().map(|i| i.symbol.clone()).collect();
        ids.sort();
        ids.dedup();
        ids.truncate(MOST);
        if !ids.is_empty() {
            let list: Vec<_> = ids.iter().map(|i| encoded(i)).collect();
            let list = list.join(",");
            asks.push(Ask {
                key: list_key(currency),
                url: format!(
                    "{API}/coins/markets?vs_currency={currency}&ids={list}&sparkline=true&per_page={MOST}"
                ),
                about: ids,
                every: Every::Seconds(300),
                least: Some(60),
            });
        }
        if let Some((item, range)) = wanted.shown
            && let Some(days) = chart_days(range)
        {
            let id = encoded(&item.symbol);
            let (every, least) = match days {
                1 => (600, 120),
                90 => (3600, 600),
                _ => (12 * 3600, 3600),
            };
            asks.push(Ask {
                key: chart_key(&item.symbol, currency, days),
                url: format!("{API}/coins/{id}/market_chart?vs_currency={currency}&days={days}"),
                about: Vec::new(),
                every: Every::Seconds(every),
                least: Some(least),
            });
        }
        asks
    }

    fn read(&self, key: &str, body: &[u8]) -> Result<Data, Trouble> {
        let data = json(body)?;
        if key.starts_with("coins-") {
            let coins = data.as_array().ok_or(Trouble::Broken)?;
            return Ok(Data::Coins(coins.iter().filter_map(coin).collect()));
        }
        let points = data["prices"].as_array().ok_or(Trouble::Broken)?;
        let point = |p: &Value| {
            Some(Point {
                at: number(&p[0])? as i64 / 1000,
                value: number(&p[1])?,
            })
        };
        Ok(Data::Points(points.iter().filter_map(point).collect()))
    }

    fn quote(&self, item: &Item, currency: &str, store: &Store) -> Option<Quote> {
        let coin = Self::coin(item, currency, store)?;
        let unit = Unit::money(currency);
        let price = |value: Option<f64>| value.map(|v| unit.show(v));
        let large = |value: Option<f64>| value.map(|v| unit.show_large(v));
        let rows = [
            (tr!("24-hour high"), price(coin.high)),
            (tr!("24-hour low"), price(coin.low)),
            (tr!("24-hour volume"), large(coin.volume)),
            (tr!("Market cap"), large(coin.cap)),
            (tr!("All-time high"), price(coin.best)),
        ];
        let rows = rows.into_iter().filter_map(|(l, v)| Some((l, v?)));
        Some(Quote {
            price: coin.price,
            before: coin.change.map(|c| coin.price - c),
            since: "past 24 hours".to_owned(),
            when: When::At(coin.at),
            rows: rows.collect(),
            line: coin.line,
            unit,
        })
    }

    fn points(&self, item: &Item, range: Range, currency: &str, store: &Store) -> Vec<Point> {
        let Some(days) = chart_days(range) else {
            let Some(coin) = Self::coin(item, currency, store) else {
                return Vec::new();
            };
            // They say only that these are the last seven days.
            let count = coin.line.len() as i64;
            let step = 7 * super::DAY / (count - 1).max(1);
            let points = coin.line.iter().zip(0..);
            let points = points.map(|(value, i)| Point {
                at: coin.at - (count - 1 - i) * step,
                value: *value,
            });
            return points.collect();
        };
        let kept = store.get(&chart_key(&item.symbol, currency, days));
        match kept.as_ref().map(|k| &k.data) {
            Some(Data::Points(points)) => since(points, range),
            _ => Vec::new(),
        }
    }

    fn find(&self, text: &str, _: &str, _: &str) -> Find {
        Find::Online(format!("{API}/search?query={}", encoded(text)))
    }

    fn found(&self, body: &[u8]) -> Result<Vec<Found>, Trouble> {
        let data = json(body)?;
        let coins = data["coins"].as_array().ok_or(Trouble::Broken)?;
        let one = |coin: &Value| {
            let symbol = coin["id"].as_str().filter(|id| !id.is_empty())?;
            let short = text(&coin["symbol"]).to_uppercase();
            Some(Found {
                detail: short.clone(),
                item: Item {
                    kind: Kind::Crypto,
                    symbol: symbol.to_owned(),
                    short,
                    name: text(&coin["name"]),
                    currency: String::new(),
                },
            })
        };
        Ok(coins.iter().filter_map(one).take(20).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Kept;

    const COINS: &str = r#"[{"id":"bitcoin","symbol":"btc","name":"Bitcoin","current_price":46278,
        "market_cap":923000000000,"total_volume":21000000000,"high_24h":46900.5,"low_24h":45700,
        "price_change_24h":435.2,"price_change_percentage_24h":0.949,"ath":107662,
        "last_updated":"2026-12-24T14:00:00.119Z","sparkline_in_7d":{"price":[45000,45500.5,46278]}},
        {"id":"odd","current_price":null,"last_updated":"2026-12-24T14:00:00Z"}]"#;

    fn bitcoin() -> Item {
        Item {
            kind: Kind::Crypto,
            symbol: "bitcoin".into(),
            short: "BTC".into(),
            name: "Bitcoin".into(),
            currency: String::new(),
        }
    }

    #[test]
    fn a_coin() {
        let item = bitcoin();
        let mut store = Store::in_memory();
        assert_eq!(CoinGecko.quote(&item, "eur", &store), None);
        let data = CoinGecko.read("coins-eur", COINS.as_bytes()).unwrap();
        store.put("coins-eur", Kept::new(data, 0));
        let quote = CoinGecko.quote(&item, "eur", &store).unwrap();
        assert_eq!(quote.change_text().unwrap(), "+435.20 (+0.95%)");
        assert_eq!(quote.when, When::At(1_798_120_800));
        assert!(quote.rows.contains(&("Market cap", "€923.00B".into())));
        let week = CoinGecko.points(&item, Range::Week, "eur", &store);
        assert_eq!(week.len(), 3);
        assert_eq!(week[2].at - week[0].at, 7 * 86400);
        assert_eq!(CoinGecko.quote(&item, "usd", &store), None);
        let chart = br#"{"prices":[[1798034400000,1.5],[1798120800000,2]]}"#;
        let key = "coin-bitcoin-eur-1";
        store.put(key, Kept::new(CoinGecko.read(key, chart).unwrap(), 0));
        let day = CoinGecko.points(&item, Range::Day, "eur", &store);
        assert_eq!((day.len(), day[1].value), (2, 2.0));
        assert_eq!(CoinGecko.read(key, b"Throttled"), Err(Trouble::Broken));
    }

    #[test]
    fn what_is_asked() {
        let mut other = bitcoin();
        other.symbol = "a&b".into();
        let item = bitcoin();
        let wanted = |range| Wanted {
            items: vec![&item, &other, &item],
            shown: Some((&item, range)),
            currency: "eur",
            secret: "",
        };
        // All are in one request, and the week as well.
        let asks = CoinGecko.wants(&wanted(Range::Week));
        assert_eq!(asks.len(), 1);
        assert!(
            asks[0].url.contains("&ids=a%26b,bitcoin&"),
            "{}",
            asks[0].url
        );
        let asks = CoinGecko.wants(&wanted(Range::Year));
        assert_eq!(asks[1].key, "coin-bitcoin-eur-365");
        assert!(
            asks[1]
                .url
                .ends_with("/coins/bitcoin/market_chart?vs_currency=eur&days=365")
        );
    }

    #[test]
    fn finding() {
        let body = br#"{"coins":[{"id":"bitcoin","name":"Bitcoin","symbol":"btc"},{"id":""}]}"#;
        let found = CoinGecko.found(body).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].item, bitcoin());
        assert_eq!(found[0].detail, "BTC");
    }
}
