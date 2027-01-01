use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>);

const SERVICE_SAYS: &str = "forecast-host=api.met.no search-host=nominatim.openstreetmap.org \
     credit=\"Weather data from MET Norway\" credit-url=\"https://www.met.no/en\" \
     license=\"CC BY 4.0\" license-url=\"https://creativecommons.org/licenses/by/4.0/\"";

const PLACES: &str = "+weather-place w:place-1 label=Lisboa detail=Portugal order=0 chosen temperature=18 \
     +weather-place w:place-2 label=Oslo detail=Norway order=1";

const FORECAST: &str = "place=place-1 label=Lisboa detail=Portugal state=ok zone=\"Europe/Lisbon\" \
     checked=\"2026-06-10T14:05\" next=\"2026-06-10T17:05\" temperature=18 temperature-unit=\"°C\" \
     wind-unit=\"km/h\" rain-unit=mm icon=\"sf:cloud.sun.fill\" text=\"Partly cloudy\" feels=17 \
     wind=15 wind-from=SW gust=33 humidity=72 pressure=1013 \
     hours=\"2026-06-10T23:00\\n2026-06-11T00:00\\n2026-06-11T01:00\" \
     hour-temperatures=\"18\\n17\\n16\" hour-icons=\"sf:a\\nsf:b\\nsf:c\" hour-texts=\"A\\nB\\nC\" \
     hour-rains=\"0\\n0.6\\n\" days=\"2026-06-10\\n2026-06-11\" day-lows=\"9\\n14\" \
     day-highs=\"19\\n29\" day-icons=\"sf:a\\nsf:b\" day-texts=\"Rain\\nClear\" day-rains=\"1.2\\n0\" \
     day-winds=\"15\\n20\" sunrises=\"2026-06-10T06:11\\n2026-06-11T06:11\" \
     sunsets=\"2026-06-10T21:01\\n2026-06-11T21:02\"";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let now = "2026-06-10T14:20".parse().unwrap();
        let mut app = App::new(out, "forecast".into(), now);
        app.show();
        let mut test = Self(app, Box::new(take));
        test.send("!resize 0 body width=860 height=680");
        test
    }

    /// With two places, and a forecast for the first one
    fn with_places() -> Self {
        let mut t = Self::new();
        let out = t.says(1, "forecast-allowed search-allowed", PLACES);
        has_all(
            &out,
            &[
                "+weather-viewer viewer place=place-1",
                "?forecast 1 weather:all place=place-1",
                "label=Oslo",
            ],
        );
        t
    }

    fn says(&mut self, version: u32, allowed: &str, places: &str) -> String {
        self.send(&format!(
            "{places} +weather w:all {SERVICE_SAYS} {allowed} version={version}"
        ))
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()), "{text}");
        (self.1)()
    }

    /// Answer the last request.
    fn answer(&mut self, kind: &str, props: &str) -> String {
        let seq = self.0.next;
        self.send(&format!(".{kind} {seq} {props}"))
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

#[test]
fn the_first_place() {
    let mut t = Test::new();
    let out = t.says(1, "", "");
    has_all(&out, &["Add a place to see", "+text-field find-0"]);
    assert!(!out.contains("weather-viewer"), "{out}");
    let out = t.send("!input 0 find-0 value=Lisboa");
    assert!(!out.contains('?'), "{out}");
    // Nothing is asked before a yes.
    let out = t.send("!change 0 find-0 value=Lisboa entered");
    has_all(&out, &["+app-window consent", "only-people", "“Lisboa”"]);
    assert!(!out.contains("?find-place"), "{out}");
    let out = t.send("!press 0 consent-no");
    has_all(&out, &["-app-window consent", "Nothing was sent."]);
    t.send("!press 1 do-find");
    let out = t.send("!press 2 consent-yes");
    has_all(
        &out,
        &[
            "?allow 1 weather:all what=search host=nominatim.openstreetmap.org",
            "?find-place 2 weather:all text=Lisboa",
        ],
    );
    let out = t.answer(
        "find-place",
        "count=2 labels=\"Lisboa\\nLisbon\" details=\"Portugal\\nOhio\" lats=\"38.70\\n40.86\" \
         lons=\"-9.13\\n-80.76\" countries=\"pt\\nus\"",
    );
    has_all(
        &out,
        &["label=Lisbon", "note=Ohio", "OpenStreetMap contributors"],
    );
    let out = t.send("!press 3 found-1");
    has_all(&out, &["?add-place 3", "lat=40.86 lon=-80.76 country=us"]);
    t.says(2, "search-allowed", PLACES);
    // The forecast is from another server.
    let out = t.send(".add-place 3 id=place-2");
    has_all(
        &out,
        &[
            "place=place-2",
            "+app-window consent",
            "The location of Oslo",
        ],
    );
    assert!(!out.contains("?allow"), "{out}");
    let out = t.send("!press 4 consent-yes");
    has_all(&out, &["?allow", "what=forecast host=api.met.no"]);
}

#[test]
fn a_forecast() {
    let mut t = Test::with_places();
    let out = t.answer("forecast", FORECAST);
    has_all(
        &out,
        &[
            "content=\"Partly cloudy\"",
            "content=\"Feels like 17°  ·  Low 9°, high 19°\"",
            "direction=horizontal",
            "content=Thu",
            "content=\"0.6 mm\"",
            "content=Tomorrow",
            "content=\"15 km/h from SW, gusts of 33\"",
            "content=\"1,013 hPa\"",
            "content=21:01",
            "label=\"Weather data from MET Norway\"",
            "label=\"CC BY 4.0\"",
            "As of 14:05",
            "left=25.0% width=75.0%",
        ],
    );
    assert!(!out.contains("Times are"), "{out}");
    let out = t.send("+opener apps:opener !press 0 link-credit");
    has_all(&out, &["?open", "apps:opener url=https://www.met.no/en"]);
    let out = t.send("!press 1 do-share");
    has_all(
        &out,
        &["+share share parent=w", "Lisboa: 18°C, partly cloudy"],
    );
    // The answer for a place that isn't shown any more doesn't count.
    let out = t.send("!select 0 places selected=1");
    has_all(&out, &["+weather-viewer viewer place=place-2", "Loading…"]);
    let out = t.send(&format!(".forecast 1 {FORECAST}"));
    assert!(!out.contains("Partly"), "{out}");
    let old = FORECAST
        .replace("place=place-1", "place=place-2")
        .replace("state=ok", "state=old trouble=offline other-time");
    let out = t.answer("forecast", &old);
    has_all(
        &out,
        &[
            "The server can’t be reached. This is the forecast from 14:05.",
            "Times are local to Lisboa.",
            "Try Again",
        ],
    );
    let out = t.answer("forecast", "place=place-2 label=Oslo state=not-allowed");
    // It was answered before.
    assert!(out.is_empty(), "{out}");
    // Nobody looks at it any more.
    t.0.commands(parse("!close 0 w").unwrap());
    has_all(&(t.1)(), &["-weather-viewer viewer", "-app-window w"]);
}

#[test]
fn without_a_forecast() {
    let mut t = Test::with_places();
    let out = t.answer("forecast", "place=place-1 label=Lisboa state=not-allowed");
    has_all(&out, &["Get Forecast…"]);
    t.says(2, "", PLACES);
    let out = t.send("!press 0 do-allow");
    has_all(&out, &["+app-window consent", "api.met.no"]);
    t.send("!keydown 0 consent-body key=Escape");
    assert!(t.0.consent.is_none());
    t.0.load();
    let out = t.answer(
        "forecast",
        "place=place-1 label=Lisboa state=trouble trouble=busy next=\"2026-06-10T15:00\"",
    );
    has_all(&out, &["The server is busy.", "Next update at 15:00."]);
    let out = t.send("!keydown 1 body key=r mod-ctrl");
    has_all(&out, &["?refresh"]);
}

#[test]
fn in_a_narrow_window() {
    let mut t = Test::with_places();
    let out = t.answer("forecast", FORECAST);
    has_all(&out, &["+text head-name", "refreshes"]);
    // The place is there first, and its name is only in the toolbar.
    let out = t.send("!resize 1 body width=400 height=700");
    assert!(!out.contains("showing=sidebar"), "{out}");
    has_all(&out, &["+view head"]);
    assert!(!out.contains("+text head-name"), "{out}");
    let out = t.send("!select 0 places selected=1");
    has_all(&out, &["title=Oslo"]);
    let out = t.send("!back 0 nav");
    has_all(&out, &["showing=sidebar"]);
}

#[test]
fn pulling_the_page_down() {
    let mut t = Test::with_places();
    t.answer("forecast", FORECAST);
    let out = t.send("!refresh 0 sheet-scroll");
    has_all(&out, &["?refresh", "place=place-1", " refreshing"]);
    let out = t.answer("refresh", FORECAST);
    has_all(&out, &["~refreshing"]);
}

#[test]
fn places() {
    let mut t = Test::with_places();
    let out = t.send("!keydown 0 body key=ArrowDown mod-ctrl mod-alt");
    has_all(&out, &["?arrange", "ids=\"place-2\\nplace-1\""]);
    let out = t.send("!keydown 1 body key=2 mod-ctrl");
    has_all(&out, &["place=place-2"]);
    let out = t.send("!activate 0 menu-panel");
    has_all(&out, &[".set w:place-2 chosen"]);
    let out = t.send("!activate 1 menu-rename");
    has_all(&out, &["+text-field place-name value=Oslo"]);
    let out = t.send("!change 0 place-name value=\"Oslo S\"");
    has_all(&out, &[".set w:place-2 label=\"Oslo S\""]);
    // Dragging
    t.send("!dragstart 0 places index=0");
    let (id, _) = t.0.drags.last().cloned().unwrap();
    let out = t.send(&format!("!dragover 0 place-1-in drag={id} y=30 height=40"));
    has_all(&out, &["bottom-0", "handled=true action=move"]);
    let out = t.send(&format!("!drop 0 place-1-in drag={id} y=30 height=40"));
    has_all(&out, &["ids=\"place-2\\nplace-1\""]);
    // The next one is shown if one is gone.
    let out = t.send("!keydown 2 body key=Backspace mod-ctrl");
    has_all(&out, &["?remove-place", "id=place-2"]);
    let out = t.send("-weather-place w:place-2");
    has_all(&out, &["+weather-viewer viewer place=place-1"]);
    let out = t.send("!keydown 3 body key=z mod-ctrl");
    has_all(&out, &["?undo"]);
}
