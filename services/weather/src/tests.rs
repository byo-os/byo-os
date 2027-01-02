use std::sync::{Arc, Mutex};

use byo_kit::out::test_out;
use byo_kit::web::Reply;

use super::*;
use crate::provider::EXAMPLE;

/// Only writes down what would be asked.
#[derive(Clone, Default)]
struct Nobody(Arc<Mutex<Vec<Question>>>);

impl Web for Nobody {
    fn ask(&mut self, question: Question) {
        self.0.lock().unwrap().push(question);
    }
}

/// As in `zone.tab`
const ZONES: &str = "PT\t+3843-00908\tEurope/Lisbon\nPT\t+3744-02540\tAtlantic/Azores\n\
    NO\t+5955+01045\tEurope/Oslo\n";

struct Test {
    weather: Weather<Nobody>,
    web: Nobody,
    take: Box<dyn Fn() -> String>,
    folder: PathBuf,
    now: Timestamp,
}

impl Test {
    fn new(name: &str) -> Self {
        let folder = format!("byo-weather-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        Self::again(folder, "12:05:00")
    }

    /// With what is on the disk
    fn again(folder: PathBuf, time: &str) -> Self {
        let (out, take) = test_out();
        let web = Nobody::default();
        let places = folder.join("places.json");
        let mut weather = Weather::new(out, web.clone(), places, folder.join("cache"), || 7);
        let now = at(time);
        weather.country = "PT".into();
        weather.zones = Some(ZONES.into());
        weather.start(now);
        Self {
            weather,
            web,
            take: Box::new(take),
            folder,
            now,
        }
    }

    fn send(&mut self, text: &str) -> String {
        for command in byo::parser::parse(text).unwrap() {
            self.weather.command(command, self.now);
        }
        (self.take)()
    }

    /// Go on to another time.
    fn wait(&mut self, time: &str) -> String {
        self.now = at(time);
        self.weather.tick(self.now);
        (self.take)()
    }

    fn asked(&self) -> Vec<Question> {
        std::mem::take(&mut *self.web.0.lock().unwrap())
    }

    fn reply(&mut self, question: Question, reply: Option<Reply>) -> String {
        self.weather.answer((question.about, reply), self.now);
        (self.take)()
    }

    fn allow(&mut self) {
        self.send(
            "!change 0 set-forecast-allowed value=api.met.no \
             !change 1 set-search-allowed value=nominatim.openstreetmap.org",
        );
    }

    fn add(&mut self) -> String {
        self.send(
            "?add-place 0 all label=Lisboa detail=Portugal lat=38.7077 lon=-9.1365 country=pt",
        )
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn at(time: &str) -> Timestamp {
    format!("2026-06-10T{time}Z").parse().unwrap()
}

fn example() -> Option<Reply> {
    let headers = [
        ("expires", "Wed, 10 Jun 2026 12:35:00 GMT"),
        ("last-modified", "Wed, 10 Jun 2026 11:23:45 GMT"),
    ];
    Some(Reply::of(200, &headers, EXAMPLE))
}

#[test]
fn nothing_is_sent_before_a_yes() {
    let mut t = Test::new("consent");
    let out = (t.take)();
    assert!(out.contains("state=empty"), "{out}");
    assert!(!out.contains(" forecast-allowed"), "{out}");
    let out = t.send("?find-place 0 all text=Lisboa");
    assert!(out.contains(".find-place 0 error=not-allowed"), "{out}");
    t.add();
    let out = t.send("+weather-viewer app:window place='' ?refresh 1 all ?forecast 2 all");
    assert!(out.contains("state=not-allowed"), "{out}");
    t.wait("18:00:00");
    assert!(t.asked().is_empty());
    // The answer is for one server only.
    let out = t.send("?allow 3 all what=forecast host=example.org");
    assert!(out.contains(".allow 3 error="), "{out}");
    t.send("?allow 4 all what=search host=nominatim.openstreetmap.org");
    assert!(t.asked().is_empty());
    t.send("!change 0 set-forecast-allowed value=example.org");
    assert!(t.asked().is_empty());
    t.send("!change 1 set-search value='https://example.org' ?find-place 5 all text=x");
    assert!(t.asked().is_empty());

    let out = t.send("?allow 6 all what=forecast host=api.met.no");
    assert!(
        out.contains(".set set-forecast-allowed value=api.met.no"),
        "{out}"
    );
    let asked = t.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].url.ends_with("?lat=38.70&lon=-9.13"));
    // It can be taken back.
    t.reply(asked[0].clone(), None);
    t.send("!change 2 set-forecast-allowed value=ask ?refresh 7 all");
    t.wait("23:00:00");
    assert!(t.asked().is_empty());
}

#[test]
fn only_while_someone_looks() {
    let mut t = Test::new("looking");
    t.allow();
    t.add();
    t.wait("12:06:00");
    assert!(t.asked().is_empty());
    t.send("+weather-viewer panel:bar");
    let asked = t.asked();
    assert_eq!((asked.len(), asked[0].since.as_str()), (1, ""));
    // Another one who looks doesn't ask again.
    t.send("+weather-viewer app:window place=weather:place-1");
    assert!(t.asked().is_empty());
    let out = t.reply(asked[0].clone(), example());
    assert!(
        out.contains("temperature=18") && out.contains("text=\"Partly cloudy\""),
        "{out}"
    );
    // Until `Expires`, and 3 hours outside of the north
    t.send("?refresh 0 all");
    t.wait("15:06:00");
    assert!(t.asked().is_empty());
    t.send("+lock lock:screen");
    t.wait("15:07:00");
    assert!(t.asked().is_empty());
    t.send("-lock lock:screen");
    let asked = t.asked();
    assert_eq!(asked[0].since, "Wed, 10 Jun 2026 11:23:45 GMT");
    t.reply(asked[0].clone(), Some(Reply::of(304, &[], b"")));
    t.send("-weather-viewer panel:bar -weather-viewer app:window");
    t.wait("23:00:00");
    assert!(t.asked().is_empty());

    // After a restart, all of that still counts.
    let folder = t.folder.clone();
    let mut next = Test::again(folder, "16:00:00");
    assert!((next.take)().contains("label=Lisboa"));
    next.allow();
    let out = next.send("+weather-viewer panel:bar ?forecast 0 all");
    assert!(next.asked().is_empty());
    assert!(out.contains("state=ok"), "{out}");
}

#[test]
fn a_forecast() {
    let mut t = Test::new("forecast");
    t.allow();
    t.add();
    let out = t.send("+weather-viewer panel:bar ?forecast 0 all");
    assert!(out.contains("state=loading"), "{out}");
    let question = t.asked().remove(0);
    t.reply(question, example());
    let out = t.send("?forecast 1 all place=place-1");
    for part in [
        "label=Lisboa",
        "state=ok",
        "zone=Europe/Lisbon",
        "temperature-unit=°C",
        "wind-unit=km/h",
        "feels=17",
        "wind=15",
        "gust=33",
        "wind-from=SW",
        "humidity=72",
        "pressure=1013",
        // Lisbon is an hour ahead in summer.
        "hours=\"2026-06-10T13:00\\n2026-06-10T14:00\\n2026-06-10T15:00\\n2026-06-10T19:00",
        "hour-temperatures=\"18\\n19\\n17\\n14\\n10",
        "hour-rains=\"0\\n0.6\\n0.6\\n0",
        "days=\"2026-06-10\\n2026-06-11\"",
        "day-highs=\"19\\n23\"",
        "day-texts=\"Light rain\\nClear\"",
        "sunrises=\"2026-06-10T06:1",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let out = t.send("!change 5 set-temperature value=f !change 6 set-wind value=kn");
    assert!(out.contains("temperature=65 "), "{out}");
    let out = t.send("?forecast 2 all");
    assert!(
        out.contains("rain-unit=in") && out.contains("wind=8 "),
        "{out}"
    );
    // An hour later, there is another version, without asking anyone.
    let out = t.wait("13:01:00");
    assert!(out.contains("temperature=66 "), "{out}");
    assert!(t.asked().is_empty());

    // Offline, there is still the old one.
    let out = t.wait("15:30:00");
    assert!(!out.contains("state=old"), "{out}");
    let question = t.asked().remove(0);
    let out = t.reply(question, None);
    assert!(out.contains("state=old"), "{out}");
    let out = t.send("?forecast 3 all");
    assert!(out.contains("trouble=offline") && out.contains(" checked="));
    t.now = at("15:31:00");
    t.send("?refresh 4 all");
    assert_eq!(t.asked().len(), 1);
}

#[test]
fn places() {
    let mut t = Test::new("places");
    t.allow();
    t.send("?find-place 0 all text=Lisboa");
    let question = t.asked().remove(0);
    assert!(question.url.contains("/search?") && question.url.contains("&q=Lisboa&"));
    let body = r#"[{"lat":"38.7077","lon":"-9.1365","name":"Lisboa","display_name":"Lisboa, Portugal",
        "address":{"country":"Portugal","country_code":"pt"}}]"#;
    let out = t.reply(question, Some(Reply::of(200, &[], body.as_bytes())));
    assert!(
        out.contains(".find-place 0 count=1 labels=Lisboa details=Portugal lats=38.70 lons=-9.13"),
        "{out}"
    );
    // Nobody is asked for the same again.
    assert!(t.send("?find-place 1 all text=Lisboa").contains("count=1"));
    t.send("?find-place 2 all text=Porto");
    let question = t.asked().remove(0);
    let out = t.reply(question, None);
    assert!(out.contains(".find-place 2 error=\"The server"), "{out}");

    let out = t.add();
    assert!(
        out.contains(".add-place 0 id=place-1")
            && out.contains("+weather-place place-1 label=Lisboa"),
        "{out}"
    );
    t.send("?add-place 1 all label=Oslo detail=Norway lat=59.91 lon=10.75 country=no");
    let out = t.send("?arrange 2 all ids=\"weather:place-2\\nplace-1\"");
    assert!(out.contains("+weather-place place-2 label=Oslo detail=Norway order=0 chosen"));
    let out = t.send(".set weather:place-1 chosen");
    assert!(out.contains("label=Lisboa detail=Portugal order=1 chosen"));
    let out = t.send("?remove-place 3 all id=place-1");
    assert!(out.contains("-weather-place place-1"), "{out}");
    let out = t.send("?undo 4 all");
    assert!(out.contains("+weather-place place-1") && out.contains("order=1 chosen"));
    let out = t.send("?redo 5 all");
    assert!(out.contains("-weather-place place-1"), "{out}");
    assert!(t.send("?redo 6 all").contains("error"));
    assert!(t.send("?add-place 7 all label=x").contains("error"));
    assert!(t.send("?remove-place 8 all id=place-9").contains("error"));
    assert!(
        t.send("?add-place 9 other label=x")
            .contains("error=unhandled")
    );
    let out = t.send(".set place-2 label=\"Here\" zone=nonsense");
    assert!(out.contains("label=Here"), "{out}");
    let text = std::fs::read_to_string(t.folder.join("places.json")).unwrap();
    assert!(
        text.contains("\"Europe/Oslo\"") && text.contains("59.91"),
        "{text}"
    );
}

#[test]
fn places_that_nobody_has_added() {
    let mut t = Test::new("others");
    t.allow();
    t.asked();
    // A widget shows one of its own.
    let out = t.send("?forecast 0 all lat=59.9139 lon=10.7522 label=Oslo");
    assert!(
        out.contains("label=Oslo") && out.contains("state=loading"),
        "{out}"
    );
    assert!(out.contains("zone=Europe/Oslo"), "{out}");
    assert!(t.asked().is_empty());
    t.send("+weather-viewer widgets:viewer-w1 lat=59.9139 lon=10.7522 label=Oslo");
    let mut asked = t.asked();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].url.contains("lat=59.91&lon=10.75"),
        "{}",
        asked[0].url
    );
    let out = t.reply(asked.remove(0), example());
    assert!(out.contains("+weather "), "others are told: {out}");
    assert!(!out.contains("weather-place"), "{out}");
    let out = t.send("?forecast 1 all lat=59.9139 lon=10.7522 label=Oslo");
    assert!(out.contains("state=ok"), "{out}");
    // Nobody looks any more, but it is kept for a while.
    t.send("-weather-viewer widgets:viewer-w1");
    t.add();
    let out = t.send("?forecast 2 all lat=59.9139 lon=10.7522 label=Oslo");
    assert!(out.contains("state=ok"), "{out}");
    let out = t.send("?forecast 3 all lat=100 lon=0 label=X");
    assert!(out.contains("error="), "{out}");
}
