use super::*;
use byo::parser::parse;
use byo_kit::out::test_out;
use manifest::{Badge, Icon, Manifest, Widget};

struct Test {
    widgets: Widgets,
    take: Box<dyn Fn() -> String>,
}

fn widget(id: &str, sizes: &[&str]) -> Widget {
    Widget {
        id: id.into(),
        name: format!("The {id}"),
        about: "About it.".into(),
        icon: "sf:star".into(),
        sizes: sizes.iter().map(|s| (*s).to_owned()).collect(),
        settings: true,
        live: false,
    }
}

impl Test {
    fn new() -> Self {
        let clock = Manifest {
            name: "clock".into(),
            command: "byo-clock".into(),
            widget: vec![
                widget("analog", &["small", "large"]),
                widget("digital", &["mini"]),
            ],
            icon: vec![Icon {
                app: "org_clocks".into(),
                widget: "icon".into(),
                ..Icon::default()
            }],
            badge: vec![Badge {
                app: "org_alarms".into(),
                widget: "ringing".into(),
            }],
            ..Manifest::default()
        };
        let busy = Manifest {
            name: "busy".into(),
            app: "byo-busy".into(),
            widget: vec![widget("graph", &["small"])],
            ..Manifest::default()
        };
        let (out, take) = test_out();
        let manifests = Manifests::of(vec![clock, busy]);
        let widgets = Widgets::new(out, Store::default(), manifests, 1000);
        let test = Self {
            widgets,
            take: Box::new(take),
        };
        let begin = (test.take)();
        assert!(begin.contains("#claim widget-view,widget-board"), "{begin}");
        test
    }

    fn send(&mut self, commands: &str) -> String {
        self.widgets.commands(parse(commands).unwrap());
        self.at(self.widgets.now)
    }

    fn at(&mut self, now: i64) -> String {
        self.widgets.wake(now);
        (self.take)()
    }

    /// Have the clock run, and answer with this.
    fn run(&mut self) -> String {
        self.send("?expand 1 panel:board kind=widget-board place=p")
            + &self.send(".start 1 process=orchestrator:app-byo-widget-clock")
            + &self.send("+widget-provider app-byo-widget-clock:p name=clock version=0")
    }

    fn place(&mut self, kind: &str) -> String {
        self.widgets.kept.begun.insert("p".into());
        self.widgets.add(kind, "p", None);
        self.widgets.kept.widget.last().unwrap().id.clone()
    }
}

fn has_all(out: &str, all: &[&str]) {
    for one in all {
        assert!(out.contains(one), "no {one} in {out}");
    }
}

/// The number of the last request or event of this kind
fn seq(out: &str, kind: &str) -> String {
    let rest = out
        .rsplit_once(kind)
        .unwrap_or_else(|| panic!("no {kind} in {out}"))
        .1;
    rest.split_whitespace().next().unwrap().to_owned()
}

fn answer(out: &str, entries: &str) -> String {
    format!(".timeline {} entries='{entries}'", seq(out, "?timeline "))
}

#[test]
fn a_provider_is_started_asked_and_ended() {
    let mut t = Test::new();
    t.place("clock.analog");
    let out = t.send("?expand 1 panel:board kind=widget-board place=p");
    // There is only its name until it has said something.
    has_all(
        &out,
        &[
            ".expand 1",
            "The analog",
            "?start 1 orchestrator:session name=byo-widget-clock command=byo-clock",
        ],
    );
    assert!(!out.contains("?timeline"));
    t.send(".start 1 process=orchestrator:app-byo-widget-clock");
    let out = t.send("+widget-provider app-byo-widget-clock:p name=clock version=0");
    has_all(
        &out,
        &[
            "?timeline",
            "app-byo-widget-clock:p kind=analog id=w1 size=small width=142 height=142",
        ],
    );
    assert!(!out.contains("visible"));
    let out = t.send(&answer(&out, "+entry a at=900 class=bg-accent { +text t content=Ten } +entry b at=1100 { +text t content=Eleven }"));
    has_all(&out, &["+text b1-w1-t content=Ten", "bg-accent"]);
    // The next one comes without it, which has ended by then.
    let out = t.at(1030);
    let end = "orchestrator:session process=orchestrator:app-byo-widget-clock";
    has_all(&out, &["?end", end]);
    let out = t.at(1100);
    has_all(&out, &["+text b1-w1-t content=Eleven"]);
    assert!(!out.contains("?start"));
    // It didn't say when it wants to be asked again.
    assert!(t.at(1000 + USUAL).contains("?start"));
}

#[test]
fn nobody_else_can_draw_them() {
    let mut t = Test::new();
    t.place("clock.analog");
    t.send("?expand 1 panel:board kind=widget-board place=p");
    let out = t.send("+widget-provider app-evil:p name=clock");
    assert!(!out.contains("?timeline"), "{out}");
    let out = t.send("+widget-settings app-evil:s widget=w1 config=evil");
    assert!(out.is_empty() && t.widgets.placed("w1").unwrap().config.is_empty());
    let out = t.send("+widget-content app-evil:c kind=clock.analog entries='+text t content=evil'");
    assert!(!out.contains("evil"), "{out}");
    t.send("+application apps:org_clocks running");
    let out =
        t.send("+widget-content app-evil:c icon-of=org_clocks entries='+text t content=evil'");
    assert!(!out.contains("live-icon"), "{out}");
}

#[test]
fn what_fails_is_tried_again() {
    let mut t = Test::new();
    t.place("clock.analog");
    t.send("?expand 1 panel:board kind=widget-board place=p");
    let out = t.send(".start 1 error=not-found");
    has_all(&out, &["No Data"]);
    assert!(!out.contains("?start"));
    let out = t.at(1000 + 120);
    has_all(&out, &["?start"]);
    // It starts, but says nothing.
    t.send(&format!(
        ".start {} process=orchestrator:app-byo-widget-clock",
        seq(&out, "?start ")
    ));
    let out = t.at(1120 + PATIENCE);
    has_all(&out, &["?end", "process="]);
    assert!(!out.contains("?start"));
}

#[test]
fn what_is_pressed_goes_to_the_provider() {
    let mut t = Test::new();
    t.place("clock.analog");
    let out = t.run();
    t.send(&answer(
        &out,
        "+view a action=turn value=3 +view l open=https://x.org +switch s action=on",
    ));
    let out = t.send("!click 0 b1-w1-a seat=c:seat");
    has_all(
        &out,
        &[
            "!press 1 app-byo-widget-clock:p kind=analog id=w1",
            "action=turn value=3 seat=c:seat",
            "!ack click 0 handled=true",
            "?timeline",
        ],
    );
    assert!(out.find("!press").unwrap() < out.find("?timeline").unwrap());
    let out = t.send("!change 0 b1-w1-s checked=true");
    has_all(&out, &["action=on value=true"]);
    let out = t.send("!click 1 b1-w1-l");
    has_all(&out, &["?open", "apps:opener url=https://x.org"]);
    assert!(t.send("!click 2 b1-w1-nothing").contains("handled=false"));
}

#[test]
fn a_press_starts_the_provider_if_it_has_ended() {
    let mut t = Test::new();
    t.place("clock.analog");
    let out = t.run();
    t.send(&answer(&out, "+view a action=turn"));
    assert!(t.at(1030).contains("?end"));
    t.send("-widget-provider app-byo-widget-clock:p");
    let out = t.send("!click 0 b1-w1-a");
    has_all(&out, &["?start"]);
    assert!(!out.contains("!press"));
    t.send(&format!(
        ".start {} process=orchestrator:app-byo-widget-clock",
        seq(&out, "?start ")
    ));
    let out = t.send("+widget-provider app-byo-widget-clock:p name=clock version=0");
    has_all(&out, &["!press", "?timeline"]);
}

#[test]
fn only_those_that_may_know_hear_what_is_seen() {
    let mut t = Test::new();
    t.place("clock.analog");
    let out = t.run();
    t.send(&answer(&out, "+text t content=a"));
    // It isn't asked more often because someone sees it.
    t.send("-widget-board panel:board");
    t.at(1010);
    let out = t.send("?expand 2 panel:board kind=widget-board place=p");
    assert!(
        !out.contains("?timeline") && !out.contains("appear"),
        "{out}"
    );
    t.send("-widget-board panel:board");
    t.send("+widget-watcher app-byo-widget-clock:w");
    let out = t.send("?expand 3 panel:board kind=widget-board place=p");
    has_all(&out, &["!appear", "?timeline", "visible"]);
    t.send(&answer(&out, "+text t content=b"));
    let out = t.send("-widget-board panel:board");
    has_all(&out, &["!disappear"]);
    // Another one is there now, whose watcher nobody allowed.
    t.send("-widget-watcher app-byo-widget-clock:w");
    let out = t.at(1020 + UNSEEN);
    t.send(&answer(&out, "+text t content=c"));
    assert!(t.widgets.kept.watching.is_empty());
}

#[test]
fn settings_belong_to_the_provider() {
    let mut t = Test::new();
    t.place("clock.analog");
    t.run();
    t.send("!press 0 b1-edit");
    let out = t.send("!click 0 b1-settings-w1 seat=s:s");
    has_all(&out, &["!settings", "id=w1", "title=\"The analog\""]);
    let out = t.send("+widget-settings app-byo-widget-clock:settings widget=w1 config='zone=UTC'");
    assert_eq!(t.widgets.placed("w1").unwrap().config, "zone=UTC");
    drop(out);
    // It isn't ended while the dialog is open.
    assert!(!t.at(1200).contains("?end"));
}

#[test]
fn a_board_can_be_changed() {
    let mut t = Test::new();
    t.place("clock.analog");
    t.place("clock.digital");
    let out = t.send("?expand 1 panel:board kind=widget-board place=p");
    has_all(
        &out,
        &[
            "label=\"Edit Widgets\"",
            "left-[154px] top-[0px] w-[142px] h-[65px]",
        ],
    );
    let out = t.send("!press 0 b1-edit");
    has_all(&out, &["b1-remove-w1", "b1-size-w1", "label=Done"]);
    assert!(!out.contains("b1-size-w2"));
    let out = t.send("!click 0 b1-size-w1");
    has_all(&out, &["w-[296px] h-[296px]", "left-[0px] top-[308px]"]);
    t.send("!press 1 b1-add");
    let out = t.send("!click 1 b1-new-busy-_-graph");
    has_all(&out, &["b1-t-w3"]);
    let out = t.send("!click 2 b1-remove-w2");
    has_all(&out, &["-view b1-t-w2"]);
    let ids: Vec<_> = t.widgets.kept.widget.iter().map(|w| &*w.kind).collect();
    assert_eq!(ids, ["clock.analog", "busy.graph"]);
    let out = t.send("!press 2 b1-done");
    has_all(&out, &["-view b1-grip-w1"]);
}

#[test]
fn they_can_be_dragged() {
    let mut t = Test::new();
    t.place("clock.digital");
    t.place("clock.analog");
    t.send("?expand 1 panel:board kind=widget-board place=p");
    t.send("!press 0 b1-edit");
    let out = t.send("!pointerdown 0 b1-grip-w1 button=0 client-x=100 client-y=100");
    has_all(&out, &["capture=true"]);
    let out = t.send("!pointermove 0 b1-grip-w1 client-x=240 client-y=130");
    has_all(&out, &["left-[140px] top-[30px]"]);
    assert_eq!(t.widgets.kept.widget[0].id, "w2");
    let out = t.send("!pointerup 0 b1-grip-w1 client-x=240 client-y=130");
    has_all(&out, &["left-[154px] top-[0px]"]);
}

#[test]
fn others_can_have_their_own_ui() {
    let mut t = Test::new();
    t.send("+task app-timer:t ui='+text a content=Tea +button p label=Pause action=pause'");
    let out = t.send("?expand 4 panel:x kind=widget-view of=app-timer:t part=ui class=w-full");
    has_all(
        &out,
        &[
            "+view b1 class=w-full",
            "+text b1-a content=Tea",
            "+button b1-p label=Pause",
        ],
    );
    let out = t.send("!press 0 b1-p seat=s:s");
    has_all(
        &out,
        &["!press 1 app-timer:t action=pause", "seat=s:s part=ui id=p"],
    );
    let out = t.send("@task app-timer:t ui='+text a content=Coffee'");
    has_all(&out, &["+text b1-a content=Coffee", "-button b1-p"]);
    let out = t.send("@task app-timer:t ui='-view x'");
    has_all(&out, &["-text b1-a"]);
}

#[test]
fn icons_of_apps() {
    let mut t = Test::new();
    let out = t.send("+application apps:org_clocks label=Clocks");
    has_all(&out, &["?start"]);
    assert!(!out.contains("live-icon"));
    t.send(".start 1 process=orchestrator:app-byo-widget-clock");
    let out = t.send("+widget-provider app-byo-widget-clock:p name=clock version=0");
    has_all(&out, &["kind=icon size=icon width=128 height=128"]);
    let out = t.send(&answer(
        &out,
        "+entry e class=\"bg-white\" { +view a class=\"w-[64px]\" action=x }",
    ));
    has_all(&out, &["+live-icon live-org_clocks for=org_clocks"]);
    let out = t.send("?expand 1 icons:i1-in kind=widget-view icon=org_clocks size=32 shape=circle");
    has_all(
        &out,
        &["w-[32px] h-[32px]", "rounded-[15.0px]", "class=w-[15.04px]"],
    );
    assert!(!out.contains("click"));
    // An app that runs can also say it itself.
    let out =
        t.send("+widget-content app-org_clocks:c icon-of=org_clocks entries='+text n content=3'");
    has_all(&out, &["+text b1-n content=3"]);
    // It can be a picture that there is already, which byo-icons puts on a tile. What is drawn is only inside of it.
    let out = t.send(
        "@widget-content app-org_clocks:c entries='+entry e name=\"app:org_clocks sf:cloud.fill\" background=\"#102030\" { +text n content=4 }'",
    );
    has_all(
        &out,
        &[
            "+icon b1-p name=sf:cloud.fill size=32 tile app-icon-shape=circle background=\"#102030\" {",
            "+text b1-n content=4",
        ],
    );
    // With nothing to show, the app has its usual icon again.
    let out = t.send("@widget-content app-org_clocks:c entries=\"\"");
    has_all(&out, &["-live-icon live-org_clocks"]);
    let out = t.send("@widget-content app-org_clocks:c entries='+text n content=5'");
    has_all(&out, &["+live-icon live-org_clocks for=org_clocks"]);
    let out = t.send("!change 0 live-icons value=false");
    has_all(&out, &["-live-icon live-org_clocks"]);
}

#[test]
fn badges_of_apps() {
    let mut t = Test::new();
    t.send("+application apps:org_alarms");
    t.send(".start 1 process=orchestrator:app-byo-widget-clock");
    let out = t.send("+widget-provider app-byo-widget-clock:p name=clock version=0");
    has_all(&out, &["kind=ringing size=badge"]);
    // What comes later is known ahead of time, without the provider.
    let out = t.send(&answer(
        &out,
        "+entry a at=900 badge=1 +entry b at=1005 badge=2",
    ));
    has_all(
        &out,
        &["+app-badge badge-org_alarms for=org_alarms count=1"],
    );
    has_all(&t.at(1006), &["for=org_alarms count=2"]);
    assert!(!t.at(1010).contains("app-badge"));
    // Something has changed.
    let out = t.send("@widget-provider app-byo-widget-clock:p version=1");
    has_all(&out, &["kind=ringing size=badge"]);
    let out = t.send(&answer(&out, "+entry a at=1005 badge=3 +entry b at=1200"));
    has_all(&out, &["for=org_alarms count=3"]);
    has_all(&t.at(1200), &["for=org_alarms count=0"]);
    let out = t.send("-application apps:org_alarms");
    has_all(&out, &["-app-badge badge-org_alarms"]);
}

#[test]
fn icons_that_are_only_there_while_the_app_runs() {
    let mut t = Test::new();
    t.send("+application apps:byo-busy running");
    let out = t.send("+widget-content app-byo-busy:c icon-of=byo-busy entries='+text n content=3'");
    has_all(&out, &["+live-icon live-byo-busy for=byo-busy"]);
    let out = t.send("-widget-content app-byo-busy:c");
    has_all(&out, &["-live-icon live-byo-busy"]);
}

#[test]
fn something_changed_while_it_runs() {
    let mut t = Test::new();
    t.place("busy.graph");
    let out = t.send("?expand 1 panel:board kind=widget-board place=p");
    // Nothing can be started for it.
    assert!(!out.contains("?start"), "{out}");
    let out = t.send("+widget-provider app-byo-busy:p name=busy version=0");
    has_all(&out, &["?timeline"]);
    let out = t.send(&answer(&out, "+text t content=1"));
    assert!(!out.contains("?timeline"));
    let out = t.send("+widget-provider app-byo-busy:p name=busy version=1");
    has_all(&out, &["?timeline"]);
    // It isn't ours to end.
    assert!(!t.at(5000).contains("?end"));
}
