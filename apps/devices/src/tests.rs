use byo_kit::out::test_out;

use super::*;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    events: u64,
}

const DEVICES: &str = "+opener apps:opener
    +link-account devices:account state=ready name=Ana recovery=devices recovery-wait=3
    +linked-device devices:here name=Laptop kind=laptop own this state=online
    +linked-device devices:phone name=Phone kind=phone own state=online services=\"send ring shell\"
    +linked-device devices:bobs name=Tablet kind=tablet person=devices:bob state=online services=screen
    +linked-device devices:mias name=Watch kind=phone person=devices:mia state=online
    +linked-person devices:bob name=Bob state=accepted
    +linked-person devices:mia name=Mia state=accepted";

impl Test {
    fn new(wanted: Option<&str>) -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.start(wanted.map(str::to_owned));
        Self {
            app,
            take: Box::new(take),
            events: 0,
        }
    }

    fn ready() -> Self {
        let mut test = Self::new(None);
        assert!(test.send(DEVICES));
        test
    }

    /// Returns whether the app goes on.
    fn send(&mut self, payload: &str) -> bool {
        self.app.commands(&byo::parser::parse(payload).unwrap())
    }

    fn event(&mut self, kind: &str, rest: &str) -> bool {
        self.events += 1;
        self.send(&format!("!{kind} {} {rest}", self.events))
    }

    #[track_caller]
    fn has(&self, all: &[&str]) -> String {
        let out = (self.take)();
        for one in all {
            assert!(out.contains(one), "no {one} in {out}");
        }
        out
    }

    /// Answer the last request of this kind.
    fn answer(&mut self, out: &str, kind: &str, props: &str) -> bool {
        let start = format!("?{kind} ");
        let (_, rest) = out.rsplit_once(&start).expect("a request");
        let seq = rest.split(' ').next().unwrap();
        self.send(&format!(".{kind} {seq} {props}"))
    }

    fn labels(&self) -> Vec<Option<Place>> {
        (0..20)
            .map(|at| draw::place_at(&self.app.pages, at))
            .collect()
    }

    #[track_caller]
    fn select(&mut self, place: &Place) {
        let at = self.labels().iter().position(|p| p.as_ref() == Some(place));
        let at = at.expect("it is in the sidebar");
        self.event("select", &format!("places selected={at}"));
        assert_eq!(self.app.pages.place(), place);
    }
}

fn device(id: &str) -> Place {
    Place::Device(id.to_owned())
}

#[test]
fn without_an_account() {
    let mut test = Test::new(None);
    test.send("+link-account devices:account state=none");
    let out = test.has(&["Use Your Devices Together", "panes=content", "count=0"]);
    assert!(!out.contains("go-account"), "{out}");
}

#[test]
fn only_devices_are_at_the_side() {
    let mut test = Test::ready();
    let out = test.has(&["My Devices", "Shared with Me", "go-account", "This Device"]);
    assert!(
        out.contains("label=Tablet") && out.contains("detail=Bob"),
        "{out}"
    );
    // One can do nothing with that of Mia, and people are in Settings.
    for wrong in ["label=Watch", "label=Bob", "Nearby", "Family"] {
        assert!(!out.contains(wrong), "{wrong} in {out}");
    }
    let places = [device("phone"), device("bobs")];
    assert!(
        places
            .iter()
            .all(|p| test.labels().contains(&Some(p.clone())))
    );

    // A new device that wants something waits in the list, and opens nothing.
    test.send("+link-invite devices:i1 purpose=device state=asks name=Studio");
    let out = test.has(&["label=Nearby", "badge=1", "label=Studio"]);
    assert!(!out.contains("dp-sheet"), "{out}");
    test.select(&Place::Invite("i1".into()));
    test.has(&["wants to be added to your devices"]);
    // Someone who wants to connect is not a device.
    test.send("+link-invite devices:i2 purpose=person state=asks name=Omar");
    assert!(!test.labels().contains(&Some(Place::Invite("i2".into()))));

    test.send("@linked-device devices:phone unconfirmed joined=password");
    test.has(&["Not confirmed"]);
}

#[test]
fn choosing_and_going_back() {
    let mut test = Test::ready();
    test.event("resize", "body width=400 height=700");
    test.has(&["showing=sidebar"]);
    test.select(&device("phone"));
    test.has(&["title=Phone", "showing=content"]);
    test.event("press", "dp-go-allowed");
    test.has(&["title=Permissions"]);
    test.event("back", "nav");
    assert_eq!(*test.app.pages.place(), device("phone"));
    test.event("back", "nav");
    test.has(&["showing=sidebar"]);
}

#[test]
fn menus_say_the_same_as_the_pages() {
    let items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
    let all: Vec<_> = items.filter(|i| i.0 != "-").collect();
    assert!(all.len() <= 17, "{}", all.len());
    for action in &byo_devices_pages::ACTIONS {
        let item = all.iter().find(|i| i.0 == action.name);
        assert_eq!(item.map(|i| i.1), Some(action.label));
    }
    let mut test = Test::ready();
    test.select(&device("phone"));
    let out = test.has(&["menu-terminal", "menu-lost"]);
    assert!(!out.contains("Pause All"), "{out}");
    test.event("press", "menu-terminal");
    test.has(&["?launch", "apps:byo-terminal", "url=byo-device:phone"]);
}

#[test]
fn people_are_in_settings() {
    let mut test = Test::ready();
    test.event("press", "go-account");
    let out = test.has(&["?open", "url=byo-settings:account"]);
    // The window stays.
    assert!(test.answer(&out, "open", ""));
    test.event("press", "do-add-device");
    test.has(&["Add Device", "purpose=device way=code"]);
}

#[test]
fn old_addresses() {
    // Nobody sees a window of ours if Settings has the page.
    let mut test = Test::new(Some("byo-devices:bob"));
    assert!(test.send(DEVICES));
    let out = test.has(&["?open", "byo-settings:people?id=person%3Abob"]);
    assert!(!out.contains("+app-window"), "{out}");
    assert!(!test.answer(&out, "open", ""), "it has nothing left to do");

    let mut test = Test::new(Some("--get-help"));
    assert!(test.send(DEVICES));
    let out = test.has(&["?open", "url=byo-settings:management"]);
    assert!(!out.contains("+app-window"), "{out}");
    // Why that has failed is there until someone has read it.
    assert!(test.answer(&out, "open", "error=unhandled"));
    test.has(&["Can’t open this"]);
    assert!(!test.event("press", "dp-ask button=ok"));

    // What others want is there at once, with an account or without one.
    let mut test = Test::new(Some("--add-person"));
    test.send(DEVICES);
    test.has(&["+app-window w", "Add Person", "+app-window dp-sheet"]);
    let mut test = Test::new(Some("--add-person"));
    test.send("+link-account devices:account state=none");
    test.has(&["+app-window w", "+app-window dp-sheet"]);
    // The window has only come for that.
    assert!(!test.event("close", "dp-sheet"));
    test.has(&["-app-window dp-sheet", "-app-window w"]);

    let mut test = Test::new(Some("byo-devices:phone"));
    test.send(DEVICES);
    test.has(&["+app-window", "title=Phone"]);
    let mut test = Test::new(Some("byo-devices:"));
    test.send(DEVICES);
    test.has(&["+app-window", "title=Laptop"]);
}

#[test]
fn without_the_service() {
    let mut test = Test::new(Some("byo-devices:phone"));
    assert!(test.app.tick());
    let out = test.has(&["#observe"]);
    assert!(!out.contains("+app-window"), "{out}");
    test.app.wanted.as_mut().unwrap().1 = Instant::now();
    test.app.tick();
    test.has(&[
        "+app-window",
        "The service for connected devices isn’t running",
    ]);
}

#[test]
fn closing() {
    let mut test = Test::ready();
    test.event("press", "do-add-device");
    assert!(!test.event("close", "w"));
    test.has(&["-app-window w", "-app-window dp-sheet"]);
}

#[test]
fn others_cannot_begin_anything_else() {
    let mut test = Test::ready();
    test.event("action", "main name=remove");
    let out = test.has(&[]);
    assert!(!out.contains("+alert"), "{out}");
}
