use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::icons::Picture;
use byo_kit::out::test_out;

use super::*;
use byo_map::loader::Content;
use byo_map::map::{INSTEAD, Options};
use byo_map::paint::Part;
use byo_map::shapes::Shapes;
use byo_map::stage::Drawn;
use byo_map::tiles;

struct Test {
    maps: Maps,
    take: Box<dyn Fn() -> String>,
    asked: Receiver<Question>,
    goes_on: bool,
}

impl Test {
    /// Without any threads, so that nobody is asked for anything
    fn new() -> Self {
        let (out, take) = test_out();
        let (web, asked) = mpsc::channel();
        let loader = Loader::new(None, |_| ());
        let painters = Painters::new(0, |_| ());
        let maps = Maps::new(out, None, loader, painters, web, |_| ());
        Self {
            maps,
            take: Box::new(take),
            asked,
            goes_on: true,
        }
    }

    /// With a window, and settings that allow everything
    fn open() -> Self {
        let mut t = Self::strict();
        t.send("!change 0 preference-search-allowed value=nominatim.openstreetmap.org");
        t.send("!change 0 preference-routes-allowed value=routing.openstreetmap.de");
        t
    }

    /// The same if nobody has allowed anything
    fn strict() -> Self {
        let mut t = Self::new();
        t.send("+appearance settings:look reduced-motion");
        t.maps.use_defaults();
        t.send("!resize 0 body width=1000 height=680 !resize 1 map width=720 height=680");
        t.send("!resize 2 side-place width=280 height=680 !resize 3 bar-place width=720 height=52");
        t.send("!range 0 list first=0 last=20");
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.goes_on &= self.maps.update(command);
        }
        (self.take)()
    }

    /// Answer the last question.
    fn answer(&mut self, data: &str) -> String {
        let question = self.asked.try_iter().last().expect("something was asked");
        self.maps.answer(search::Answer {
            id: question.id,
            result: Ok(data.as_bytes().to_vec()),
        });
        (self.take)()
    }

    fn is_quiet(&self) -> bool {
        self.asked.try_recv().is_err()
    }

    /// With directions from Lisboa to Porto
    fn routed() -> Self {
        let mut t = Self::open();
        t.maps.open("geo:41.15,-8.61");
        t.send("!press 0 side-to");
        t.send("!change 0 stop-0 value=\"38.72, -9.14\" entered");
        t.answer(ROUTES);
        t
    }

    fn moved(&mut self, lat: f64, lon: f64) -> String {
        let place = Place::new(lat, lon).unwrap();
        let accuracy = 10.0;
        self.maps.moved(Ok(locate::Found { place, accuracy }));
        (self.take)()
    }

    fn tile(&mut self, tile: tiles::Tile) -> String {
        let picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        let change = self.maps.map.learn_painted(Painted {
            tile,
            part: Part::Ground,
            generation: self.maps.map.drawing,
            picture: Some(picture),
            walls: None,
        });
        self.maps.changed(change);
        (self.take)()
    }
}

/// The fixture of `byo-map`
const VILLAGE: tiles::Tile = tiles::Tile {
    z: 14,
    x: 7327,
    y: 4429,
};

fn village_shapes() -> Shapes {
    let data = include_bytes!("../../../libs/map/tests/14-7327-4429.pbf.gz");
    Shapes::read(VILLAGE, data, &["is".to_owned()]).unwrap()
}

const TOWNS: &str = r#"[
    {"lat":"38.72","lon":"-9.14","name":"Lisboa","display_name":"Lisboa, Portugal"},
    {"lat":"41.15","lon":"-8.61","name":"Porto","display_name":"Porto, Portugal"}
]"#;

/// To the north, then to the east, 1112 m each. The other one is only the first half.
const ROUTES: &str = r#"{"code":"Ok","routes":[
    {"distance":2224,"duration":600,"geometry":"??o}@??o}@","legs":[{"summary":"A 1","steps":[
        {"distance":1112,"name":"Rua A","maneuver":{"type":"depart","location":[0,0]}},
        {"distance":1112,"name":"Rua B",
            "maneuver":{"type":"turn","modifier":"right","location":[0,0.01]}},
        {"distance":0,"name":"","maneuver":{"type":"arrive","location":[0.01,0.01]}}]}]},
    {"distance":1112,"duration":1200,"geometry":"??o}@?","legs":[{"summary":"N 2","steps":[
        {"distance":1112,"name":"Rua C","maneuver":{"type":"depart","location":[0,0]}},
        {"distance":0,"name":"","maneuver":{"type":"arrive","location":[0,0.01]}}]}]}]}"#;

#[test]
fn asking_first() {
    let mut t = Test::strict();
    let out = t.send("!change 0 find value=\"a town\" entered");
    assert!(out.contains("+app-window consent"), "{out}");
    assert!(out.contains("“a town”"), "{out}");
    assert!(out.contains("nominatim.openstreetmap.org, a server run by the OpenStreetMap"));
    assert!(out.contains("only-people"), "{out}");
    assert!(t.is_quiet());
    // Enter was only meant for the field.
    t.send("!keydown 0 consent-body key=Enter");
    let out = t.send("!press 0 consent-more");
    assert!(out.contains("Hide Details"), "{out}");
    assert!(t.is_quiet());

    let out = t.send("!press 1 consent-no");
    assert!(out.contains("-app-window consent"), "{out}");
    assert!(out.contains("Nothing was sent"), "{out}");
    assert_eq!(t.maps.typed.as_deref(), Some("a town"));
    for (i, end) in ["!keydown 1 consent-body key=Escape", "!close 0 consent"]
        .into_iter()
        .enumerate()
    {
        let i = i + 1;
        let out = t.send(&format!("!change {i} find value=\"a town\" entered"));
        assert!(out.contains("+app-window consent"), "it asks again: {out}");
        assert!(t.send(end).contains("-app-window consent"));
    }
    assert!(t.is_quiet());

    t.send("!change 3 find value=\"a town\" entered");
    let out = t.send("!press 2 consent-yes");
    assert!(
        out.contains(".set preference-search-allowed value=nominatim.openstreetmap.org"),
        "{out}"
    );
    assert!(out.contains("-app-window consent"), "{out}");
    let url = t.asked.try_recv().unwrap().url;
    assert!(url.contains("q=a%20town"), "{url}");
    assert!(t.is_quiet(), "only once");
    let out = t.send("!change 4 find value=other entered");
    assert!(!out.contains("consent"), "{out}");
    assert!(!t.is_quiet());
}

#[test]
fn everything_asks_first() {
    let mut t = Test::strict();
    let out = t.send("!open 0 main url=\"geo:0,0?q=Rua%20Nova\"");
    assert!(out.contains("+app-window consent"), "{out}");
    assert!(
        out.contains("value=\"Rua Nova\""),
        "it is in the field: {out}"
    );
    t.send("!press 0 consent-no");
    t.send("!pointerdown 0 map x=350 y=300 button=2 client-x=500 client-y=400");
    let out = t.send("!activate 0 pop-what !close 0 popup");
    assert!(out.contains("This exact location"), "{out}");
    t.send("!press 1 consent-no");
    let out = t.send("!change 0 find value=\"38.7, -9.1\" entered");
    assert!(!out.contains("consent"), "nobody has to know these: {out}");
    assert!(t.is_quiet());
}

#[test]
fn both_ask_by_themselves() {
    let mut t = Test::strict();
    t.send("!change 0 preference-search-allowed value=nominatim.openstreetmap.org");
    t.maps.open("geo:41.15,-8.61");
    t.send("!press 0 side-to");
    let out = t.send("!change 0 stop-0 value=\"38.72, -9.14\" entered");
    assert!(out.contains("+app-window consent"), "{out}");
    assert!(out.contains("routing.openstreetmap.de"), "{out}");
    assert!(out.contains("logs requests"), "{out}");
    assert!(
        out.contains("+button side-route"),
        "it can ask again: {out}"
    );
    t.send("!press 1 consent-no");
    // The other way to travel is another question.
    assert!(
        t.send("!change 0 mode value=foot")
            .contains("+app-window consent")
    );
    t.send("!press 2 consent-no");
    assert!(t.is_quiet());
    t.send("!press 3 side-route");
    assert!(t.is_quiet());
    t.send("!press 4 consent-yes");
    let url = t.asked.try_recv().unwrap().url;
    assert!(url.contains("routed-foot"), "{url}");

    let mut t = Test::strict();
    t.send("!change 0 preference-routes-allowed value=routing.openstreetmap.de");
    let out = t.send("!change 0 find value=x entered");
    assert!(out.contains("+app-window consent"), "{out}");
    assert!(t.is_quiet());
}

#[test]
fn another_server_asks_again() {
    let mut t = Test::open();
    t.send("!change 1 opt-search value=https://maps.example.org/");
    let out = t.send("!change 0 find value=x entered");
    assert!(out.contains("sent to maps.example.org. "), "{out}");
    // It changes while the question is there.
    let out = t.send("!change 2 opt-search value=https://b.example.org/");
    assert!(out.contains("sent to b.example.org. "), "{out}");
    assert!(t.is_quiet());
    t.send("!press 0 consent-yes");
    let url = t.asked.try_recv().unwrap().url;
    assert!(url.starts_with("https://b.example.org/search?"), "{url}");

    // Someone takes it back.
    let out = t.send("!keydown 0 body key=\",\" mod-ctrl");
    assert!(out.contains("Online search"), "{out}");
    assert!(out.contains("b.example.org=Allowed"), "{out}");
    let out = t.send("!change 0 preference-in-search-allowed value=ask");
    assert!(
        out.contains(".set preference-search-allowed value=ask"),
        "{out}"
    );
    let out = t.send("!change 1 find value=y entered");
    assert!(out.contains("+app-window consent"), "{out}");
    assert!(t.is_quiet());
}

#[test]
fn a_link_before_the_settings() {
    let mut t = Test::new();
    t.maps.open("geo:0,0?q=Lisboa");
    t.send("!change 0 preference-search-allowed value=nominatim.openstreetmap.org");
    assert!(t.is_quiet(), "it could be another server");
    t.send("!change 0 opt-search value=https://maps.example.org");
    assert!(t.is_quiet());
    t.maps.use_defaults();
    assert_eq!(t.maps.sources.search, "https://maps.example.org");
    assert!((t.take)().contains("+app-window consent"));
    assert!(t.is_quiet());

    let mut t = Test::new();
    t.maps.open("geo:0,0?q=Lisboa");
    t.send("!change 0 preference-search-allowed value=nominatim.openstreetmap.org");
    t.maps.use_defaults();
    assert!(!t.is_quiet(), "that was allowed before");
}

#[test]
fn nobody_is_asked_too_early() {
    let mut t = Test::new();
    let out = t.send("!resize 0 map width=700 height=600");
    assert!(
        t.maps.map.loader.wanted().is_empty(),
        "not without settings"
    );
    assert!(out.contains("OpenStreetMap contributors"), "{out}");
    t.send("!change 0 opt-tiles value=\"https://t.example.org/{z}/{x}/{y}\"");
    t.send("!change 0 opt-vector-tiles value=https://t.example.org/planet");
    assert!(
        t.maps.map.loader.wanted().is_empty(),
        "it could be another style"
    );
    t.send("!change 0 preference-style value=standard");
    assert_eq!(t.maps.sources.shapes, "https://t.example.org/planet");
    assert!(!t.maps.map.loader.wanted().is_empty());
    let out = t.send("!change 0 opt-vector-tiles-credit value=\"Someone else\"");
    assert!(out.contains("Someone else"), "{out}");
    assert!(t.asked.try_recv().is_err());
}

#[test]
fn moving() {
    let mut t = Test::open();
    let first = t.maps.map.painters.wanted()[0];
    assert_eq!(first.source().z, 1);
    assert!(t.maps.map.loader.wanted().contains(&first.source()));
    let out = t.tile(first);
    assert!(out.contains("+view t2_"), "{out}");
    let before = t.maps.map.mover.camera;
    let out = t.send("!pointerdown 0 map x=100 y=100 button=0");
    // It comes after each press.
    t.send("!gotpointercapture 0 map pointer-id=1");
    assert!(out.contains("handled=true capture=true"), "{out}");
    let out = t.send("!pointermove 0 map x=102 y=100");
    assert!(!out.contains("level"), "it could be a click: {out}");
    let out = t.send("!pointermove 1 map x=150 y=100");
    assert!(out.contains("@view level2"), "{out}");
    assert!(t.maps.map.mover.camera.x < before.x);
    t.send("!pointerup 0 map x=150 y=100");
    let out = t.send("!pointermove 2 map x=250 y=100");
    assert!(out.contains("handled=false"), "{out}");

    let zoom = t.maps.map.mover.camera.zoom;
    t.send("!pinch 0 map phase=start x=300 y=300");
    t.send("!pinch 1 map phase=move scale=2 delta=2 x=300 y=300");
    t.send("!pinch 2 map phase=end x=300 y=300");
    assert!((t.maps.map.mover.camera.zoom - zoom - 1.0).abs() < 1e-9);
    t.send("!pinch 3 map phase=move source=wheel scale=0.5 delta=0.5 x=300 y=300");
    assert!((t.maps.map.mover.camera.zoom - zoom).abs() < 1e-9);
    t.send("!dblclick 0 map x=1 y=1");
    assert!(
        (t.maps.map.mover.camera.zoom - zoom).abs() < 1e-9,
        "that was a button"
    );
    t.send("!pointerdown 1 map x=1 y=101 button=0 !pointerup 1 map x=1 y=101");
    t.send("!dblclick 1 map x=1 y=101");
    assert_eq!(t.maps.map.mover.camera.zoom, zoom + 1.0);
    t.send("!keydown 0 map key=-");
    assert_eq!(t.maps.map.mover.camera.zoom, zoom);
    let x = t.maps.map.mover.camera.x;
    t.send("!keydown 1 map key=ArrowRight !scroll 0 map delta-x=80 delta-y=0");
    assert!((t.maps.map.mover.camera.x - x).abs() < 1e-9);
    t.send("!change 0 preference-wheel value=zoom !scroll 1 map delta-x=0 delta-y=40 x=1 y=1");
    assert_eq!(t.maps.map.mover.camera.zoom, zoom + 1.0);
}

#[test]
fn between_the_buttons_of_the_toolbar() {
    let mut t = Test::open();
    let before = t.maps.map.mover.camera;
    for button in [0, 2] {
        let out = t.send(&format!("!pointerdown 0 map x=500 y=51 button={button}"));
        assert!(out.contains("handled=false"), "it is for the window: {out}");
        assert!(!out.contains("+popup"), "{out}");
    }
    let out = t.send("!pointermove 0 map x=600 y=51 !dblclick 0 map x=500 y=51");
    assert!(!out.contains("handled=true"), "{out}");
    assert_eq!(t.maps.map.mover.camera, before);
    assert!(
        t.send("!pointerdown 1 map x=500 y=52 button=0")
            .contains("handled=true")
    );
    t.send("!pointerup 0 map x=500 y=52");
    // There is nothing to move.
    t.send("!configure 0 w mode=fullscreen");
    assert!(
        t.send("!pointerdown 2 map x=500 y=51 button=0")
            .contains("handled=true")
    );
}

#[test]
fn the_buttons_stay_while_following() {
    let mut t = Test::routed();
    t.maps.routes[0].steps[1].text = "Turn right onto Rua de ".to_owned() + &"Nossa ".repeat(30);
    let out = t.send("!press 0 side-follow !press 1 side-next");
    let what = out.rsplit_once("+view follow-what ").expect(&out).1;
    assert!(what.starts_with("class=\"w-full h-12 "), "{what}");
    assert!(what.contains('…'), "{what}");
    // At the last step, there is no other one, but still the space for it.
    let out = t.send("!press 2 side-next");
    assert!(
        out.contains("+view follow-next class=\"w-full h-5 "),
        "{out}"
    );
    assert!(!out.contains("Then:"), "{out}");
}

#[test]
fn frames() {
    let mut t = Test::open();
    t.send("@appearance settings:look ~reduced-motion");
    let zoom = t.maps.map.mover.camera.zoom;
    let out = t.send("!press 0 do-in");
    let (_, seq) = out.split_once("?frame ").expect(&out);
    let seq = seq.split(' ').next().unwrap().to_owned();
    let out = t.send(&format!(".frame {seq} time=1000000 refresh=16666"));
    assert!(out.contains("?frame "), "{out}");
    let now = t.maps.map.mover.camera.zoom;
    assert!(now > zoom && now < zoom + 1.0);
    // Nobody can see it.
    let seq = t.maps.map.waits().unwrap();
    let out = t.send(&format!(".frame {seq} error=unhandled"));
    assert!(!out.contains("?frame "), "{out}");
    assert_eq!(t.maps.map.mover.camera.zoom, zoom + 1.0);
}

#[test]
fn searching() {
    let mut t = Test::open();
    t.send("!input 0 find value=Lis !change 0 find value=Lis");
    assert!(t.asked.try_recv().is_err(), "only with Enter");
    let out = t.send("!change 1 find value=\"a town\" entered");
    assert!(out.contains("Searching…"), "{out}");
    let out = t.answer(TOWNS);
    assert!(out.contains("count=2") && out.contains("Porto"), "{out}");
    assert!(out.contains("+view pin-found1"), "{out}");

    let out = t.send("!select 0 list selected=1");
    assert!(out.contains("content=Porto"), "{out}");
    assert!(out.contains("+view pin-chosen"), "{out}");
    assert_eq!(t.maps.saved.recent[0].name, "Porto");
    let out = t.send("!keydown 0 body key=c mod-ctrl");
    assert!(out.contains("+clipboard copied"), "{out}");
    let out = t.send("?paste 0 copied type=text/plain");
    assert!(out.contains("41.15000, -8.61000"), "{out}");
    t.send("-clipboard copied");
    let out = t.send("?paste 1 copied type=text/plain");
    assert!(out.contains("error=unhandled"), "{out}");

    // Nobody has to be asked for these.
    t.send("!change 2 find value=\"38.7, -9.1\" entered");
    assert!(t.asked.try_recv().is_err());
    assert_eq!(t.maps.chosen.as_ref().unwrap().place.lat, 38.7);
    t.send("!change 3 find value=nowhere entered");
    let out = t.answer("[]");
    assert!(out.contains("No results"), "{out}");
    t.send("!change 4 find value=nowhere entered");
    let out = t.answer("<html>");
    assert!(out.contains("invalid response"), "{out}");
}

#[test]
fn an_old_answer_counts_no_more() {
    let mut t = Test::open();
    t.send("!change 0 find value=a entered");
    let id = t.asked.recv().unwrap().id;
    t.send("!change 1 find value=b entered");
    let result = Ok(TOWNS.as_bytes().to_vec());
    t.maps.answer(search::Answer { id, result });
    assert!(t.maps.results.is_none());
    t.answer(TOWNS);
    assert!(t.maps.results.is_some());
}

#[test]
fn favorites() {
    let mut t = Test::open();
    let out = t.send("!press 0 do-favorite");
    assert!(out.contains("handled=false"), "there is nothing: {out}");
    t.maps.open("geo:38.7,-9.1?z=12");
    assert_eq!(t.maps.map.mover.camera.zoom, 12.0);
    let out = t.send("!keydown 0 body key=d mod-ctrl");
    assert!(out.contains("Remove from Favorites"), "{out}");
    t.send("!change 0 fav-name value=\"At “home”\"");
    assert_eq!(t.maps.saved.favorites[0].name, "At “home”");
    let out = t.send("!keydown 1 body key=Escape");
    assert!(out.contains("+view pin-star0"), "{out}");
    assert!(
        out.contains("count=1") && out.contains("At “home”"),
        "{out}"
    );
    // Its pin is in the middle of what is below the toolbar.
    t.send("!pointerdown 0 map x=360 y=364 button=0 !pointerup 0 map x=360 y=364");
    assert!(t.maps.chosen.is_some());
    t.send("!activate 0 menu-favorite");
    assert!(t.maps.saved.favorites.is_empty());
}

#[test]
fn routes() {
    let mut t = Test::open();
    t.maps.open("geo:41.15,-8.61");
    let out = t.send("!press 0 side-to");
    assert!(out.contains("+text-field stop-0"), "{out}");
    assert!(t.asked.try_recv().is_err(), "it doesn't know from where");
    t.send("!change 0 stop-0 value=Lisboa entered");
    let out = t.answer(TOWNS);
    assert!(out.contains("count=2"), "{out}");
    t.send("!select 0 list selected=0");
    let question = t.asked.recv().unwrap();
    assert!(
        question
            .url
            .contains("routed-car/route/v1/driving/-9.140000,38.720000;-8.61"),
        "{}",
        question.url
    );
    t.send("!change 0 mode value=foot");
    let route = r#"{"code":"Ok","routes":[{"distance":3000,"duration":2400,
        "geometry":"_p~iF~ps|U_ulLnnqC","legs":[{"steps":[{"distance":3000,"name":"Rua A",
        "maneuver":{"type":"depart","location":[-9.14,38.72]}}]}]}]}"#;
    let out = t.answer(route);
    assert!(out.contains("40 min · 3.0 km"), "{out}");
    assert!(out.contains("Start on Rua A"), "{out}");
    assert!(out.contains("+view piece0"), "{out}");
    assert!(out.contains("Directions by OSRM"), "{out}");
    let out = t.send("!activate 0 menu-swap");
    assert!(out.contains("-view piece0"), "{out}");
    let url = t.asked.recv().unwrap().url;
    assert!(url.contains("routed-foot/route/v1/driving/-8.61"), "{url}");
    let out = t.send("!keydown 0 body key=Escape");
    assert!(out.contains("-view route-places"), "{out}");
}

#[test]
fn several_ways_and_stops() {
    let mut t = Test::routed();
    assert_eq!(t.maps.routes.len(), 2);
    assert!(t.maps.rows()[1].title.contains("right onto Rua B"));
    let shown = draw::top(&t.maps);
    let mut page = Page::new(());
    shown.into_iter().for_each(|part| part.draw(&mut page));
    page.send(&t.maps.out);
    let out = (t.take)();
    assert!(
        out.contains("10 min · 2.2 km · A 1") && out.contains("20 min · 1.1 km · N 2"),
        "{out}"
    );
    let out = t.send("!change 0 alternative value=1");
    assert!(out.contains("Via N 2"), "{out}");
    assert!(out.contains("Start on Rua C"), "{out}");
    assert!(t.is_quiet(), "it knows that one already");

    let out = t.send("!press 1 side-add-stop");
    assert!(out.contains("placeholder=Stop"), "{out}");
    assert!(t.is_quiet(), "nothing is different yet");
    t.send("!change 1 stop-2 value=\"40, -8\" entered");
    let url = t.asked.try_recv().unwrap().url;
    let places = "-9.140000,38.720000;-8.000000,40.000000;-8.610000,41.150000?";
    assert!(url.contains(places), "{url}");
    t.send("!reorder 0 places order=\"place-2\\nplace-0\\nplace-1\" item=place-2");
    let url = t.asked.try_recv().unwrap().url;
    assert!(url.contains("/-8.000000,40.000000;-9.140000"), "{url}");
    t.send("!press 0 drop-2");
    let url = t.asked.try_recv().unwrap().url;
    assert!(url.contains("/-9.140000,38.720000;-8.610000"), "{url}");
    assert!(t.send("!press 1 drop-0").contains("handled=false"));
}

#[test]
fn following() {
    let mut t = Test::routed();
    let out = t.send("!press 0 side-follow");
    assert!(out.contains("+view follow"), "{out}");
    assert!(out.contains("Step 1 of 3"), "{out}");
    assert!(out.contains("+view pin-step"), "{out}");
    let out = t.send("!keydown 0 map key=ArrowRight");
    assert!(out.contains("Step 2 of 3"), "{out}");
    assert!(out.contains("selected=1") && out.contains(".reveal list index=1"));
    t.send("!keydown 1 map key=ArrowLeft");
    assert_eq!(t.maps.selected, Some(0));

    // Half of the first street
    let out = t.moved(0.005, 0.0);
    assert!(
        out.contains("In 560 m") || out.contains("In 550 m"),
        "{out}"
    );
    assert_eq!(t.maps.selected, Some(1));
    // Someone looks at a later one, until it matters again.
    t.send("!keydown 2 map key=\" \"");
    t.moved(0.006, 0.0);
    assert_eq!(t.maps.selected, Some(2));

    let out = t.moved(0.005, -0.01);
    assert!(out.contains("You’re off the route"), "{out}");
    assert!(t.is_quiet(), "only if someone asks");
    t.send("!press 1 side-again");
    let url = t.asked.try_recv().unwrap().url;
    assert!(
        url.contains("/-0.010000,0.005000;-8.610000,41.150000?"),
        "{url}"
    );
    assert!(t.maps.route().is_some(), "the old one is still there");
    let out = t.send("!keydown 0 body key=Escape");
    assert!(out.contains("-view follow"), "{out}");
    assert_eq!(t.maps.ends[0].as_ref().unwrap().place.lat, 38.72);
    t.moved(0.006, 0.0);
    assert!(t.maps.position.is_none(), "nobody follows any more");
}

#[test]
fn following_without_a_position() {
    let mut t = Test::routed();
    t.send("!keydown 0 body key=r mod-ctrl mod-shift");
    t.maps.moved(Err("No.".into()));
    let out = (t.take)();
    assert!(out.contains("Your location isn’t available"), "{out}");
    assert!(!out.contains("side-again"), "{out}");
    let out = t.send("!press 1 side-next");
    assert!(out.contains("Step 2 of 3"), "{out}");
    let place = Place::new(0.005, 0.0).unwrap();
    let accuracy = 5000.0;
    t.maps.moved(Ok(locate::Found { place, accuracy }));
    assert!((t.take)().contains("approximate"));
    assert_eq!(t.maps.selected, Some(1));
}

#[test]
fn a_point_of_the_map() {
    let mut t = Test::open();
    let out = t.send(
        "!pointerdown 0 map x=350 y=300 button=2 client-x=500 client-y=400 seat=compositor:seat",
    );
    assert!(
        out.contains("+popup popup x=500 y=400 seat=compositor:seat"),
        "{out}"
    );
    t.send("!activate 0 pop-what !close 0 popup");
    let place = t.maps.point.unwrap();
    let out = t.answer(r#"{"lat":"1","lon":"2","name":"","display_name":"Main Street, Town"}"#);
    assert!(out.contains("Main Street"), "{out}");
    assert_eq!(t.maps.chosen.as_ref().unwrap().place, place);
    t.send("!activate 1 pop-to-point");
    assert_eq!(t.maps.ends[1].as_ref().unwrap().place, place);
}

#[test]
fn where_i_am() {
    let mut t = Test::open();
    let out = t.send("!press 0 do-here");
    assert!(out.contains("Finding your location…"), "{out}");
    t.maps.located(Err("No.".into()));
    let out = (t.take)();
    assert!(out.contains("content=No."), "{out}");
    let place = Place::new(38.7, -9.1).unwrap();
    let accuracy = 30.0;
    t.maps.located(Ok(locate::Found { place, accuracy }));
    let out = (t.take)();
    assert!(out.contains("+view pin-here"), "{out}");
    t.send("!press 1 do-directions");
    assert_eq!(t.maps.ends[0].as_ref().unwrap().name, HERE);
}

#[test]
fn dark_and_narrow() {
    let mut t = Test::open();
    let old = t.maps.map.drawing;
    t.send("@appearance settings:look color-scheme=light");
    assert_ne!(t.maps.map.drawing, old, "it needs other pictures");
    let old = t.maps.map.drawing;
    let out = t.send("!activate 0 menu-dark-always");
    assert!(
        out.contains(".set preference-dark-map value=always"),
        "{out}"
    );
    assert_ne!(t.maps.map.drawing, old);
    let old = t.maps.map.drawing;
    t.send("@appearance settings:look color-scheme=dark");
    assert_eq!(t.maps.map.drawing, old);
    let out = t.send("!resize 0 body width=400 height=600");
    assert!(
        out.contains("bottom-0 w-full"),
        "the panel is at the bottom: {out}"
    );
    t.send("!resize 1 map width=400 height=600 !resize 2 side-place width=400 height=200");
    assert_eq!(t.maps.map.mover.middle(), (200.0, 226.0));
}

#[test]
fn hiding_the_panel() {
    let mut t = Test::open();
    t.maps.open("geo:38.7,-9.1?z=12");
    let at = |t: &Test| {
        let place = Place::new(38.7, -9.1).unwrap();
        let (x, y) = t
            .maps
            .map
            .mover
            .camera
            .to_screen(place.point(), t.maps.map.mover.size);
        (x.round(), y.round())
    };
    assert_eq!(at(&t), (360.0, 366.0));
    let out = t.send("!press 0 do-side");
    assert!(out.contains("collapsed=true"), "{out}");
    assert!(out.contains("Show Sidebar"), "{out}");
    t.send("!resize 1 map width=1000 height=680");
    assert_eq!(at(&t), (500.0, 366.0));
    // There is no other place for this now.
    t.maps.located(Err("No.".into()));
    assert!((t.take)().contains("+view over-note"));
    // Whoever looks for something needs it.
    let out = t.send("!keydown 0 body key=f mod-ctrl");
    assert!(out.contains("collapsed=false"), "{out}");
    assert!(out.contains(".focus find"), "{out}");
    assert!(!t.maps.is_side_hidden);
    // With the line at its side
    let out = t.send("!change 0 split collapsed=true");
    assert!(out.contains("Show Sidebar"), "{out}");
}

#[test]
fn links_and_the_end() {
    let mut t = Test::open();
    let out = t.send("!pointerdown 0 link-credit");
    assert!(out.contains("handled=false"), "nobody opens them: {out}");
    let out = t.send("+opener apps:opener !pointerdown 1 link-credit");
    assert!(
        out.contains("apps:opener") && out.contains(COPYRIGHT),
        "{out}"
    );
    t.send("!open 0 main url=\"geo:0,0?q=Rua%20Nova\"");
    assert!(t.asked.recv().unwrap().url.contains("q=Rua%20Nova"));
    assert!(t.goes_on);
    t.send("!keydown 0 body key=w mod-ctrl");
    assert!(!t.goes_on);
}

#[test]
fn sharing_a_place() {
    let mut t = Test::open();
    assert!(!t.send("!activate 0 menu-share").contains("+share"));
    t.send("!input 0 find value=\"a town\" !change 0 find value=\"a town\" entered");
    t.answer(TOWNS);
    t.send("!select 0 list selected=1");
    let out = t.send("!activate 1 menu-share seat=c:s");
    assert!(
        out.contains("+share share parent=w title=Porto text="),
        "{out}"
    );
    let link = "https://www.openstreetmap.org/?mlat=41.15000&mlon=-8.61000#map=";
    assert!(out.contains(link), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    assert!(t.send("!press 0 do-share").contains(link));
    t.send("!close 0 share");
    // Any point of the map
    t.send("!pointerdown 0 map x=350 y=300 button=2 client-x=500 client-y=400");
    let out = t.send("!activate 2 pop-share-point !close 0 popup");
    assert!(
        out.contains("+share share parent=w") && out.contains("openstreetmap.org/?mlat="),
        "{out}"
    );
}

#[test]
fn settings() {
    let mut t = Test::open();
    let out = t.send("!keydown 0 body key=\",\" mod-ctrl");
    assert!(out.contains("+app-window preferences"), "{out}");
    let out = t.send("!change 0 preference-in-units value=imperial");
    assert!(
        out.contains(".set preference-units value=imperial"),
        "{out}"
    );
    assert!(t.maps.is_imperial);
    let out = t.send("!keydown 0 preferences-body key=Escape");
    assert!(out.contains("-app-window preferences"), "{out}");
}

/// Close to the village whose data is there
fn village() -> Test {
    let mut t = Test::open();
    t.maps.open("geo:63.419,-19.005?z=17");
    t.maps.learn(News::Tile {
        tile: VILLAGE,
        generation: t.maps.map.generation,
        content: Some(Content::Shapes(village_shapes().into())),
    });
    t.send("!press 0 do-side !resize 1 map width=1000 height=680");
    t
}

#[test]
fn points_can_be_clicked() {
    let mut t = village();
    let place = Place::new(63.418_054, -19.004_229).unwrap();
    let mover = &t.maps.map.mover;
    let (x, y) = mover.camera.to_screen(place.point(), mover.size);
    let out = t.send(&format!(
        "!pointerdown 0 map x={x} y={y} button=0 !pointerup 0 map x={x} y={y}"
    ));
    let chosen = t.maps.chosen.as_ref().expect(&out);
    assert_eq!(chosen.name, "Mineral Shed Museum");
    assert_eq!(chosen.detail, "Museum");
}

#[test]
fn what_is_on_the_map() {
    let mut t = village();
    assert!(!t.maps.map.labels.is_empty());
    let out = t.send("!activate 0 menu-points-none");
    assert!(out.contains(".set preference-points value=none"), "{out}");
    let out = t.send("!activate 1 menu-labels");
    assert!(out.contains(".set preference-labels value=false"), "{out}");
    assert!(t.maps.map.labels.is_empty());
    let old = t.maps.map.drawing;
    t.send("!activate 2 menu-buildings !activate 3 menu-style-quiet");
    assert!(!t.maps.settings.is("buildings"));
    assert_ne!(t.maps.map.drawing, old, "it has other colors");
    // On a display with more pixels
    let old = t.maps.map.drawing;
    t.send("!resize 0 map width=1000 height=680 scale=2");
    assert_ne!(t.maps.map.drawing, old);
}

#[test]
fn buildings_with_walls() {
    let mut t = village();
    let wanted = |t: &Test| t.maps.map.skyline.wanted().map(|job| job.scene);
    let scene = wanted(&t).expect("it is close enough");
    assert_eq!(scene.camera, t.maps.map.mover.camera);
    assert!(
        scene.is_slanted,
        "with less motion, roofs stay where they are"
    );
    let out = t.send("!activate 0 menu-buildings-3d");
    assert!(
        out.contains(".set preference-buildings-3d value=false"),
        "{out}"
    );
    assert!(wanted(&t).is_none());
    t.send("!activate 1 menu-buildings-3d !activate 2 menu-buildings");
    assert!(wanted(&t).is_none(), "without buildings, none have walls");
    t.send("!activate 3 menu-buildings");
    assert!(wanted(&t).is_some());
    t.maps.open("geo:63.419,-19.005?z=15");
    assert!(wanted(&t).is_none(), "from far away, they are flat");
}

/// The village, with a GPU that draws when the test says so
fn with_gpu() -> Test {
    let mut t = village();
    t.maps.map.stage = Stage::idle();
    t.maps.learn_stage(stage::News::Ready);
    (t.take)();
    t
}

#[test]
fn flat_houses_from_before_the_gpu() {
    let mut t = with_gpu();
    let painted = |part| Painted {
        tile: VILLAGE,
        part,
        generation: t.maps.map.drawing,
        picture: Some(Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        }),
        walls: None,
    };
    let (houses, ground) = (painted(Part::Houses), painted(Part::Ground));
    // They would be in the place of the ground.
    assert!(matches!(t.maps.map.learn_painted(houses), Change::Nothing));
    assert!(matches!(t.maps.map.learn_painted(ground), Change::Map));
}

impl Test {
    /// Give it the picture that it wants, and then the next frame.
    fn drawn(&mut self) -> String {
        let shot = self.maps.map.stage.wanted().expect("it wants one").clone();
        let props = vec![val("frame", "1")];
        let drawn = Drawn { shot, props };
        self.maps.learn_stage(stage::News::Drawn(drawn));
        let out = (self.take)();
        let seq = self.maps.map.waits().unwrap();
        self.send(&format!(".frame {seq} time=1000000 refresh=16666"));
        out
    }
}

#[test]
fn turning() {
    let mut t = with_gpu();
    let out = t.drawn();
    assert!(out.contains("+buffer scene-pixels"), "{out}");
    assert!(out.contains("?frame "), "{out}");
    assert!(out.contains("+view do-compass"), "{out}");
    assert!(out.contains("+button do-tilt label=3D"), "{out}");
    assert!(!t.maps.map.stage.is_drawing(), "nothing has changed");
    let out = t.send("!pointerdown 0 map x=500 y=300 button=2");
    assert!(out.contains("handled=true capture=true"), "{out}");
    let out = t.send("!pointermove 0 map x=600 y=200");
    assert!(
        !out.contains("+view do-compass"),
        "it isn't drawn yet: {out}"
    );
    let camera = t.maps.map.mover.camera;
    assert!((camera.bearing - 40.0).abs() < 1e-6 && (camera.pitch - 30.0).abs() < 1e-6);
    let out = t.drawn();
    assert!(out.contains("+view do-compass"), "together with it: {out}");
    let out = t.send("!pointerup 0 map x=600 y=200 button=2");
    assert!(!out.contains("+popup"), "{out}");
    let out = t.send("!pointerdown 1 do-compass x=16 y=2 button=0");
    assert!(out.contains("handled=true capture=true"), "{out}");
    t.send("!pointerup 2 do-compass x=16 y=3 button=0");
    assert!(t.maps.map.mover.camera.is_flat());
    t.drawn();

    // From the top to the right
    t.send("!pointerdown 3 do-compass x=16 y=2 button=0 !pointermove 1 do-compass x=30 y=16");
    assert!((t.maps.map.mover.camera.bearing + 90.0).abs() < 1e-6);
    t.send("!pointerup 3 do-compass x=30 y=16 button=0");
    t.drawn();
    let out = t.send("!press 0 do-tilt");
    let camera = t.maps.map.mover.camera;
    assert!((camera.pitch - hands::LEAN).abs() < 1e-6 && (camera.bearing + 90.0).abs() < 1e-6);
    assert!(out.contains("+button do-tilt label=2D"), "{out}");
    t.drawn();
    t.send("!press 1 do-tilt");
    assert_eq!(t.maps.map.mover.camera.pitch, 0.0);
    t.drawn();
    t.send("!activate 1 menu-north");
    assert!(t.maps.map.mover.camera.is_flat());
    t.drawn();

    let out = t.send("!pointerdown 2 map x=500 y=300 button=2 client-x=1 client-y=1");
    assert!(!out.contains("+popup"), "{out}");
    let out = t.send("!pointerup 1 map x=501 y=300 button=2 client-x=1 client-y=1");
    assert!(out.contains("+popup popup"), "{out}");
    t.send("!keydown 0 map key=ArrowUp mod-shift !activate 0 menu-turn-right");
    let camera = t.maps.map.mover.camera;
    assert!(
        (camera.pitch - hands::TILT).abs() < 1e-6 && (camera.bearing - hands::TURN).abs() < 1e-6
    );
}

#[test]
fn if_the_gpu_fails() {
    let mut t = with_gpu();
    t.drawn();
    t.send("!activate 0 menu-tilt-more");
    let failed = stage::News::Failed("it is gone".into());
    t.maps.learn_stage(failed);
    let out = (t.take)();
    assert!(out.contains("-buffer scene-pixels"), "{out}");
    assert!(out.contains("-view do-compass"), "{out}");
    assert!(t.maps.map.mover.camera.is_flat() && !t.maps.map.mover.can_turn);
    assert!(t.maps.map.skyline.wanted().is_some());
    // As it was
    let out = t.send("!pointerdown 0 map x=500 y=300 button=2");
    assert!(out.contains("+popup popup"), "{out}");
    t.send("!activate 1 menu-tilt-more");
    assert!(t.maps.map.mover.camera.is_flat());

    let mut t = with_gpu();
    t.drawn();
    let error = "error=not-found";
    for i in 0..4 {
        assert!(t.maps.map.stage.is_on());
        t.send(&format!(".release scene-pixels frame={i} {error}"));
    }
    assert!(!t.maps.map.stage.is_on());
}

#[test]
fn colors() {
    assert_eq!(read_color("#3b82f6"), Some(Options::default().accent));
    assert_eq!(read_color("#3b82f680"), Some(Options::default().accent));
    assert_eq!(read_color("red"), None);
    let mut t = Test::new();
    t.send("+theme c:light accent='#ff0000' +theme c:dark accent='#010203' current");
    assert_eq!(t.maps.map.options().accent, [1, 2, 3]);
}

#[test]
fn the_classic_map() {
    let mut t = village();
    let old = t.maps.map.generation;
    let out = t.send("!activate 0 menu-style-classic");
    assert_ne!(t.maps.map.generation, old);
    assert!(t.maps.map.labels.is_empty(), "they are in its pictures");
    assert!(out.contains("\"© OpenStreetMap contributors\""), "{out}");
    assert_eq!(t.maps.map.mover.most, 19.0);
    assert!(t.maps.map.loader.wanted().iter().any(|t| t.z == 17));
}

#[test]
fn without_the_usual_server() {
    let mut t = Test::open();
    let trouble = |t: &Test, is_lasting| News::Trouble {
        text: "The map server is busy",
        generation: t.maps.map.generation,
        is_lasting,
    };
    let news = trouble(&t, false);
    t.maps.learn(news);
    assert!(!t.maps.map.is_classic());
    let (old, news) = (t.maps.map.generation, trouble(&t, true));
    t.maps.learn(news);
    assert!(t.maps.map.is_classic());
    assert_ne!(t.maps.map.generation, old);
    assert!((t.take)().contains(INSTEAD));
    // What the other one still says is late.
    t.maps.learn(News::Trouble {
        text: "",
        generation: old,
        is_lasting: false,
    });
    assert_eq!(t.maps.map.trouble, INSTEAD);
    // Whoever chooses it again wants to see it.
    t.send("!activate 0 menu-style-standard");
    assert!(!t.maps.map.is_classic() && t.maps.map.trouble.is_empty());
}

#[test]
fn handed_over_to_a_monitor() {
    let mut t = Test::open();
    t.send("!resize 0 body width=390 height=844 !resize 1 map width=390 height=844");
    let out = t.send("!configure 0 w width=390 height=844 device=phone");
    assert!(out.contains("-button do-in"), "fingers do that: {out}");
    t.send("@appearance settings:look device=phone");
    let out = t.send("!configure 1 w width=1000 height=700");
    assert!(!t.maps.is_phone && out.contains("+button do-in"), "{out}");
}

#[test]
fn the_panel_on_a_phone() {
    let mut t = Test::open();
    t.send("!resize 0 body width=390 height=844 !resize 1 map width=390 height=844");
    let out = t.send("@appearance settings:look device=phone");
    assert!(out.contains("-button do-in"), "fingers do that: {out}");
    t.send("!resize 1 side-place width=390 height=120");
    assert!(t.maps.is_low());
    // It is pulled up, and stays at half of the height.
    t.send("!pointerdown 0 grip client-y=730 button=0");
    let out = t.send("!pointermove 0 grip client-y=480");
    assert!(out.contains("h-[370px]"), "{out}");
    let out = t.send("!pointerup 0 grip client-y=480");
    assert!(!t.maps.is_low() && !out.contains("h-[370px]"), "{out}");
    t.send("!resize 2 side-place width=390 height=422");
    // Up to the toolbar, and with a tap back again
    let out = t.send("!pointerdown 1 grip client-y=480 button=0 !pointermove 1 grip client-y=60");
    assert!(out.contains("h-[792px]"), "{out}");
    t.send("!pointerup 1 grip client-y=60");
    assert_eq!(t.maps.pulled(), Some(792.0));
    t.send("!pointerdown 2 grip client-y=60 button=0 !pointerup 2 grip client-y=60");
    t.send("!pointerdown 3 grip client-y=400 button=0 !pointerup 3 grip client-y=400");
    assert!(t.maps.is_low());
    // What was found has to be seen.
    t.maps.open("geo:41.15,-8.61");
    assert!(!t.maps.is_low());
}

#[test]
fn a_search_ends_if_the_places_change() {
    let mut t = Test::open();
    t.maps.open("geo:41.15,-8.61");
    t.send("!press 0 side-to");
    t.send("!change 0 stop-0 value=Lisboa entered");
    t.send("!press 1 side-add-stop");
    let out = t.answer(TOWNS);
    assert!(!out.contains("count=2"), "{out}");
}
