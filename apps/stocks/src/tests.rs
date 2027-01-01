use std::cell::RefCell;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

/// December 24, 2026, 14:00 UTC
const NOW: i64 = 1_798_120_800;

const COINS: &str = r#"[{"id":"bitcoin","current_price":46278,"price_change_24h":435.2,"high_24h":46900.5,
    "last_updated":"2026-12-24T13:55:00Z","sparkline_in_7d":{"price":[45000,45500.5,46278]}}]"#;

/// Keeps what would be asked.
#[derive(Clone, Default)]
struct Nobody(Rc<RefCell<Vec<Question>>>);

impl Web for Nobody {
    fn ask(&mut self, question: Question) {
        self.0.borrow_mut().push(question);
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    web: Nobody,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let web = Nobody::default();
        let kept = (Lists::in_memory(), Store::in_memory(), Key::in_memory());
        let time = (TimeZone::UTC, NOW);
        let mut app = App::new(out, "stocks".into(), Box::new(web.clone()), kept, time);
        app.show();
        let mut test = Self {
            app,
            take: Box::new(take),
            web,
        };
        test.send("!resize 0 body width=940 height=680");
        test
    }

    /// With Bitcoin, and allowed to ask for it
    fn with_bitcoin() -> Self {
        let mut t = Self::new();
        t.send("!change 0 preference-coingecko-allowed value=api.coingecko.com");
        t.send("!change 1 kind value=crypto");
        t.search("bitcoin");
        t.answer(
            200,
            r#"{"coins":[{"id":"bitcoin","name":"Bitcoin","symbol":"btc"}]}"#,
        );
        t.send("!press 0 found-0");
        t
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.app.commands(parse(text).unwrap()), "{text}");
        (self.take)()
    }

    fn search(&mut self, text: &str) -> String {
        let field = self.app.field;
        self.send(&format!("!change 0 find-{field} value={text} entered"))
    }

    /// The addresses that were asked since the last time, which stay to be answered
    fn asked(&self) -> Vec<String> {
        self.web.0.borrow().iter().map(|q| q.url.clone()).collect()
    }

    /// Answer the oldest question.
    fn answer(&mut self, status: u16, body: &str) -> String {
        let question = self.web.0.borrow_mut().remove(0);
        let source = sources::of(question.kind);
        let result = match (status, &question.about) {
            (200, About::Data(key)) => source
                .read(key, body.as_bytes())
                .map(|data| News::Data(data, "x".into())),
            (200, About::Search(_)) => source.found(body.as_bytes()).map(News::Found),
            (429, _) => Err(Trouble::Busy),
            _ => Err(Trouble::Offline),
        };
        self.app.answer(web::Answer {
            kind: question.kind,
            about: question.about,
            result,
            wait: None,
        });
        (self.take)()
    }

    fn later(&mut self, seconds: i64) -> String {
        self.app.now += seconds;
        self.app.fetch();
        self.app.draw();
        (self.take)()
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

#[test]
fn nothing_is_asked_before_a_yes() {
    let mut t = Test::new();
    t.send("!change 0 kind value=crypto");
    let out = t.search("bitcoin");
    has_all(
        &out,
        &[
            "+app-window consent",
            "only-people",
            "sent to api.coingecko.com",
        ],
    );
    assert!(t.asked().is_empty());
    let out = t.send("!press 0 consent-no");
    has_all(&out, &["-app-window consent", "Nothing was sent."]);
    assert!(t.asked().is_empty());
    // Enter again, with the same text
    let field = t.app.field;
    t.send(&format!(
        "!keydown 0 body key=Enter target=stocks:find-{field}"
    ));
    let out = t.send("!press 1 consent-yes");
    has_all(
        &out,
        &[".set preference-coingecko-allowed value=api.coingecko.com"],
    );
    let asked = t.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].ends_with("/search?query=bitcoin"), "{asked:?}");
}

#[test]
fn in_a_narrow_window() {
    let mut t = Test::with_bitcoin();
    t.answer(200, COINS);
    t.send("!select 0 items selected=0");
    // The price is there first, and the name is only in the toolbar.
    let out = t.send("!resize 1 body width=400 height=700");
    has_all(&out, &["+view head"]);
    assert!(!out.contains("+text head-name"), "{out}");
    let out = t.send("!back 0 nav");
    has_all(&out, &["showing=sidebar", "title=Bitcoin"]);
    let out = t.send("!refresh 0 sheet-scroll");
    has_all(&out, &[" refreshing"]);
}

#[test]
fn a_coin() {
    let mut t = Test::with_bitcoin();
    let asked = t.asked();
    assert!(asked[0].contains("/coins/markets?vs_currency=usd&ids=bitcoin&"));
    // There is one question at a time.
    assert_eq!(asked.len(), 1);
    let out = t.answer(200, COINS);
    has_all(&out, &["content=\"$46,278.00\"", "Powered by CoinGecko"]);
    assert!(t.asked()[0].contains("/coins/bitcoin/market_chart?vs_currency=usd&days=90"));
    let out = t.send("!select 0 items selected=0");
    has_all(
        &out,
        &[
            "+435.20 (+0.95%)",
            "past 24 hours",
            "As of 13:55.",
            "24-hour high",
        ],
    );
    t.answer(
        200,
        r#"{"prices":[[1798034400000,40000],[1798120800000,50000]]}"#,
    );
    assert!(t.asked().is_empty());
    let out = t.send("!resize 0 plot width=600 height=224 scale=2");
    has_all(&out, &["background-image=$img(", "+25.00%, past month"]);
    let out = t.send("!pointermove 0 plot x=598 y=5");
    has_all(
        &out,
        &["$50,000.00, 24 Dec, 14:00", "left=100.00%", "~hidden"],
    );
    // The last week is there already.
    let out = t.send("!change 0 range value=week");
    has_all(&out, &[".set preference-range value=week", "past week"]);
    assert!(t.asked().is_empty());
}

#[test]
fn how_often() {
    let mut t = Test::with_bitcoin();
    t.answer(200, COINS);
    t.answer(429, "");
    assert!(t.asked().is_empty());
    let out = t.send("!select 0 items selected=0");
    has_all(&out, &["is limiting requests", "Next attempt at 14:01."]);
    t.later(30);
    assert!(t.asked().is_empty());
    t.later(31);
    assert_eq!(t.asked().len(), 1);
    t.answer(200, r#"{"prices":[]}"#);
    // Nobody is asked by the clock, but when someone comes back.
    t.later(3 * 3600);
    assert!(t.asked().is_empty());
    t.send("!activate 0 w");
    assert_eq!(t.asked().len(), 1);
    t.answer(200, COINS);
    t.answer(200, r#"{"prices":[]}"#);
    let out = t.send("!press 5 do-refresh");
    has_all(&out, &["Prices are up to date."]);
}

#[test]
fn limits() {
    let mut t = Test::with_bitcoin();
    // One search and three others within a minute
    for range in ["day", "year"] {
        t.send(&format!("!change 0 range value={range}"));
    }
    t.answer(200, COINS);
    t.answer(200, r#"{"prices":[]}"#);
    t.send("!change 1 range value=day");
    t.answer(200, r#"{"prices":[]}"#);
    let out = t.send("!change 2 range value=quarter");
    assert!(t.asked().is_empty(), "{out}");
    assert_eq!(t.app.patience(), Duration::from_secs(1));
    t.later(61);
    assert_eq!(t.asked().len(), 1);
}

#[test]
fn shares_need_a_key() {
    let mut t = Test::new();
    let out = t.send("!press 0 menu-key");
    has_all(&out, &["+app-window ask", "purpose=password", "personal"]);
    let out = t.send("!input 0 ask-key value=short !press 1 ask-yes");
    has_all(&out, &["Enter the letters and digits"]);
    let out = t.send("!input 1 ask-key value=ABCDEF123456 !press 2 ask-yes");
    has_all(&out, &["-app-window ask", "+text-field find-"]);
    assert!(!out.contains("ABCDEF"), "{out}");
    t.send("!change 0 preference-alpha-vantage-allowed value=www.alphavantage.co");
    t.search("ibm");
    let asked = t.asked();
    assert!(asked[0].ends_with("keywords=ibm&apikey=ABCDEF123456"));
}

#[test]
fn currencies_are_found_here() {
    let mut t = Test::new();
    t.send("!change 0 kind value=currencies");
    let field = t.app.field;
    let out = t.send(&format!("!input 0 find-{field} value=eur/usd"));
    has_all(&out, &["Euro to US dollar", "US dollar to euro"]);
    let out = t.send("!press 0 found-0");
    has_all(
        &out,
        &[
            "label=EUR/USD",
            "+app-window consent",
            "but not which currencies",
        ],
    );
    assert!(t.asked().is_empty());
    t.send("!press 1 consent-yes");
    let asked = t.asked();
    assert_eq!(
        asked,
        ["https://www.ecb.europa.eu/stats/eurofxref/eurofxref-hist-90d.xml"]
    );
    // Without a network, there is nothing to see, and it is tried again.
    t.answer(0, "");
    let out = t.send("!select 0 items selected=0");
    has_all(&out, &["can’t be reached", "do-refresh-now"]);
    t.send("!press 2 do-refresh-now");
    assert_eq!(t.asked().len(), 1);
}

#[test]
fn lists() {
    let mut t = Test::new();
    t.send("!change 0 kind value=currencies");
    for (i, pair) in ["eur/usd", "eur/gbp"].into_iter().enumerate() {
        t.search(pair);
        t.send(&format!("!press {i} found-0"));
        t.send(&format!("!press {i} consent-no"));
    }
    let symbols = |t: &Test| -> Vec<String> {
        let items = t.app.lists.items().iter();
        items.map(|i| i.symbol.clone()).collect()
    };
    assert_eq!(symbols(&t), ["EUR/USD", "EUR/GBP"]);
    t.send("!select 0 items selected=0");
    let out = t.send("!dragstart 0 items index=0");
    has_all(&out, &["+drag drag1"]);
    let out = t.send("!dragover 0 item-1-in drag=stocks:drag1 y=30 height=40");
    has_all(&out, &["bottom-0", "action=move"]);
    t.send("!drop 0 item-1-in drag=stocks:drag1 y=30 height=40");
    assert_eq!(symbols(&t), ["EUR/GBP", "EUR/USD"]);
    t.send("!press 0 menu-delete");
    assert_eq!(symbols(&t), ["EUR/GBP"]);
    t.send("!press 1 menu-undo");
    assert_eq!(symbols(&t).len(), 2);
    let out = t.send("!press 2 menu-delete-list");
    assert!(!out.contains("+alert"), "there is only one: {out}");
    t.send("!press 3 menu-new-list");
    let out = t.send("!press 0 alert-new button=ok text=Holiday");
    has_all(&out, &["-alert alert-new", "0=Watchlist\\n1=Holiday"]);
    let out = t.send("!change 0 list value=0");
    has_all(&out, &["label=EUR/GBP"]);
    let out = t.send("!press 4 menu-delete-list");
    has_all(&out, &["Delete “Watchlist”?", "This list has 2 symbols."]);
    t.send("!press 1 alert-delete button=delete");
    assert!(symbols(&t).is_empty() && t.app.lists.count() == 1);
}
