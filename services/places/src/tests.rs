use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const SERVER: &str = "nominatim.openstreetmap.org";

/// No threads, so that nobody is asked for anything
struct Nobody(Rc<Cell<usize>>);

impl Workers for Nobody {
    fn loader(&self, _: u64) -> Loader {
        Loader::new(None, |_| ())
    }

    fn painters(&self, _: u64) -> Painters {
        Painters::new(0, |_| ())
    }

    fn begin(&self, _: u64, _: &mut Map) {}

    fn locate(&self) {
        self.0.set(self.0.get() + 1);
    }
}

struct Test {
    places: Places,
    take: Box<dyn Fn() -> String>,
    asked: Receiver<Question>,
    /// How often someone wanted to know where the computer is
    located: Rc<Cell<usize>>,
    time: f64,
}

impl Test {
    /// Without any settings yet
    fn new() -> Self {
        let (out, take) = test_out();
        let (web, asked) = mpsc::channel();
        let located = Rc::new(Cell::new(0));
        let workers = Box::new(Nobody(located.clone()));
        Self {
            places: Places::new(out, workers, web, Saved::default()),
            take: Box::new(take),
            asked,
            located,
            time: 0.0,
        }
    }

    fn open() -> Self {
        let mut t = Self::new();
        t.places.know_settings();
        t.send("+appearance settings:look reduced-motion color-scheme=light");
        t
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.places.input(Input::Commands(commands));
        (self.take)()
    }

    /// Answer all that waits for the next frame, until nothing does.
    fn frames(&mut self) -> String {
        let mut all = String::new();
        for _ in 0..200 {
            let waits = |s: &Shown| s.view.map.waits();
            let waiting: Vec<u64> = self.places.maps.values().filter_map(waits).collect();
            if waiting.is_empty() {
                return all;
            }
            for seq in waiting {
                self.time += 16_667.0;
                all += &self.send(&format!(".frame {seq} time={}", self.time));
            }
        }
        panic!("it never rests");
    }

    /// A map of an app that can be seen. Returns the start of its IDs.
    fn map(&mut self, props: &str) -> String {
        self.send(&format!("?expand 0 app:map kind=map-view {props}"));
        let start = self.start("app:map");
        self.resize(&start);
        start
    }

    fn start(&self, key: &str) -> String {
        format!("m{}", self.places.maps[key].number)
    }

    fn resize(&mut self, start: &str) -> String {
        let out = self.send(&format!("!resize 0 {start}-root width=400 height=300"));
        out + &self.frames()
    }

    fn mark(&mut self, id: &str, kind: &str, props: &str) -> String {
        self.send(&format!(
            "?expand 1 app:{id} kind={kind} in=app:map {props}"
        ))
    }

    fn press(&mut self, start: &str, at: (f64, f64)) -> String {
        let (x, y) = at;
        let down = format!("!pointerdown 0 {start}-root x={x} y={y} button=0 buttons=1");
        let up = format!("!pointerup 0 {start}-root x={x} y={y} button=0 buttons=0");
        self.send(&format!("{down} {up}")) + &self.frames()
    }

    fn drag(&mut self, start: &str, from: (f64, f64), to: (f64, f64)) -> String {
        let of = |kind: &str, (x, y): (f64, f64)| {
            format!("!{kind} 0 {start}-root x={x} y={y} button=0 buttons=1 ")
        };
        let all = of("pointerdown", from) + &of("pointermove", to) + &of("pointerup", to);
        self.send(&all) + &self.frames()
    }

    /// The well `app:at` with its panel open. Returns the starts of the panel and its map.
    fn panel(&mut self, props: &str) -> (String, String) {
        self.send(&format!("?expand 0 app:at kind=location-well {props}"));
        let well = self.places.next;
        self.send(&format!("!click 0 l{well}-root"));
        let panel = well + 1;
        let map = self.start(&pickers::map_key(panel));
        self.resize(&map);
        (format!("l{panel}"), map)
    }

    fn answer(&mut self, data: &str) -> String {
        let question = self.asked.try_iter().last().expect("something was asked");
        self.places.input(Input::Answer(search::Answer {
            id: question.id,
            result: Ok(data.as_bytes().to_vec()),
        }));
        (self.take)()
    }

    fn find(&mut self, latitude: f64, longitude: f64) -> String {
        self.places.input(Input::Located(Ok(Found {
            place: Place::new(latitude, longitude).unwrap(),
            accuracy: 20.0,
        })));
        (self.take)() + &self.frames()
    }
}

fn has(text: &str, part: &str) {
    assert!(text.contains(part), "{part} isn't in:\n{text}");
}

fn hasnt(text: &str, part: &str) {
    assert!(!text.contains(part), "{part} is in:\n{text}");
}

#[test]
fn what_it_claims() {
    let mut t = Test::new();
    let out = t.send("");
    for kind in CLAIMED {
        has(&out, kind);
    }
    has(&out, "+setting opt-search-allowed domain=maps");
}

#[test]
fn a_map() {
    let mut t = Test::open();
    let out = t.send(
        "?expand 7 app:map kind=map-view latitude=38.71 longitude=-9.14 zoom=12 class=\"w-full h-80\"",
    );
    has(&out, ".expand 7 {");
    has(&out, "w-full h-80");
    has(&out, "::_");
    // There is always who made it, but no controls unless someone wants them.
    has(&out, "OpenStreetMap contributors");
    for control in ["do-in", "do-compass", "do-locate", "-scale"] {
        hasnt(&out, control);
    }
    // Nothing happens before it has a size, and then only for the next frame.
    hasnt(&out, "?frame");
    let start = t.start("app:map");
    let out = t.send(&format!("!resize 0 {start}-root width=400 height=300"));
    has(&out, "?frame");
    assert!(!t.places.maps["app:map"].has_begun);
    // The app has said where that is, so it isn't told.
    let out = t.frames();
    assert!(t.places.maps["app:map"].has_begun);
    hasnt(&out, "!move");
    // Several maps don't get into each other's way.
    let out = t.send("?expand 8 app:other kind=map-view");
    let other = t.start("app:other");
    for id in out.split("+view ").skip(1) {
        assert!(id.starts_with(&other), "{id}");
    }

    let camera = t.places.maps["app:map"].view.map.mover.seen();
    assert!((camera.place().lat - 38.71).abs() < 1e-6 && camera.zoom == 12.0);
    let out = t.map("latitude=38.71 longitude=-9.14 zoom=12 controls=\"zoom locate scale\"");
    hasnt(&out, "do-tilt");
}

#[test]
fn what_cant_be_seen_does_nothing() {
    let mut t = Test::open();
    t.send("?expand 0 app:map kind=map-view latitude=1 longitude=1");
    let start = t.start("app:map");
    t.send(&format!("!resize 0 {start}-root width=400 height=300"));
    let seq = t.places.maps["app:map"].view.map.waits().unwrap();
    // Nobody shows anything.
    let out = t.send(&format!(".frame {seq} error=unhandled"));
    hasnt(&out, "?frame");
    assert!(!t.places.maps["app:map"].has_begun);
    // It asks only once, whatever happens until then.
    t.send(&format!("!resize 1 {start}-root width=410 height=300"));
    let out = t.send("?expand 1 app:map kind=map-view latitude=2 longitude=1");
    hasnt(&out, "?frame");
}

#[test]
fn what_people_do_stays() {
    let mut t = Test::open();
    let props = "latitude=38.71 longitude=-9.14 zoom=12";
    let start = t.map(props);
    let out = t.drag(&start, (200.0, 150.0), (100.0, 150.0));
    has(&out, "!move 0 app:map zoom=12");
    let there = t.places.maps["app:map"].view.map.mover.seen();
    assert!(there.place().lon > -9.14);
    // The app says something else, but not about this.
    t.send(&format!(
        "?expand 1 app:map kind=map-view {props} labels=false"
    ));
    let out = t.frames();
    hasnt(&out, "!move");
    assert_eq!(t.places.maps["app:map"].view.map.mover.seen(), there);
    // Only what is new counts.
    t.send("?expand 2 app:map kind=map-view latitude=38.71 longitude=-9.14 zoom=14");
    t.frames();
    let now = t.places.maps["app:map"].view.map.mover.seen();
    assert_eq!((now.x, now.zoom), (there.x, 14.0));
}

#[test]
fn everything_can_be_off() {
    let mut t = Test::open();
    let off = "can-scroll=false can-zoom=false can-rotate=false can-tilt=false";
    let props = format!("latitude=1 longitude=1 zoom=5 {off}");
    let out = t.send(&format!("?expand 0 app:map kind=map-view {props}"));
    hasnt(&out, "touch-action");
    hasnt(&out, "focusable");
    let start = t.map(&props);
    let before = t.places.maps["app:map"].view.map.mover.seen();
    // What is around it scrolls then.
    let out = t.send(&format!(
        "!scroll 4 {start}-root x=10 y=10 delta-x=0 delta-y=30"
    ));
    has(&out, "!ack scroll 4 handled=false");
    let out = t.drag(&start, (200.0, 150.0), (100.0, 150.0));
    hasnt(&out, "capture=true");
    assert_eq!(t.places.maps["app:map"].view.map.mover.seen(), before);
    // A click still says where that was.
    let out = t.press(&start, (200.0, 150.0));
    has(&out, "!click 0 app:map latitude=1.0000");
    has(&out, "button=0");
}

#[test]
fn messages() {
    let mut t = Test::open();
    t.map("latitude=1 longitude=1 zoom=5");
    let out = t.send(".show-place app:map latitude=10 longitude=20 zoom=9") + &t.frames();
    has(&out, "!move 0 app:map zoom=9.000");
    has(&out, "latitude=10.0000");
    let out = t.send(".fit app:map points=\"10,20 12,24\" padding=10") + &t.frames();
    has(&out, "!move 1 app:map");
    let view = &t.places.maps["app:map"].view;
    for place in marks::points("10,20 12,24") {
        let (x, y) = view.at(place);
        assert!(
            (9.0..=391.0).contains(&x) && (9.0..=291.0).contains(&y),
            "{x} {y}"
        );
    }
    // Nowhere is nothing.
    let out = t.send(".show-place app:map latitude=100 longitude=20 .fit app:map points=\"a b\"");
    assert_eq!(out, "");
}

#[test]
fn pins() {
    let mut t = Test::open();
    let start = t.map("latitude=38.71 longitude=-9.14 zoom=12");
    let out = t.mark(
        "home",
        "map-pin",
        "latitude=38.71 longitude=-9.14 label=Home",
    );
    has(&out, "Home");
    has(&out, "left=200");
    has(&out, "top=150");
    // The round part is above the place.
    let out = t.press(&start, (200.0, 130.0));
    has(&out, "!select 0 app:home");
    hasnt(&out, "!click");
    has(&out, "aria-pressed=true");
    // Next to it, nothing is selected any more.
    let out = t.press(&start, (50.0, 50.0));
    has(&out, "!click 0 app:map");
    has(&out, "aria-pressed=false");
    // It isn't draggable, so this moves the map, and the pin with it.
    let out = t.drag(&start, (200.0, 130.0), (250.0, 130.0));
    hasnt(&out, "!change");
    has(&out, "left=250");
    let number = t.places.marks["app:home"].number;
    let out = t.send(&format!(
        "!focus 0 k{number}-pin !keydown 0 k{number}-pin key=Enter"
    ));
    has(&out, "skin-focus-ring");
    has(&out, "!select 1 app:home");
    t.send("-map-pin app:home");
    assert!(t.places.marks.is_empty());
}

#[test]
fn moving_a_pin() {
    let mut t = Test::open();
    let start = t.map("latitude=0 longitude=0 zoom=3");
    let props = "latitude=0 longitude=0 draggable";
    t.mark("a", "map-pin", props);
    let before = t.places.maps["app:map"].view.map.mover.seen();
    // Where it was taken doesn't matter.
    let out = t.drag(&start, (203.0, 130.0), (303.0, 130.0));
    has(&out, "capture=true");
    has(
        &out,
        "!change 0 app:a latitude=0.000000 longitude=17.578125",
    );
    assert_eq!(t.places.maps["app:map"].view.map.mover.seen(), before);
    // The app says the same as before, so it stays.
    let out = t.mark("a", "map-pin", &format!("{props} label=A"));
    has(&out, "left=300");
    let number = t.places.marks["app:a"].number;
    let out = t.send(&format!("!keydown 0 k{number}-pin key=ArrowLeft"));
    has(&out, "!change 1 app:a");
    has(&out, "left=290");
    // Someone else wants the pointer.
    let down = format!("!pointerdown 1 {start}-root x=290 y=130 button=0");
    let moved = format!("!pointermove 1 {start}-root x=100 y=130");
    let out = t.send(&format!("{down} {moved} !pointercancel 1 {start}-root"));
    hasnt(&out, "!change");
    assert!((t.places.marks["app:a"].place.unwrap().lon - 15.820).abs() < 0.01);
}

#[test]
fn lines_areas_and_views() {
    let mut t = Test::open();
    t.map("latitude=38.71 longitude=-9.14 zoom=12");
    let out = t.mark(
        "way",
        "map-line",
        "points=\"38.71,-9.14 38.72,-9.15\" color=\"#ff0000\"",
    );
    assert_eq!(out.matches("+view").count(), 0);
    t.mark(
        "zone",
        "map-area",
        "latitude=38.71 longitude=-9.14 radius=500 opacity=0.5",
    );
    let drawings = t.places.maps["app:map"].view.map.drawings.all().to_vec();
    assert_eq!(drawings.len(), 2);
    // Areas are below lines.
    assert_eq!(drawings[0].fill, Some(0.5));
    assert_eq!((drawings[1].color, drawings[1].width), ([255, 0, 0], 4.0));
    let out = t.mark(
        "card",
        "map-item",
        "latitude=38.71 longitude=-9.14 anchor=bottom",
    );
    has(&out, "::_");
    has(&out, "items-end");
    t.send("-map-area app:zone -map-line app:way");
    assert!(t.places.maps["app:map"].view.map.drawings.all().is_empty());
}

#[test]
fn all_that_is_on_it() {
    let mut t = Test::open();
    t.send("?expand 0 app:map kind=map-view");
    t.mark("a", "map-pin", "latitude=40 longitude=10");
    t.mark("b", "map-pin", "latitude=42 longitude=12");
    let start = t.start("app:map");
    t.resize(&start);
    let view = &t.places.maps["app:map"].view;
    assert!(view.map.mover.seen().zoom > 5.0);
    for place in marks::points("40,10 42,12") {
        let (x, y) = view.at(place);
        assert!((0.0..=400.0).contains(&x) && (0.0..=300.0).contains(&y));
    }
}

#[test]
fn apps_dont_hear_where_the_computer_is() {
    let mut t = Test::open();
    let start = t.map("latitude=1 longitude=1 zoom=5 controls=locate");
    assert_eq!(t.located.get(), 0);
    t.send(&format!("!press 0 {start}-do-locate"));
    assert_eq!(t.located.get(), 1);
    let out = t.find(38.7223, -9.1393);
    has(&out, "bg-accent/20");
    has(&out, "!move 0 app:map");
    has(&out, "private");
    for part in ["38.7", "9.13"] {
        hasnt(&out, part);
    }
    // Also not if the map is moved a bit then
    let out = t.drag(&start, (200.0, 150.0), (180.0, 150.0));
    has(&out, "private");
    hasnt(&out, "latitude");
    // Somewhere else doesn't say anything about it.
    let out = t.send(".show-place app:map latitude=10 longitude=20") + &t.frames();
    has(&out, "latitude=10.0000");
}

#[test]
fn a_well_and_its_panel() {
    let mut t = Test::open();
    let out = t.send("?expand 0 app:at kind=location-well label=Place");
    has(&out, "skin-location-well");
    has(&out, "Choose a location");
    let (panel, map) = t.panel("label=Place");
    let out = t.press(&map, (100.0, 100.0));
    has(&out, "!change 0 app:at latitude=");
    has(&out, "name=\"\"");
    // The app says what it has heard, and nothing changes.
    let choice = t.places.objects_choice("app:at");
    let out = t.drag(&map, (100.0, 90.0), (200.0, 90.0));
    has(&out, "!change 1 app:at");
    assert_ne!(t.places.objects_choice("app:at"), choice);
    let out = t.send(&format!("!close 0 {panel}-board"));
    has(&out, &format!("-app-window {panel}-board"));
    assert!(t.places.maps.is_empty() && t.places.marks.is_empty());
}

#[test]
fn searching_asks_first() {
    let mut t = Test::open();
    let (panel, _) = t.panel("");
    // Nothing is sent while someone types.
    t.send(&format!("!input 0 {panel}-find value=Lisb"));
    assert!(t.asked.try_recv().is_err());
    let out = t.send(&format!("!change 0 {panel}-find value=Lisboa entered"));
    has(&out, "+app-window consent");
    has(&out, &format!("parent={panel}-board"));
    assert!(t.asked.try_recv().is_err());
    let out = t.send("!press 0 consent-no");
    has(&out, "Nothing was sent");
    assert!(t.asked.try_recv().is_err());

    t.send(&format!("!change 1 {panel}-find value=Lisboa entered"));
    let out = t.send("!press 1 consent-yes");
    has(
        &out,
        &format!(".set opt-search-allowed value={SERVER} type=string"),
    );
    let out = t.answer(
        "[{\"lat\":\"38.7077507\",\"lon\":\"-9.1365919\",\"name\":\"Lisboa\",\"display_name\":\"Lisboa, Portugal\"}]",
    );
    has(&out, "Lisboa");
    hasnt(&out, "!change");
    let out = t.send(&format!("!select 0 {panel}-list current=0 selected=0"));
    has(
        &out,
        "!change 0 app:at latitude=38.707751 longitude=-9.136592 name=Lisboa",
    );
    // It is the first one the next time.
    assert_eq!(t.places.saved.own.recent[0].name, "Lisboa");
    // Now it may.
    t.send(&format!("!change 2 {panel}-find value=Porto entered"));
    assert!(t.asked.try_recv().is_ok());
    // With another server, it is asked again.
    let out = t.send("!change 9 opt-search value=https://example.org");
    hasnt(&out, "consent");
    let out = t.send(&format!("!change 3 {panel}-find value=Porto entered"));
    has(&out, "example.org");
    assert!(t.asked.try_recv().is_err());
}

#[test]
fn settings_come_first() {
    let mut t = Test::new();
    let (panel, _) = t.panel("");
    let out = t.send(&format!("!change 0 {panel}-find value=Lisboa entered"));
    hasnt(&out, "+app-window consent");
    assert!(t.asked.try_recv().is_err());
    for (i, (key, value)) in SETTINGS.iter().chain(&ALSO).enumerate() {
        assert!(t.places.common.sources.is_none());
        let value = if *key == "search-allowed" {
            SERVER
        } else {
            *value
        };
        t.send(&format!("!change {i} opt-{key} value=\"{value}\""));
    }
    assert!(t.places.common.sources.is_some());
    assert!(t.asked.try_recv().is_ok());
}

#[test]
fn coordinates_and_addresses() {
    let mut t = Test::open();
    t.send(&format!("!change 0 opt-search-allowed value={SERVER}"));
    let (panel, _) = t.panel("radius=500");
    // Nobody has to be asked for these.
    let out = t.send(&format!(
        "!change 0 {panel}-find value=\"38.7, -9.1\" entered"
    ));
    has(
        &out,
        "!change 0 app:at latitude=38.700000 longitude=-9.100000 name=\"\" address=\"\" radius=500",
    );
    assert!(t.asked.try_recv().is_err());
    t.send(&format!("!press 0 {panel}-lookup"));
    let out = t.answer(
        "{\"lat\":\"38.71\",\"lon\":\"-9.11\",\"name\":\"Rua\",\"display_name\":\"Rua, Lisboa\"}",
    );
    has(
        &out,
        "!change 1 app:at latitude=38.700000 longitude=-9.100000 name=Rua",
    );
    has(&out, "address=");
    let out = t.send(&format!("!input 0 {panel}-radius value=100"));
    has(&out, "!input 0 app:at");
    has(&out, "radius=100000");
}

#[test]
fn a_sheet_only_tells_in_the_end() {
    let mut t = Test::open();
    let out = t.send("?expand 0 app:pick kind=location-dialog modal parent=w title=Where");
    has(&out, "parent=app:w");
    let number = t.places.objects_number("app:pick");
    let map = t.start(&pickers::map_key(number));
    t.resize(&map);
    let out = t.press(&map, (100.0, 100.0));
    for kind in ["!change", "!select"] {
        hasnt(&out, kind);
    }
    let out = t.send(&format!("!press 0 l{number}-choose"));
    has(&out, "!select 0 app:pick latitude=");
    let out = t.send(&format!("!press 1 l{number}-cancel"));
    has(&out, "!close 0 app:pick");
    t.send("-location-dialog app:pick");
    assert!(t.places.maps.is_empty() && t.places.marks.is_empty());
}

#[test]
fn the_computer_is_told_if_someone_chooses_it() {
    let mut t = Test::open();
    let (panel, map) = t.panel("");
    // To look at where it is isn't to choose it.
    t.send(&format!("!press 0 {map}-do-locate"));
    let out = t.find(38.7223, -9.1393);
    hasnt(&out, "!change");
    t.send(&format!("!select 0 {panel}-list current=0 selected=0"));
    let out = t.find(38.7223, -9.1393);
    has(
        &out,
        "!change 0 app:at latitude=38.722300 longitude=-9.139300",
    );
}

#[test]
fn a_dialog_loses_the_panel() {
    let mut t = Test::open();
    let out = t.send("?expand 0 app:d kind=location-dialog title=Where");
    has(&out, "title=Where");
    t.send("?expand 1 app:at kind=location-well");
    let well = t.places.objects_number("app:at");
    let out = t.send(&format!("!click 0 l{well}-root"));
    has(&out, "!close 0 app:d");
    assert_eq!(t.places.panels.len(), 1);
}

#[test]
fn colors_and_language() {
    let mut t = Test::open();
    t.map("latitude=1 longitude=1 colors=\"water=#aaccee land=red nothing=#fff\" hide=\"water roads\" buildings=3d");
    let options = t.places.maps["app:map"].view.map.options().clone();
    assert!(options.has_walls && !options.theme.is_dark);
    t.send("@appearance settings:look color-scheme=dark");
    assert!(t.places.maps["app:map"].view.map.options().theme.is_dark);
    t.send("?expand 1 app:map kind=map-view latitude=1 longitude=1 scheme=light");
    assert!(!t.places.maps["app:map"].view.map.options().theme.is_dark);
    t.send("+theme compositor:t current accent=\"#ff0000\"");
    assert_eq!(
        t.places.maps["app:map"].view.map.options().accent,
        [255, 0, 0]
    );
}
