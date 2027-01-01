use byo::parser::parse;

use super::*;

struct Test<F> {
    launcher: Launcher,
    take: F,
}

const APPS: &str = "
    +application apps:a name=Alpha app-id=org.x.Alpha icon=$img(apps:1) categories=\"Network WebBrowser\"
    +application apps:b name=Beta app-id=beta comment=\"Like alpha\"
    +application apps:h name=Hidden app-id=h hidden
    +application apps:f name=Files app-id=f categories=FileManager";

fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let mut test = Test {
        launcher: Launcher::new(out, None),
        take,
    };
    test.send(APPS);
    test
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.launcher.update(parse(payload).unwrap());
        self.launcher.draw();
        (self.take)()
    }

    fn dock(&mut self) -> String {
        let name = |i: &Item| format!("{}{}", i.app, i.windows.len());
        let items = self.launcher.items();
        items.iter().map(name).collect::<Vec<_>>().join(" ")
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn the_dock_has_what_is_kept_and_what_runs() {
    let mut t = start();
    // One of each kind to begin with
    assert_eq!(t.dock(), "f0 a0");
    t.send("+window-info w:1 window=x:1 app-id=alpha order=1");
    t.send("+window-info w:2 window=x:2 app-id=BETA order=3 active");
    t.send("+window-info w:3 window=x:3 app-id=unknown title=U order=2");
    t.send("+window-info w:4 window=x:4 app-id=beta order=4 parent=x:2");
    t.send("+window-info w:5 window=panel:force title=Quit order=5 unlisted");
    assert_eq!(t.dock(), "f0 a1 b1 unknown1");
    let out = t.send("-window-info w:2 -window-info w:4");
    has(&out, "-view slot-app-");
    assert_eq!(t.dock(), "f0 a1 unknown1");
    t.launcher.keep("b", true);
    t.launcher.keep("f", false);
    assert_eq!(t.dock(), "a1 b0 unknown1");
}

#[test]
fn clicks_in_the_dock() {
    let mut t = start();
    let a = t.launcher.number("a");
    let click = format!("!click 0 app-{a} button=0 seat=c:s");
    has(&t.send(&click), "?launch 0 apps:a seat=c:s");
    // The window comes out of the icon.
    let place = "x=4 y=5 client-x=104 client-y=705 width=48 height=48";
    has(
        &t.send(&format!("{click} {place}")),
        "?launch 1 apps:a from=\"100.0 700.0 48.0 48.0\" seat=c:s",
    );
    // Only once, until it is there
    has(&t.send("@application apps:a starting"), "opacity-40");
    assert!(!t.send(&click).contains("?launch"));
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 active");
    has(
        &t.send("@application apps:a ~starting running"),
        "bg-accent",
    );
    // One uses it already, so it stays as it is.
    let is_quiet = |out: String| !out.contains(".minimize") && !out.contains(".activate");
    assert!(is_quiet(t.send(&click)));
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 minimized");
    has(&t.send(&click), ".activate x:1");
    t.send("+window-info w:2 window=x:2 app-id=org.x.alpha order=4 active space=1");
    assert!(is_quiet(t.send(&click)));
    // All of its windows come to the front, if another one is between them. The active one stays in front.
    t.send("+window-info w:3 window=x:3 app-id=org.x.alpha order=2 space=1");
    assert!(is_quiet(t.send(&click)));
    t.send("+window-info w:4 window=x:4 app-id=beta order=3 space=1");
    // Not one that is in another space
    t.send("+window-info w:5 window=x:5 app-id=org.x.alpha order=1 space=2");
    let out = t.send(&click);
    let at = |id: &str| out.find(&format!(".activate {id} seat=c:s"));
    assert!(at("x:3").is_some() && at("x:3") < at("x:2"), "{out}");
    assert!(at("x:1").is_none() && at("x:5").is_none(), "{out}");
    let middle = format!("!auxclick 0 app-{a} button=1");
    has(&t.send(&middle), "?launch 2 apps:a new");
}

#[test]
fn how_far_apps_are() {
    let mut t = start();
    t.send("@application apps:b running");
    has(&t.send("+task x:1 app-id=b done=1 total=4"), "width=25%");
    t.send("+task x:2 app-id=b progress=10");
    has(&t.send("@task x:2 progress=12"), "width=12%");
    let out = t.send("-task x:1 -task x:2");
    assert!(!out.contains("+view app-2-far"), "{out}");
}

#[test]
fn numbers_at_icons() {
    let mut t = start();
    let out = t.send("@application apps:b running badge=3");
    let b = t.launcher.number("b");
    has(&out, &format!("+view app-{b}-badge "));
    has(&out, "content=3");
    has(&t.send("@application apps:b badge=250"), "99+");
    // It doesn't say how many.
    let out = t.send("@application apps:b badge");
    has(&out, &format!("+view app-{b}-badge "));
    assert!(!out.contains(&format!("+text app-{b}-badge-text")), "{out}");
    for gone in ["@application apps:b badge=0", "@application apps:b ~badge"] {
        assert!(
            !t.send(gone).contains(&format!("+view app-{b}-badge")),
            "{gone}"
        );
    }
    t.send("+window-info w:1 window=x:1 app-id=beta order=1 title=One");
    t.send("!change 0 dock-style value=taskbar");
    let out = t.send("@application apps:b badge=7");
    has(&out, "-badge ");
    has(&out, "content=7");
}

#[test]
fn apps_without_windows() {
    let mut t = start();
    // It runs, which can be seen, and can be ended.
    let out = t.send("@application apps:b running @application apps:h running");
    assert_eq!(t.dock(), "f0 a0 b0");
    has(&out, "bg-fg-muted");
    let b = t.launcher.number("b");
    let out = t.send(&format!("!pointerdown 0 app-{b} button=2"));
    has(&out, "+menu-item menu-0 label=Open");
    has(&out, "+menu-item menu-2 label=Quit");
    has(&t.send("!activate 0 menu-2"), "?quit 0 apps:b");
    t.send("@application apps:b ~running");
    assert_eq!(t.dock(), "f0 a0");
}

#[test]
fn windows_without_an_app() {
    let mut t = start();
    t.send("+opener apps:opener");
    let out = t.send(
        "+window-info w:1 window=x:1 app-id=gal order=1 icon=$img(w:3)
         +window-info w:2 window=x:2 app-id=gal order=2",
    );
    has(&out, "background-image=$img(w:3)");
    let gal = t.launcher.number("gal");
    let out = t.send(&format!("!pointerdown 0 app-{gal} button=2"));
    has(&out, "+menu-item menu-2 label=Quit");
    let out = t.send("!activate 0 menu-2");
    has(&out, "?quit 0 apps:opener window=x:1");
    has(&out, "?quit 1 apps:opener window=x:2");
}

#[test]
fn searching() {
    let mut t = start();
    let out = t.send("!activate 0 key seat=c:s");
    has(&out, "+text-field query");
    has(&out, "count=3");
    has(
        &t.send("!range 0 grid first=0 last=2"),
        "+list-item cell-f index=2",
    );
    let out = t.send("!input 0 query value=al");
    has(&out, "result-0");
    has(&out, "+text result-1-name content=Beta");
    assert!(!out.contains("result-2"));
    t.send("!keydown 0 screen key=ArrowDown");
    assert_eq!(t.launcher.current, 1);
    let out = t.send("!keydown 1 screen key=Enter seat=c:s");
    has(&out, "?launch 0 apps:b seat=c:s");
    has(&out, "-view screen");
    // What is used often comes first.
    t.launcher.counts.insert("b".into(), 1000);
    t.send("+window-info w:1 window=x:1 title=\"About alphabets\" !activate 1 key");
    t.send("!input 1 query value=alph");
    let names = [Found::App("apps:b".into()), Found::App("apps:a".into())];
    let found = t.launcher.found();
    assert_eq!(found.len(), 3);
    assert!(names.iter().all(|n| found.contains(n)));
    has(
        &t.send("!keydown 2 screen key=Escape"),
        "!ack keydown 2 handled=true",
    );
    assert!(!t.launcher.is_open);
}

#[test]
fn menus_of_apps() {
    let mut t = start();
    t.send("@application apps:a { +action apps:a_new name=new label=\"New note\" }");
    let a = t.launcher.number("a");
    let press = format!("!pointerdown 0 app-{a} button=2 seat=c:s");
    let out = t.send(&press);
    has(&out, &format!("+popup menu at=app-{a} seat=c:s"));
    has(&out, "+menu-item menu-1 label=\"New note\"");
    has(&out, "+menu-item menu-2 label=\"Keep in Dock\" checked");
    has(
        &t.send("!activate 0 menu-1 seat=c:s"),
        "?launch 0 apps:a action=new",
    );
    t.send("!activate 1 menu-2");
    assert_eq!(t.launcher.kept.clone().unwrap(), ["f"]);
    has(&t.send("!close 0 menu"), "-popup menu");
    t.send("+window-info w:1 window=x:1 title=T app-id=org.x.alpha order=1");
    has(&t.send(&press), "+menu-item menu-0 label=T");
    has(&t.send("!activate 2 menu-4"), "?quit 0 apps:a");
    // Ours say themselves if they can have another window.
    t.send("@application apps:a native");
    let out = t.send(&press);
    assert!(!out.contains("New Window"), "{out}");
    has(&out, "+menu-item menu-1 label=\"New note\"");
    let out = t.send("!pointerdown 1 pick-b button=2 client-x=5 client-y=6");
    has(&out, "+popup menu x=5 y=6");
}

#[test]
fn kinds_of_apps_and_power() {
    let mut t = start();
    t.launcher.counts.insert("b".into(), 3);
    let out = t.send("!activate 0 key seat=c:s");
    has(&out, "+view often-b");
    has(&out, "+view kind-1");
    // Nobody has a game.
    assert!(!out.contains("+view kind-6"));
    has(&t.send("!click 0 kind-1"), "@grid-view grid count=1");
    has(
        &t.send("!click 0 often-b seat=c:s"),
        "?launch 0 apps:b seat=c:s",
    );
    assert!(!t.launcher.is_open);

    // Only if someone has a menu for it
    t.send("+system-menu panel:system menu=system-items !activate 0 key");
    has(
        &t.send("!click 0 foot-power seat=c:s"),
        "+popup menu menu=panel:system-items at=foot-power seat=c:s",
    );
    t.send("!close 0 menu reason=dismissed");
    assert!(t.launcher.is_open);
    t.send("!click 1 foot-power seat=c:s");
    has(&t.send("!close 1 menu reason=done"), "-view screen");
    t.send("!activate 1 key");
    has(
        &t.send("!click 0 foot-settings seat=c:s"),
        ".choose panel:system name=settings seat=c:s",
    );
}

#[test]
fn folders_in_the_dock() {
    let mut t = start();
    let folder = std::env::temp_dir().join("byo-launcher-stack");
    std::fs::create_dir_all(&folder).unwrap();
    t.launcher.stacks = vec!["/x/Downloads".into(), folders::trash_files()];
    t.send("+opener apps:opener !resize 0 bar width=1000 height=100");
    let out = t.send("!click 0 stack-0 client-x=980 button=0");
    has(&out, "+file-view stack-view path=\"/x/Downloads\"");
    has(&out, "start-[532px]");
    assert!(!t.send("!pointerdown 0 stack-panel").contains("-view stack"));
    let out = t.send("!open 0 stack-view path=/x/Downloads/a.png from=\"1 2 3 4\"");
    has(
        &out,
        "?open 0 apps:opener paths=\"/x/Downloads/a.png\" from=\"1 2 3 4\"",
    );
    has(&out, "-view stack");

    // A folder that is dropped on the dock stays there.
    let over = "drag=files:d1 types=\"text/uri-list,text/plain\" seat=c:s";
    has(
        &t.send(&format!("!dragover 0 glass {over}")),
        "handled=true",
    );
    has(
        &t.send(&format!("!drop 0 glass {over}")),
        "?paste 0 files:d1 type=text/uri-list",
    );
    let list = byo_kit::uri::of_paths(&[&folder]);
    let out = t.send(&format!(".paste 0 text=\"{}\"", list.trim()));
    has(&out, ".dropped files:d1 action=copy");
    has(&out, "content=byo-launcher-stack");
    assert_eq!(t.launcher.stacks.len(), 3);
    t.send("!pointerdown 0 stack-1 button=2");
    t.send("!activate 0 menu-1");
    assert_eq!(t.launcher.stacks.len(), 2);

    // Files are opened by the app that they are dropped on, if it can.
    let a = t.launcher.number("a");
    let to = format!("app-{a} {over}");
    has(&t.send(&format!("!dragover 1 {to}")), "handled=false");
    t.send("@application apps:a types=image/png");
    has(&t.send(&format!("!dragover 2 {to}")), "handled=true");
    t.send(&format!("!drop 1 {to}"));
    let out = t.send(".paste 1 text=file:///x/a.png");
    has(&out, "?launch 0 apps:a paths=\"/x/a.png\" seat=c:s");
    std::fs::remove_dir(&folder).unwrap();
}

#[test]
fn searching_for_files() {
    let mut t = start();
    t.send("+search search:files +opener apps:opener !activate 0 key");
    assert!(!t.send("!input 0 query value=a").contains("?search"));
    has(
        &t.send("!input 1 query value=al"),
        "?search 0 search:files text=al limit=8 for=launcher",
    );
    t.send("!input 2 query value=alp");
    // The answer to what isn't asked for any more
    assert!(!t.send(".search 0 paths=\"/x/old\"").contains("old"));
    let out = t.send(".search 1 paths=\"/x/alps.png\\n/x/b.txt\" snippets=\"\\nin the alps\"");
    has(&out, "content=alps.png");
    has(&out, "content=\"/x: in the alps\"");
    // Apps come first.
    assert_eq!(t.launcher.found().len(), 4);
    // The window comes out of its icon, which is gone once this is closed.
    let out = t.send("!click 0 result-3 seat=c:s");
    has(&out, "?measure 0 result-3-icon");
    assert!(t.launcher.is_open && !out.contains("?open"), "{out}");
    has(
        &t.send(".measure 0 x=5 y=6 width=36 height=36"),
        "?open 0 apps:opener paths=\"/x/b.txt\" seat=c:s from=\"5.0 6.0 36.0 36.0\"",
    );
}

#[test]
fn searching_for_everything() {
    let mut t = start();
    t.send(
        "+search search:files +search-all search:everything +opener apps:opener !activate 0 key",
    );
    has(
        &t.send("!input 0 query value=al"),
        "?search 0 search:everything text=al limit=40 for=launcher",
    );
    let out = t.send(
        r#".search 0 more=7 results='{"kind":"text","title":"b.txt","path":"/x/b.txt"}\n{"kind":"mail","title":"Alps","detail":"Ana","uri":"a:mail/1","app":"a"}'"#,
    );
    has(&out, "content=b.txt");
    has(&out, "content=Alps");
    has(&out, "content=Mail");
    has(&out, "?more 0 search:everything token=7");
    let out = t.send(
        r#".more 0 results='{"kind":"text","title":"c","place":"remote://l/c","label":"Laptop"}'"#,
    );
    has(&out, "content=\"Other Devices\"");
    let at = t.launcher.found().len() - 2;
    let out = t.send(&format!("!click 0 result-{at} seat=c:s"));
    has(&out, ".used search:everything uri=a:mail/1 text=al");
    has(&out, "?launch 0 apps:a url=a:mail/1");
}

#[test]
fn minimized_windows_in_the_dock() {
    let mut t = start();
    let out = t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 title=One");
    // Windows know where their app is, before they need it.
    has(&out, "+dock-place spot-");
    has(&out, "window=x:1");
    assert!(!out.contains("shows"), "{out}");
    let number = t.launcher.number("w:1");
    let out = t.send("@window-info w:1 minimized");
    has(&out, &format!("+view mini-{number} "));
    has(&out, &format!("+view cover-{number} "));
    has(&out, "width=68 height=44 shows");
    let out = t.send(&format!("!click 0 cover-{number} seat=c:s"));
    has(&out, ".activate x:1 seat=c:s");
    // Or else they are only in the icon.
    let out = t.send("!change 0 dock-minimize value=true");
    has(&out, &format!("-view cover-{number}"));
    has(&out, "width=44 height=44\n");
    has(
        &t.send("-window-info w:1"),
        &format!("-dock-place spot-{number}"),
    );
}

#[test]
fn themes_choose_a_side_if_nobody_has() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    let out = t.send("+appearance settings:look dock-side=right");
    has(&out, "+reserve space right=84 dock");
    let out = t.send("!change 0 dock-position value=left");
    has(&out, "+reserve space left=84 dock");
    let out = t.send("!change 1 dock-position value=auto");
    has(&out, "+reserve space right=84 dock");
}

#[test]
fn places_of_the_dock() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800 +window-manager w:manager desktop-shown");
    let out = t.send("!pointerdown 0 glass button=2 client-x=5 client-y=6 seat=c:s");
    has(&out, "+popup menu x=5 y=6 seat=c:s");
    has(&out, "+menu-item menu-1 label=\"Show Desktop\" checked");
    has(
        &t.send("!activate 0 menu-2 seat=c:s"),
        ".set dock-position value=left",
    );
    has(
        &t.send("!activate 0 menu-0 seat=c:s"),
        ".show-windows w:manager seat=c:s",
    );
    t.send("!close 0 menu");
    let out = t.send("!change 0 dock-position value=left");
    has(&out, "+reserve space left=84 dock");
    has(&out, "items-start justify-center pl-[8px]");
    let out = t.send("!change 0 dock-background value=false");
    has(&out, "@layer glass");
    assert!(!out.contains("skin-dock\""), "{out}");
    has(
        &t.send("!change 1 dock-background value=true"),
        "skin-dock\"",
    );

    // It hides, and is there while the pointer is.
    let out = t.send("!change 1 dock-autohide value=true");
    has(&out, "+reserve space side=left dock");
    has(&out, "translate-x=-92");
    has(&out, "+view edge ");
    let now = Instant::now();
    t.launcher.place_event("pointerenter", "edge", now);
    t.launcher.move_dock(now + Duration::from_millis(200));
    has(&t.send("!ack x 0"), "translate-x=0");
    t.launcher.place_event("pointerleave", "glass", now);
    t.launcher.move_dock(now + Duration::from_millis(600));
    has(&t.send("!ack x 0"), "translate-x=-92");
}

#[test]
fn the_active_app_while_one_sees_the_desktop() {
    let mut t = start();
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 active");
    t.send("+window-manager w:manager desktop-shown");
    let a = t.launcher.number("a");
    let out = t.send(&format!("!click 0 app-{a} button=0 seat=c:s"));
    has(&out, ".activate x:1 seat=c:s");
}

#[test]
fn how_the_dock_gets_larger() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1");
    t.send("+window-info w:2 window=x:2 app-id=org.x.alpha order=2 minimized");
    let past = Instant::now().checked_sub(Duration::from_secs(1));
    t.launcher.place.rests_until = past;
    // Now something has its place bit by bit, and what is there already moves with the dock.
    let out = t.send("@window-info w:1 minimized");
    has(&out, "enter=\"w-0 opacity-0 scale-50\"");
    has(&out, "width 300ms ease-out");
    has(&out, "shows takes=300");
    // At another side, everything is there at once.
    let out = t.send("!change 0 dock-position value=left");
    has(&out, "+dock-place spot-");
    assert!(!out.contains("takes="), "{out}");
    assert!(!out.contains("enter=\"h-0"), "{out}");
    assert!(!out.contains("left 300ms"), "{out}");
    t.send("!change 1 dock-position value=bottom");
    // So it is if a theme has less space around everything.
    let out = t.send("!resize 0 glass width=400 height=60");
    has(&out, " y=740 ");
    assert!(!out.contains("takes="), "{out}");
}

#[test]
fn it_hides_at_every_edge() {
    let away = [
        ("left", "translate-x=-92 translate-y=0", "left-[-2px]"),
        ("right", "translate-x=92 translate-y=0", "right-[-2px]"),
        ("bottom", "translate-x=0 translate-y=92", "bottom-[-2px]"),
    ];
    for (side, moved, edge) in away {
        let mut t = start();
        t.send(&format!("!change 0 dock-position value={side}"));
        let out = t.send("!change 1 dock-autohide value=true");
        has(&out, moved);
        // The pointer can get to the very edge.
        has(&out, "+view edge ");
        has(&out, edge);
        let now = Instant::now();
        t.send("!pointerenter 0 edge");
        t.launcher.move_dock(now + Duration::from_secs(1));
        has(&t.send("!ack x 0"), "translate-x=0 translate-y=0");
        t.send("!pointerenter 1 glass");
        t.send("!pointerleave 0 glass");
        t.launcher.move_dock(now + Duration::from_secs(5));
        has(&t.send("!ack x 0"), moved);
    }
}

#[test]
fn panels_come_out_of_the_dock() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    let out = t.send("!activate 0 key seat=c:s");
    has(&out, "exit=\"translate-start-[");
    t.launcher.stacks = vec!["/x/Downloads".into()];
    let out = t.send("!click 0 stack-0 client-x=500 button=0");
    // Right above its place, and from the middle of the icons
    has(
        &out,
        "enter=\"translate-start-[0px] translate-y-[238px] scale-[0.1] opacity-0\"",
    );
}

#[test]
fn a_dock_without_a_background() {
    let mut t = start();
    t.send("+window-info w:1 window=x:1 app-id=unknown order=1");
    assert!(!t.send("!ack x 0").contains("box-shadow"));
    let out = t.send("!change 0 dock-background value=false");
    has(&out, "bg-white");
    has(&out, "box-shadow=");
    has(&out, "+view line class=\"\"");
}

#[test]
fn one_click_is_enough_for_an_app() {
    let mut t = start();
    let mut out = t.send("!activate 0 key seat=c:s");
    out += &t.send("!range 0 grid first=0 last=5");
    has(&out, "+view pick-b ");
    let out = t.send("!click 0 pick-b button=0 seat=c:s");
    has(&out, "?launch 0 apps:b seat=c:s");
    // It may have been a double click.
    let out = t.send("!open 0 grid index=0 seat=c:s");
    assert!(!out.contains("?launch"), "{out}");
}

#[test]
fn the_button_with_all_apps() {
    let mut t = start();
    let out = t.send("!pointerenter 0 all");
    has(&out, "+icon all-icon name=fd:org.byo.Launcher size=44");
    // If the theme has none
    has(&out, "+view all-tile ");
    has(&out, "+view all-tip class=\"flex ");
    has(
        &t.send("!pointerleave 0 all"),
        "+view all-tip class=\"hidden ",
    );
}

impl<F: Fn() -> String> Test<F> {
    /// Drag something in the dock this far, but don't let it go.
    fn drag(&mut self, view: &str, x: f64, y: f64) -> String {
        self.launcher.place.rests_until = None;
        let press = "x=20 y=20 client-x=500 client-y=700 button=0 seat=c:s";
        let out = self.send(&format!("!pointerdown 0 {view} {press}"));
        has(&out, "!ack pointerdown 0 handled=true capture=true");
        let place = format!("client-x={} client-y={} seat=c:s", 500.0 + x, 700.0 + y);
        self.send(&format!("!pointermove 0 {view} {place}"))
    }
}

#[test]
fn apps_get_another_place() {
    let mut t = start();
    t.send("@application apps:b running");
    let [f, a, b] = ["f", "a", "b"].map(|n| format!("app-{}", t.launcher.number(n)));
    // It isn't dragged at once, so it can be a click.
    assert!(!t.drag(&f, 3.0, 0.0).contains("+drag"));
    t.send(&format!("!pointerup 0 {f} client-x=503 seat=c:s"));
    let click = format!("!click 0 {f} button=0 seat=c:s");
    has(&t.send(&click), "?launch 0 apps:f");

    let out = t.drag(&f, 60.0, 5.0);
    has(&out, "+drag carried types=application/x-byo-dock-item");
    has(&out, "translate-start=56 ");
    has(&out, "translate-start=-56 ");
    assert_eq!(t.dock(), "f0 a0 b0");
    // What another seat does isn't about it.
    let out = t.send(&format!("!pointermove 0 {f} client-x=900 seat=c:other"));
    assert!(!out.contains("translate-start"), "{out}");
    let out = t.send(&format!(
        "!pointerup 0 {f} client-x=560 client-y=705 seat=c:s"
    ));
    has(&out, "-drag carried");
    has(&out, ".set dock-apps value=\"a\\nf\" type=list");
    has(&out, "+dock-entry entry-0 name=a label=Alpha order=0");
    assert!(!out.contains("translate-start"), "{out}");
    assert_eq!(t.dock(), "a0 f0 b0");
    assert!(!t.send(&click).contains("?launch"));

    // One that only runs is kept once it is among the others.
    t.drag(&b, -125.0, 0.0);
    t.send(&format!(
        "!pointerup 0 {b} client-x=375 client-y=700 seat=c:s"
    ));
    assert_eq!(t.launcher.kept.clone().unwrap(), ["b", "a", "f"]);

    // The escape key, and somewhere else
    t.drag(&a, 60.0, 0.0);
    let out = t.send("!dragend 0 carried");
    has(&out, "translate-start=0 ");
    t.drag(&a, 60.0, -200.0);
    let out = t.send(&format!(
        "!pointerup 0 {a} client-x=560 client-y=500 seat=c:s"
    ));
    assert!(!out.contains(".set dock-apps"), "{out}");
    assert_eq!(t.dock(), "b0 a0 f0");
    t.launcher.settle(Instant::now() + Duration::from_secs(1));
    assert!(t.launcher.settles_until.is_none());

    // From the settings
    t.send("!change 0 dock-apps value=\"f\\ngone\\na\" type=list");
    assert_eq!(t.dock(), "f0 a0 b0");
    t.send("!change 1 dock-apps value=\"\" unset");
    assert_eq!(t.dock(), "f0 a0 b0");
}

#[test]
fn folders_get_another_place() {
    let mut t = start();
    t.launcher.stacks = vec!["/x/A".into(), "/x/B".into(), "/x/C".into()];
    t.send("!ack x 0");
    t.drag("stack-2", -100.0, 0.0);
    t.send("!pointerup 0 stack-2 client-x=400 client-y=700 seat=c:s");
    let stacks = ["/x/C", "/x/A", "/x/B"].map(PathBuf::from);
    assert_eq!(t.launcher.stacks, stacks);
    // Files can still be dropped on the dock.
    let over = "drag=files:d1 types=text/uri-list seat=c:s";
    has(
        &t.send(&format!("!dragover 0 glass {over}")),
        "handled=true",
    );
    let own = "drag=launcher:carried types=application/x-byo-dock-item seat=c:s";
    has(
        &t.send(&format!("!dragover 1 glass {own}")),
        "handled=false",
    );
}

#[test]
fn the_dock_goes_to_the_screen_where_someone_pushes() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    let screens = "+screen c:dp-1 x=0 y=0 width=1000 height=800 scale=1 main
        +screen c:dp-2 x=1000 y=0 width=600 height=500 scale=1";
    let out = t.send(screens);
    has(&out, "+view edge-on-dp-2 ");
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1");
    // Too short
    t.send("!pointerenter 0 edge-on-dp-2");
    t.send("!pointerleave 0 edge-on-dp-2");
    assert!(t.launcher.place.on.comes_at().is_none());
    let out = t.send("!pointerdown 0 edge-on-dp-2");
    has(&out, "+view edge-on-dp-1 ");
    has(&out, "-view edge-on-dp-2");
    has(&out, "+reserve space bottom=");
    has(&out, "c:dp-2");
    assert_eq!((t.launcher.width, t.launcher.height), (600.0, 500.0));
    // Windows go there in the plane of all screens.
    let place = t.launcher.place.on.corner;
    assert_eq!(place, (1000.0, 0.0));
    let out = t.send("-screen c:dp-2");
    has(&out, "~screen");
    has(&out, "-view edge-on-dp-1");
}

#[test]
fn small_windows_go_with_the_dock() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    t.send(
        "+screen c:dp-1 x=0 y=0 width=1000 height=800 scale=1 main
        +screen c:dp-2 x=1000 y=0 width=1000 height=800 scale=1",
    );
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 minimized");
    // What is over them is somewhere else, although it is at the same place there.
    let out = t.send("!pointerdown 0 edge-on-dp-2");
    has(&out, "+view cover-");
}

impl<F: Fn() -> String> Test<F> {
    /// What it does when nobody has done anything for a second
    fn later(&mut self) -> String {
        let now = Instant::now();
        self.launcher.move_dock(now + Duration::from_secs(1));
        self.send("!ack x 0")
    }
}

/// With a taskbar, three windows and a screen
fn with_taskbar() -> Test<impl Fn() -> String> {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800 +window-manager w:manager");
    t.launcher.stacks = Vec::new();
    t.send(
        "+window-info w:1 window=x:1 app-id=org.x.alpha order=1 title=One view=x_-1-root
         +window-info w:2 window=x:2 app-id=org.x.alpha order=2 title=Two view=x_-2-root active
         +window-info w:3 window=x:3 app-id=beta order=3 title=Three",
    );
    t.launcher.place.rests_until = None;
    t.send("!change 0 dock-style value=taskbar");
    t
}

#[test]
fn a_taskbar_instead_of_the_dock() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 title=One");
    let out = t.send("!change 0 dock-style value=taskbar");
    has(&out, "+reserve space bottom=40 dock");
    has(&out, "@layer glass class=hidden");
    has(&out, "-view slot-all");
    has(
        &out,
        "+view tasks class=\"absolute dir-auto left-0 bottom-0 w-full h-[40px] skin-taskbar\"",
    );
    has(&out, "+view all class=");
    has(&out, "content=One");
    let one = t.launcher.number("w:1");
    has(&out, &format!("+view task-{one} "));
    // There are places for windows that are minimized, but no pictures.
    has(&out, " y=764 width=180 height=32");
    assert!(
        !t.send("@window-info w:1 minimized")
            .contains("+view cover-")
    );

    // The menu bar is above it at the top, and it goes behind that.
    let out = t.send("+reserve panel:space top=32 !change 1 dock-position value=top");
    has(&out, "+reserve space top=72 dock");
    has(&out, "left-0 top-[32px] w-full h-[40px]");
    has(&out, "order=548000");
    has(
        &t.send("!change 2 dock-autohide value=true"),
        "translate-y=-80",
    );
    t.send("!change 3 dock-autohide value=false");

    // A dock can't be there.
    let out = t.send("!change 4 dock-style value=dock");
    has(&out, "-view tasks");
    has(&out, "+view slot-all");
    // Nothing of the button in the taskbar stays in the one in the dock.
    assert!(out.find("-view all").unwrap() < out.find("+view slot-all").unwrap());
    has(&out, "+reserve space bottom=84 dock");
    // Without a choice, it is up to the theme.
    t.send("!change 5 dock-style value=auto");
    assert!(t.launcher.place.taskbar.is_none());
    let out = t.send("+appearance settings:appearance dock-look=taskbar taskbar-height=30");
    has(&out, "+reserve space top=62 dock");
    let out = t.send(
        "+appearance settings:appearance dock-look=taskbar taskbar-height=30 start-look=logo",
    );
    has(&out, "+view all-logo");
    // The picture comes before what shows it, and only once.
    assert!(out.find("\x1b_G").unwrap() < out.find("all-logo").unwrap());
    let out = t.send("+appearance settings:appearance dock-look=taskbar taskbar-height=30");
    assert!(out.contains("BYO/OS") && !out.contains("\x1b_G"), "{out}");
}

#[test]
fn the_end_of_the_taskbar_is_for_others() {
    let mut t = with_taskbar();
    let out = t.send("!change 1 dock-position value=bottom");
    assert!(!out.contains("status-area"), "it is there already: {out}");
    let out = t.send("!resize 0 status-place width=200 height=40");
    has(&out, "start=764");
    // It stays while something there is open, and says if something else is pressed.
    t.send("!activate 0 key");
    let out = t.send(".hold launcher:status on=true seat=c:s");
    has(&out, "-view screen");
    t.send("!change 2 dock-autohide value=true");
    assert!(!t.later().contains("translate-y=48"));
    t.send("!pointerdown 0 status-place button=0");
    assert!(!t.later().contains("pressed="), "that is its own");
    has(&t.send("!pointerdown 1 tasks button=0"), "pressed=1");
    t.send(".hold launcher:status on=false");
    assert!(!t.launcher.is_hidden());
    has(
        &t.later(),
        "+status-area status view=status-place side=bottom x=0 y=760 width=1000 height=40 hidden",
    );
    assert!(
        !t.send("!pointerdown 2 tasks button=0")
            .contains("pressed=2")
    );

    let out = t.send("!change 3 dock-position value=left");
    has(&out, "absolute left-0 bottom-0 w-full flex-col");
    has(&out, "side=left x=0 y=0 width=176 height=800");
    let out = t.send("!change 4 dock-style value=dock");
    has(&out, "-status-area status");
    assert_eq!(t.launcher.status.length, 0.0);
}

#[test]
fn tiles_of_a_theme() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    let out = t.send("+appearance s:look dock-tile=64 dock-gap=0");
    has(&out, "+reserve space bottom=88 dock");
    has(&out, "w-[64px] h-[64px]");
    has(&out, "-mx-[0px]");
    assert!(!out.contains("skin-separator"), "{out}");
    has(
        &t.send("+appearance s:look"),
        "+reserve space bottom=84 dock",
    );
}

#[test]
fn buttons_of_windows() {
    let mut t = with_taskbar();
    let [one, two, three] = ["w:1", "w:2", "w:3"].map(|w| t.launcher.number(w));
    let views: Vec<&str> = t
        .launcher
        .taskbar
        .buttons()
        .iter()
        .map(|b| &*b.view)
        .collect();
    let all = [one, two, three].map(|n| format!("task-{n}"));
    assert_eq!(views, all);
    let click = |n: usize| format!("!click 0 task-{n} button=0 seat=c:s");
    has(&t.send(&click(two)), ".minimize x:2 seat=c:s");
    has(&t.send(&click(one)), ".activate x:1 seat=c:s");
    has(
        &t.send(&format!("!auxclick 0 task-{one} button=1 seat=c:s")),
        ".close x:1 seat=c:s",
    );
    let out = t.send(&format!("!pointerdown 0 task-{one} button=2 seat=c:s"));
    has(&out, "+menu-item menu-0 label=Show");
    has(&out, "+menu-item menu-1 label=Minimize");
    has(&out, "label=\"Keep in Taskbar\" checked");
    has(
        &t.send("!activate 0 menu-1 seat=c:s"),
        ".minimize x:1 seat=c:s",
    );
    has(
        &t.send("!click 0 desktop button=0"),
        ".show-desktop w:manager",
    );
    has(
        &t.send("@window-info w:3 attention"),
        "skin-taskbar-button-attention",
    );

    // They can be put in another order.
    let out = t.drag(&format!("task-{one}"), 200.0, 5.0);
    has(&out, "+drag carried");
    has(&out, "translate-start=-183");
    t.send(&format!(
        "!pointerup 0 task-{one} client-x=700 client-y=705 seat=c:s"
    ));
    let windows = t
        .launcher
        .taskbar
        .buttons()
        .iter()
        .map(|b| b.windows[0].clone());
    assert_eq!(windows.collect::<Vec<_>>(), ["w:2", "w:1", "w:3"]);
}

#[test]
fn windows_of_one_app_in_the_taskbar() {
    let mut t = with_taskbar();
    let out = t.send("!change 0 dock-groups value=always");
    let a = t.launcher.number("a");
    has(&out, &format!("+view group-{a} "));
    has(&out, &format!("+text group-{a}-count content=2"));
    has(&out, "content=Alpha");
    let out = t.send(&format!("!click 0 group-{a} button=0 seat=c:s"));
    has(&out, "+menu-item menu-0 label=One");
    has(&out, "+menu-item menu-1 label=Two checked");
    has(
        &t.send("!activate 0 menu-0 seat=c:s"),
        ".activate x:1 seat=c:s",
    );
    // Both go to the same place.
    let area = t.launcher.task_area("w:1");
    assert_eq!(area, t.launcher.task_area("w:2"));
}

#[test]
fn files_held_over_a_window_in_the_taskbar() {
    let mut t = with_taskbar();
    let one = t.launcher.number("w:1");
    let over = format!("!dragover 0 task-{one} types=text/uri-list seat=c:s");
    assert!(!t.send(&over).contains(".activate"));
    let past = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    t.launcher.held = Some((format!("task-{one}"), past));
    has(&t.send(&over), ".activate x:1 seat=c:s");
}

#[test]
fn minimized_windows_as_icons_on_the_desktop() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800 +window-manager w:manager");
    let out = t.send("+appearance s:look dock-look=icons");
    has(&out, "+view icons order=-800 ");
    has(&out, "+view icon-all ");
    has(&out, "-view slot-all");
    // Windows can be there, but no files.
    has(&out, "+reserve space side=bottom dock icons=82");
    t.send("+window-info w:1 window=x:1 app-id=org.x.alpha order=1 title=One");
    let number = t.launcher.number("w:1");
    let out = t.send("@window-info w:1 minimized");
    has(&out, &format!("+view icon-{number} "));
    has(&out, "content=One");
    assert!(!out.contains("+view cover-"), "{out}");
    assert_eq!(t.launcher.icon_area("w:1"), [116.0, 724.0, 32.0, 32.0]);
    let press = format!("!pointerdown 0 icon-{number} button=0 seat=c:s");
    let out = t.send(&press);
    has(&out, "skin-desktop-icon-selected");
    has(&out, ".deactivate w:manager seat=c:s");
    let out = t.send("+window-info w:9 window=x:9 app-id=org.x.alpha order=9 active");
    has(&out, "skin-desktop-icon\"");
    t.send(&press);
    assert!(t.launcher.icons.is_selected(number));
    t.send("@window-info w:9 ~active");
    assert!(t.launcher.icons.is_selected(number));
    let event = |kind: &str, more: &str| format!("!{kind} 0 icon-{number} button=0 seat=c:s{more}");
    assert!(!t.send(&event("click", "")).contains(".activate"));
    has(&t.send(&event("dblclick", "")), ".activate x:1 seat=c:s");
    has(
        &t.send(&event("click", " pointer-type=touch")),
        ".activate x:1 seat=c:s",
    );
    let out = t.send(&format!("!pointerdown 1 icon-{number} button=2 seat=c:s"));
    has(&out, "+menu-item menu-1 label=Close");
    has(&t.send("!activate 0 menu-1"), ".close x:1");
    has(
        &t.send("!dblclick 1 icon-all button=0 seat=c:s"),
        "+view screen ",
    );
    // What people choose counts more.
    let out = t.send("!change 0 dock-style value=dock");
    has(&out, "-view icons");
    has(&out, "+view slot-all");
    has(&out, "+view cover-");
}

#[test]
fn previews_of_windows() {
    let mut t = start();
    t.send("!resize 0 bar width=1000 height=800");
    t.send(
        "+window-info w:1 window=x:1 app-id=org.x.alpha order=1 title=One view=x_-1-root
         +window-info w:2 window=x:2 app-id=org.x.alpha order=2 title=Two view=x_-2-root minimized",
    );
    let a = t.launcher.number("a");
    let two = t.launcher.number("w:2");
    let enter = format!("!pointerenter 0 app-{a}");
    assert!(!t.send(&enter).contains("+view preview"));
    let out = t.later();
    has(&out, "+view preview order=545000 ");
    has(&out, "background-image=$view(w:x_-1-root)");
    has(&out, "background-image=$view(w:x_-2-root)");
    // Windows that are minimized have to be drawn for that.
    has(&out, " draws");
    has(
        &t.send(&format!("!click 0 shut-{two} button=0 seat=c:s")),
        ".close x:2 seat=c:s",
    );
    let out = t.send(&format!("!click 0 card-{two} button=0 seat=c:s"));
    has(&out, ".activate x:2 seat=c:s");
    has(&out, "-view preview");

    // Not if someone presses it, for an app without windows, or if nobody wants them
    t.send(&enter);
    t.send(&format!("!pointerdown 0 app-{a} button=0"));
    assert!(!t.later().contains("+view preview"));
    t.send(&format!("!pointerup 0 app-{a}"));
    let f = t.launcher.number("f");
    t.send(&format!("!pointerenter 0 app-{f}"));
    assert!(!t.later().contains("+view preview"));
    t.send("!change 0 dock-previews value=false");
    t.send(&enter);
    assert!(!t.later().contains("+view preview"));
}
