use byo::parser::parse;
use byo::protocol::Command;

use super::*;

struct Test<F> {
    launcher: Launcher,
    take: F,
    now: Instant,
}

const APPS: &str = "
    +application apps:mail name=Mail categories=Office badge=3
    +application apps:web name=Web categories=Network
    +application apps:game name=Game app-id=game categories=Game
    +application apps:game2 name=\"Second Game\" app-id=game2 categories=Game
    +application apps:tool name=Tool app-id=tool categories=System
    +application apps:byo-show-desktop name=\"Show Desktop\"";

/// A phone with two apps in the dock
fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let mut test = Test {
        launcher: Launcher::new(out, None),
        take,
        now: Instant::now(),
    };
    test.send(APPS);
    test.send("!change 0 dock-apps value=\"mail\\nweb\"");
    test.send("+reserve panel:space top=44 safe");
    test.send("+appearance s:look device=phone");
    test.send("!resize 0 home width=390 height=844");
    test
}

#[test]
fn a_phone_on_its_side() {
    let mut test = start();
    test.send("@reserve panel:space top=28 left=44");
    let out = test.send("!resize 1 home width=844 height=390");
    // The dock is at the right, and the first icon next to the camera.
    assert!(
        out.contains("@layer home-tray") && out.contains("start=748.0"),
        "{out}"
    );
    assert!(out.contains("start=56.0 top=36.0"), "{out}");
    assert!(
        out.contains("@view home-dots class=\"absolute start-[56px]"),
        "{out}"
    );
    let out = test.send("@reserve panel:space top=44 ~left !resize 2 home width=390 height=844");
    assert!(out.contains("start=12.0 top=52.0"), "{out}");
    assert!(
        out.contains("@view home-dots class=\"absolute left-0"),
        "{out}"
    );
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.launcher.update(parse(payload).unwrap());
        self.launcher.draw();
        (self.take)()
    }

    /// What a finger does some time after the last thing
    fn finger(&mut self, kind: &str, (x, y): (f64, f64), after: u64) -> String {
        self.wait(after);
        let event = format!("!{kind} 0 home client-x={x} client-y={y} button=0 seat=c:s");
        for command in parse(&event).unwrap() {
            if let Command::Event { kind, props, .. } = command {
                let kind = kind.as_str().to_owned();
                self.launcher.home_event(&kind, "home", &props, self.now);
            }
        }
        self.launcher.draw();
        (self.take)()
    }

    /// What a touchpad or a wheel does. `more` is what the event says besides where the pointer is.
    fn scroll(&mut self, more: &str, after: u64) -> String {
        self.wait(after);
        let event = format!("!scroll 0 home client-x=200 client-y=400 seat=c:s {more}");
        for command in parse(&event).unwrap() {
            if let Command::Event { props, .. } = command {
                let handled = self.launcher.home_event("scroll", "home", &props, self.now);
                assert_eq!(handled, Some(true));
            }
        }
        self.launcher.draw();
        (self.take)()
    }

    /// Time goes by. What happened then is part of what comes next.
    fn wait(&mut self, ms: u64) {
        let until = self.now + Duration::from_millis(ms);
        while let Some(next) = self.launcher.home.next().filter(|at| *at <= until) {
            self.launcher.tick_home(next);
        }
        self.now = until;
        self.launcher.draw();
    }

    fn after(&mut self, ms: u64) -> String {
        self.wait(ms);
        (self.take)()
    }

    fn pages(&self) -> String {
        pages::write(&self.launcher.home_pages()).replace('\n', " | ")
    }

    fn id(&mut self, app: &str) -> usize {
        self.launcher.number(app)
    }

    /// The middle of an icon
    fn icon(&self, app: &str) -> (f64, f64) {
        let at = middle(self.launcher.home_icon(app).unwrap());
        (at.x, at.y)
    }

    /// Hold an app, and move it somewhere bit by bit.
    fn carry(&mut self, app: &str, to: (f64, f64)) {
        let from = self.icon(app);
        self.finger("pointerdown", from, 0);
        self.finger("pointermove", (from.0 + 12.0, from.1), 600);
        self.finger("pointermove", to, 50);
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn a_phone_has_a_home_screen_instead_of_the_dock() {
    let mut t = start();
    assert_eq!(t.launcher.home_dock(), ["mail", "web"]);
    // What one seldom needs is on the last page, and what is for windows next to each other isn't there.
    assert_eq!(t.pages(), "game game2 | tool");
    let out = t.send("+appearance s:look");
    has(&out, "-view home");
    has(&out, "+view bar ");
    has(&out, "+reserve space ");
    let game = t.id("game");
    has(&out, &format!("-dock-place home-place-{game}"));

    let out = t.send("+appearance s:look device=phone");
    for gone in ["-view bar", "-reserve space"] {
        has(&out, gone);
    }
    has(&out, "+view home order=-800 ");
    has(&out, &format!("+view home-app-{game} "));
    let mail = t.id("mail");
    has(&out, &format!("+view home-dock-{mail}-badge "));
    // Those of the dock are gone.
    assert!(!out.contains("+view slot-"), "{out}");
    let out = t.send("!activate 0 key seat=c:s");
    assert!(!out.contains("+view screen"), "{out}");
    t.send("+window-manager windows:manager");
    let out = t.send("!activate 1 key seat=c:s");
    has(&out, ".go-home windows:manager seat=c:s");
}

#[test]
fn a_tap_opens_an_app_from_its_icon() {
    let mut t = start();
    let at = t.icon("game");
    let out = t.finger("pointerdown", at, 0);
    has(&out, "scale-[0.93]");
    let out = t.finger("pointerup", at, 80);
    has(&out, "?launch 0 apps:game");
    has(&out, "from=\"27.8 58.0 60.0 60.0\"");

    // Once it has a window, there is only that, and its place is known.
    let out = t.send("+window-info w:1 window=x:1 app-id=game order=1 active");
    let number = t.id("w:1");
    has(
        &out,
        &format!("+dock-place spot-{number} window=x:1 x=27.8 y=58.0 "),
    );
    t.finger("pointerdown", at, 80);
    let out = t.finger("pointerup", at, 80);
    has(&out, ".activate x:1 seat=c:s");
    assert!(!out.contains("?launch"), "{out}");
}

#[test]
fn icons_that_nobody_sees_have_no_place() {
    let mut t = start();
    let (game, tool) = (t.id("game"), t.id("tool"));
    let out = t.send("+window-info w:1 window=x:1 app-id=tool order=1");
    assert!(!out.contains("window=x:1"), "{out}");
    t.finger("pointerdown", (300.0, 500.0), 0);
    t.finger("pointermove", (100.0, 500.0), 60);
    let out = t.finger("pointerup", (100.0, 500.0), 10);
    has(&out, &format!("-dock-place home-place-{game}"));
    has(
        &out,
        &format!("+dock-place home-place-{tool} app=apps:tool "),
    );
    has(&out, "window=x:1");
}

#[test]
fn pages_follow_the_finger() {
    let mut t = start();
    t.finger("pointerdown", (300.0, 500.0), 0);
    let out = t.finger("pointermove", (250.0, 502.0), 16);
    has(
        &out,
        "@view home-pages translate-start=-50.0 transition=none",
    );
    // Not far, but fast
    let out = t.finger("pointerup", (240.0, 502.0), 16);
    has(&out, "translate-start=-390.0");
    has(&out, "velocity(-");
    assert_eq!(t.launcher.home.page, 1);

    // It is caught while it still moves, and goes on from there.
    t.finger("pointerdown", (200.0, 500.0), 40);
    let shift = t.launcher.home.press.as_ref().unwrap().shift;
    assert!(shift > MOVES && shift < 390.0, "{shift}");
    t.finger("pointerup", (200.0, 500.0), 200);

    // There is nothing after the last page.
    t.launcher.turn_to(1);
    t.launcher.home.slide = None;
    t.finger("pointerdown", (300.0, 500.0), 900);
    t.finger("pointermove", (100.0, 500.0), 50);
    assert!(t.launcher.home.dragged(2) > -120.0);
    t.finger("pointerup", (100.0, 500.0), 200);
    assert_eq!(t.launcher.home.page, 1);
}

#[test]
fn a_touchpad_moves_pages_as_a_finger_does() {
    let mut t = start();
    t.scroll("phase=move", 0);
    let out = t.scroll("delta-x=-50 delta-y=2 phase=move", 16);
    has(
        &out,
        "@view home-pages translate-start=-50.0 transition=none",
    );
    t.scroll("delta-x=-10 phase=move", 16);
    // Not far, but fast
    let out = t.scroll("phase=end", 8);
    has(&out, "translate-start=-390.0");
    has(&out, "velocity(-");
    // Our spring does that already.
    let out = t.scroll("delta-x=-300 phase=momentum", 8);
    assert!(!out.contains("home-pages"), "{out}");
    assert_eq!(t.launcher.home.page, 1);

    // Fingers that only rest catch it, and open nothing.
    t.scroll("phase=move", 40);
    let shift = t.launcher.home.press.as_ref().unwrap().shift;
    assert!(shift > MOVES && shift < 390.0, "{shift}");
    let out = t.scroll("phase=end", 300);
    assert!(!out.contains("?launch"), "{out}");
    assert!(t.launcher.home.press.is_none());

    // One on the screen counts more.
    t.scroll("delta-x=60 phase=move", 900);
    t.finger("pointerdown", (300.0, 500.0), 10);
    t.scroll("phase=end", 10);
    assert!(
        t.launcher
            .home
            .press
            .as_ref()
            .is_some_and(|p| !p.is_touchpad)
    );
    t.finger("pointerup", (300.0, 500.0), 700);

    t.scroll("delta-y=90 phase=move", 900);
    let out = t.scroll("phase=end", 200);
    has(&out, "+view screen order=-790 ");
}

#[test]
fn a_wheel_goes_from_page_to_page() {
    let mut t = start();
    let out = t.scroll("delta-y=-20", 0);
    has(&out, "translate-start=-390.0");
    assert_eq!(t.launcher.home.page, 1);
    // There is no other one.
    t.scroll("delta-y=-20", 900);
    assert_eq!(t.launcher.home.page, 1);
    t.scroll("delta-y=20", 900);
    assert_eq!(t.launcher.home.page, 0);
    // It is for the pages, not for the search.
    let out = t.scroll("delta-y=20", 900);
    assert!(!out.contains("+view screen"), "{out}");
}

#[test]
fn pulling_down_searches() {
    let mut t = start();
    t.finger("pointerdown", (200.0, 300.0), 0);
    let out = t.finger("pointermove", (200.0, 340.0), 100);
    has(&out, "@view home-all translate-y=");
    let out = t.finger("pointerup", (200.0, 320.0), 200);
    assert!(!out.contains("+view screen"), "{out}");
    t.finger("pointerdown", (200.0, 300.0), 0);
    let out = t.finger("pointerup", (202.0, 420.0), 60);
    has(&out, "+view screen order=-790 ");
    has(&out, "+text-field query ");
    has(&out, ".focus query seat=c:s");
    let out = t.send("!input 0 query value=sec seat=c:s");
    has(&out, "+text result-0-name content=\"Second Game\"");
    let out = t.send("!keydown 0 screen key=Enter seat=c:s");
    has(&out, "?launch 0 apps:game2");
    has(&out, "-view screen");

    t.launcher.open(true, None);
    let out = t.send("!press 0 search-cancel seat=c:s");
    has(&out, "-view screen");
    // The keyboard is next to what was found, not in front of it.
    t.launcher.open(true, None);
    let out = t.send("+reserve keys:space bottom=280");
    has(&out, "pb-[280px]");
}

#[test]
fn holding_opens_the_menu() {
    let mut t = start();
    let at = t.icon("game");
    let game = t.id("game");
    t.finger("pointerdown", at, 0);
    let out = t.after(510);
    has(&out, &format!("+popup menu at=home-app-{game} "));
    has(&out, "label=\"Add to Dock\"");
    assert!(!out.contains("Keep in Dock"), "{out}");
    // Letting go leaves it open, and is no tap.
    let out = t.finger("pointerup", at, 100);
    assert!(!out.contains("?launch") && !out.contains("-popup"), "{out}");
    let out = t.send("!activate 0 menu-1 seat=c:s");
    has(&out, ".set dock-apps value=\"mail\\nweb\\ngame\"");
    has(&out, ".set set-home-dock value=3 type=number");
    assert_eq!(t.launcher.home_dock(), ["mail", "web", "game"]);
    assert_eq!(t.pages(), "game2 | tool");

    // On a computer, it stays where it is.
    t.launcher.put_into_home_dock("mail", false);
    assert_eq!(t.launcher.home_dock(), ["web", "game"]);
    let kept = t.launcher.kept.clone().unwrap();
    assert_eq!(kept, ["web", "game", "mail"]);
}

#[test]
fn icons_make_space_for_the_one_that_moves() {
    let mut t = start();
    let second = t.icon("game2");
    // Next to it, but not on it
    t.carry("game", (second.0 + 40.0, second.1));
    let out = t.after(20);
    assert!(!out.contains("start="), "{out}");
    let game2 = t.id("game2");
    let out = t.after(200);
    has(&out, &format!("+view home-app-{game2} "));
    let out = t.finger("pointerup", (second.0 + 40.0, second.1), 10);
    has(
        &out,
        ".set set-home-pages value=\"game2 game\\ntool\" type=list",
    );
    has(&out, "+view home-carried ");
    let game = t.id("game");
    assert!(!out.contains(&format!("+view home-app-{game} ")), "{out}");
    let out = t.after(LANDS.into());
    has(&out, "-view home-carried");
    has(&out, &format!("+view home-app-{game} "));
}

#[test]
fn an_app_goes_to_the_dock_and_to_other_pages() {
    let mut t = start();
    let web = t.icon("web");
    t.carry("game", (web.0 + 70.0, web.1));
    t.finger("pointerup", (web.0 + 70.0, web.1), 300);
    assert_eq!(t.launcher.home_dock(), ["mail", "web", "game"]);
    assert_eq!(t.pages(), "game2 | tool");

    // Out of the dock, to the next page, and to a new one after that
    t.carry("game", (385.0, 300.0));
    t.wait(700);
    assert_eq!(t.launcher.home.page, 1);
    t.wait(700);
    assert_eq!(t.launcher.home.page, 2);
    t.wait(5000);
    assert_eq!(t.launcher.home.page, 2);
    t.finger("pointerup", (300.0, 300.0), 10);
    assert_eq!(t.launcher.home_dock(), ["mail", "web"]);
    assert_eq!(t.pages(), "game2 | tool | game");
}

#[test]
fn folders() {
    let mut t = start();
    let second = t.icon("game2");
    t.carry("game", second);
    let out = t.after(400);
    has(&out, "scale-[1.15]");
    t.finger("pointerup", second, 10);
    // It is named after what both are.
    assert_eq!(t.pages(), "Games:game2,game | tool");
    t.wait(500);

    let at = t.icon("game");
    t.finger("pointerdown", at, 0);
    let out = t.finger("pointerup", at, 50);
    has(&out, "+text-field home-folder-name value=Games ");
    let game = t.id("game");
    has(&out, &format!("+view home-in-{game} "));
    let out = t.send("!change 0 home-folder-name value=\"Fun, and games\"");
    has(
        &out,
        ".set set-home-pages value=\"Fun%2C%20and%20games:game2,game\\ntool\"",
    );

    // Taken out of it again, so there is nothing left that needs a folder.
    let to = (300.0, 500.0);
    t.carry("game", to);
    assert!(t.launcher.home.folder.is_none());
    t.finger("pointerup", to, 300);
    assert_eq!(t.pages(), "game2 game | tool");
}

#[test]
fn what_someone_has_chosen() {
    let mut t = start();
    t.send("!change 0 set-home-pages value=\"tool\\nX:game,gone,game2\" type=list");
    assert_eq!(t.pages(), "tool | X:game,game2");
    // What isn't there now is still known.
    t.launcher.do_with_folder("game", FolderDoes::Ungroup);
    assert_eq!(t.pages(), "tool | game game2");
    t.send("+application apps:gone name=Gone");
    assert_eq!(t.pages(), "tool | game game2 gone");
    t.send("!change 1 set-home-dock value=1");
    assert_eq!(t.launcher.home_dock(), ["mail"]);
    assert_eq!(t.pages(), "tool | game game2 gone web");
}

#[test]
fn something_else_takes_the_finger() {
    let mut t = start();
    t.carry("game", (300.0, 500.0));
    t.finger("lostpointercapture", (0.0, 0.0), 300);
    assert_eq!(t.pages(), "game game2 | tool");
    assert!(t.launcher.home.carried.is_none() && t.launcher.home.press.is_none());
}

#[test]
fn a_controller_goes_through_the_icons() {
    let mut t = start();
    let (game, tool, mail) = (t.id("game"), t.id("tool"), t.id("mail"));
    assert_eq!(t.launcher.home.page, 0);
    t.send(&format!("!focus 0 home-app-{tool}-seen"));
    assert_eq!(t.launcher.home.page, 1);
    t.send(&format!("!focus 1 home-app-{game}-seen"));
    assert_eq!(t.launcher.home.page, 0);
    let out = t.send(&format!("!click 0 home-app-{game}-seen seat=c:s"));
    has(&out, "?launch 0 apps:game");
    let out = t.send(&format!("!keydown 0 home-dock-{mail}-seen key=ContextMenu"));
    has(&out, "+popup menu at=home-dock-");
    // Nobody is there any more once something else is on top.
    let out = t.send(&format!("!keydown 1 home-dock-{mail}-seen key=Escape"));
    has(&out, "!ack keydown 1 handled=false");
}
