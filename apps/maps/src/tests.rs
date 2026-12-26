use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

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
        let maps = Maps::new(out, None, loader, web, || ());
        Self {
            maps,
            take: Box::new(take),
            asked,
            goes_on: true,
        }
    }

    /// With a window, and settings
    fn open() -> Self {
        let mut t = Self::new();
        t.send("+appearance settings:look reduced-motion");
        t.maps.use_defaults();
        t.send("!resize 0 body width=1000 height=680 !resize 1 map width=700 height=600");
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
        self.maps.answer(web::Answer {
            id: question.id,
            result: Ok(data.as_bytes().to_vec()),
        });
        (self.take)()
    }

    fn tile(&mut self, tile: tiles::Tile) -> String {
        let picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        self.maps.learn(News::Tile {
            tile,
            generation: self.maps.generation,
            picture: Some(picture),
        });
        (self.take)()
    }
}

const TOWNS: &str = r#"[
    {"lat":"38.72","lon":"-9.14","name":"Lisboa","display_name":"Lisboa, Portugal"},
    {"lat":"41.15","lon":"-8.61","name":"Porto","display_name":"Porto, Portugal"}
]"#;

#[test]
fn nobody_is_asked_too_early() {
    let mut t = Test::new();
    let out = t.send("!resize 0 map width=700 height=600");
    assert!(t.maps.loader.wanted().is_empty(), "not without settings");
    assert!(out.contains("OpenStreetMap contributors"), "{out}");
    t.send("!change 0 opt-tiles value=\"https://t.example.org/{z}/{x}/{y}\"");
    assert_eq!(t.maps.server, "https://t.example.org/{z}/{x}/{y}");
    assert!(!t.maps.loader.wanted().is_empty());
    let out = t.send("!change 0 opt-tiles-credit value=\"Someone else\"");
    assert!(out.contains("Someone else"), "{out}");
    assert!(t.asked.try_recv().is_err());
}

#[test]
fn moving() {
    let mut t = Test::open();
    let first = t.maps.loader.wanted()[0];
    let out = t.tile(first);
    assert!(out.contains("+view t2_"), "{out}");
    let before = t.maps.mover.camera;
    let out = t.send("!pointerdown 0 map x=100 y=100 button=0");
    assert!(out.contains("handled=true capture=true"), "{out}");
    let out = t.send("!pointermove 0 map x=102 y=100");
    assert!(!out.contains("level"), "it could be a click: {out}");
    let out = t.send("!pointermove 1 map x=150 y=100");
    assert!(out.contains("@view level2"), "{out}");
    assert!(t.maps.mover.camera.x < before.x);
    t.send("!pointerup 0 map x=150 y=100");
    let out = t.send("!pointermove 2 map x=250 y=100");
    assert!(out.contains("handled=false"), "{out}");

    let zoom = t.maps.mover.camera.zoom;
    t.send("!pinch 0 map phase=start x=300 y=300");
    t.send("!pinch 1 map phase=move scale=2 delta=2 x=300 y=300");
    t.send("!pinch 2 map phase=end x=300 y=300");
    assert!((t.maps.mover.camera.zoom - zoom - 1.0).abs() < 1e-9);
    t.send("!pinch 3 map phase=move source=wheel scale=0.5 delta=0.5 x=300 y=300");
    assert!((t.maps.mover.camera.zoom - zoom).abs() < 1e-9);
    t.send("!dblclick 0 map x=1 y=1");
    assert_eq!(t.maps.mover.camera.zoom, zoom + 1.0);
    t.send("!keydown 0 map key=-");
    assert_eq!(t.maps.mover.camera.zoom, zoom);
    let x = t.maps.mover.camera.x;
    t.send("!keydown 1 map key=ArrowRight !scroll 0 map delta-x=80 delta-y=0");
    assert!((t.maps.mover.camera.x - x).abs() < 1e-9);
    t.send("!change 0 preference-wheel value=zoom !scroll 1 map delta-x=0 delta-y=40 x=1 y=1");
    assert_eq!(t.maps.mover.camera.zoom, zoom + 1.0);
}

#[test]
fn frames() {
    let mut t = Test::open();
    t.send("@appearance settings:look ~reduced-motion");
    let zoom = t.maps.mover.camera.zoom;
    let out = t.send("!press 0 do-in");
    let (_, seq) = out.split_once("?frame ").expect(&out);
    let seq = seq.split(' ').next().unwrap().to_owned();
    let out = t.send(&format!(".frame {seq} time=1000000 refresh=16666"));
    assert!(out.contains("?frame "), "{out}");
    let now = t.maps.mover.camera.zoom;
    assert!(now > zoom && now < zoom + 1.0);
    // Nobody can see it.
    let out = t.send(".frame 100 error=unhandled");
    assert!(!out.contains("?frame "), "{out}");
    assert_eq!(t.maps.mover.camera.zoom, zoom + 1.0);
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
    assert!(out.contains("Nothing was found."), "{out}");
    t.send("!change 4 find value=nowhere entered");
    let out = t.answer("<html>");
    assert!(out.contains("makes no sense"), "{out}");
}

#[test]
fn an_old_answer_counts_no_more() {
    let mut t = Test::open();
    t.send("!change 0 find value=a entered");
    let id = t.asked.recv().unwrap().id;
    t.send("!change 1 find value=b entered");
    let result = Ok(TOWNS.as_bytes().to_vec());
    t.maps.answer(web::Answer { id, result });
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
    assert_eq!(t.maps.mover.camera.zoom, 12.0);
    let out = t.send("!keydown 0 body key=d mod-ctrl");
    assert!(out.contains("Remove from favorites"), "{out}");
    t.send("!change 0 fav-name value=\"At “home”\"");
    assert_eq!(t.maps.saved.favorites[0].name, "At “home”");
    let out = t.send("!keydown 1 body key=Escape");
    assert!(out.contains("+view pin-star0"), "{out}");
    assert!(
        out.contains("count=1") && out.contains("At “home”"),
        "{out}"
    );
    // Its pin is in the middle.
    t.send("!pointerdown 0 map x=352 y=298 button=0 !pointerup 0 map x=352 y=298");
    assert!(t.maps.chosen.is_some());
    t.send("!activate 0 menu-favorite");
    assert!(t.maps.saved.favorites.is_empty());
}

#[test]
fn routes() {
    let mut t = Test::open();
    t.maps.open("geo:41.15,-8.61");
    let out = t.send("!press 0 side-to");
    assert!(out.contains("+text-field from"), "{out}");
    assert!(t.asked.try_recv().is_err(), "it doesn't know from where");
    t.send("!change 0 from value=Lisboa entered");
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
    assert!(out.contains("-text-field from"), "{out}");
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
    assert!(out.contains("Finding out where you are…"), "{out}");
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
    let old = t.maps.generation;
    t.send("@appearance settings:look color-scheme=light");
    assert_ne!(t.maps.generation, old, "it needs other pictures");
    let old = t.maps.generation;
    let out = t.send("!activate 0 menu-dark-always");
    assert!(
        out.contains(".set preference-dark-map value=always"),
        "{out}"
    );
    assert_ne!(t.maps.generation, old);
    let old = t.maps.generation;
    t.send("@appearance settings:look color-scheme=dark");
    assert_eq!(t.maps.generation, old);
    let out = t.send("!resize 0 body width=400 height=600");
    assert!(out.contains("flex-col-reverse"), "{out}");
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
