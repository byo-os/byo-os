//! What is different on a phone

use super::*;

/// With a window that can be on a phone or a desktop. As the orchestrator does, it says so with each `?expand`, and asks
/// for all of it again if that changes.
struct Test {
    inner: super::Test,
    is_on_phone: bool,
    /// The ID and the props of what is there, in the order in which it came
    asked: Vec<(String, String)>,
}

impl Test {
    fn new() -> Self {
        Self {
            inner: super::Test::new(),
            is_on_phone: false,
            asked: Vec::new(),
        }
    }

    fn send(&mut self, payload: &str) -> String {
        let mut parts = payload.split("?expand ");
        let mut whole = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let mut words = part.splitn(3, ' ');
            let seq = words.next().unwrap();
            let id = words.next().unwrap().to_owned();
            let props = words.next().unwrap_or_default().trim_end().to_owned();
            whole += &self.request(seq, &id, &props);
            match self.asked.iter_mut().find(|(known, _)| *known == id) {
                Some(old) => old.1 = props,
                None => self.asked.push((id, props)),
            }
        }
        self.inner.send(&whole)
    }

    fn request(&self, seq: &str, id: &str, props: &str) -> String {
        let device = if self.is_on_phone { "device=phone" } else { "" };
        format!("?expand {seq} {id} {props} {device}\n")
    }

    /// The window is handed over.
    fn go_to_phone(&mut self, is_on_phone: bool) -> String {
        self.is_on_phone = is_on_phone;
        let all: String = (self.asked.iter())
            .map(|(id, props)| self.request("90", id, props))
            .collect();
        self.inner.send(&all)
    }
}

fn on_a_phone() -> Test {
    let mut t = Test::new();
    t.is_on_phone = true;
    t
}

/// An app with a sidebar that has `count` entries, and the content next to it
fn with_sources(props: &str, count: usize) -> (Test, String) {
    let mut t = on_a_phone();
    t.send(&format!(
        "?expand 0 app:n kind=navigation-view showing=content {props}"
    ));
    t.send("!resize 0 app_-n-root width=390 height=700");
    let list = format!("app:l kind=source-list in=app:n count={count} selected=1");
    let mut out = t.send(&format!("?expand 1 {list}"));
    for i in 0..count {
        let look = match i {
            0 => "heading label=Places".to_owned(),
            2 => "label=L2 icon=x count=7".to_owned(),
            i => format!("label=L{i} icon=x"),
        };
        out = t.send(&format!(
            "?expand {} app:i{i} kind=source-item in=app:l index={i} {look}",
            i + 2
        ));
    }
    (t, out)
}

#[test]
fn a_sidebar_becomes_tabs() {
    let (mut t, out) = with_sources("compact=tabs", 4);
    has(&out, "+view app_-n-tabs ");
    has(&out, "+view app_-n-tab1 ");
    has(&out, "skin-bottom-bar-item skin-bottom-bar-item-selected");
    // Not the heading, and there is no need for More
    has_not(&out, "+view app_-n-tab0 ");
    has_not(&out, "app_-n-tabmore");
    // It is the same as in the list.
    let out = t.send("!click 0 app_-n-tab2 seat=c:s");
    has(&out, "!select 0 app:l selected=2 current=2 seat=c:s");
    // The app shows something else, or calls it something else.
    let out = t.send("?expand 9 app:i2 kind=source-item in=app:l index=2 label=New icon=y");
    has(&out, "content=New");
    // None of it stays if this isn't on a phone any more.
    has(&t.go_to_phone(false), "-view app_-n-tabs");
}

/// Only the tabs, as Android has no widget for all of it
#[test]
fn tabs_of_the_platform_stay() {
    let mut t = on_a_phone();
    t.send("+native-widgets host:w types=\"button tab-bar\"");
    let view = "kind=navigation-view compact=tabs showing=content";
    t.send(&format!("?expand 0 app:n {view}"));
    t.send("!resize 0 app_-n-root width=390 height=700");
    t.send("?expand 1 app:l kind=source-list in=app:n count=2 selected=1");
    t.send("?expand 2 app:i0 kind=source-item in=app:l index=0 label=A");
    let out = t.send("?expand 3 app:i1 kind=source-item in=app:l index=1 label=B");
    has(&out, "+native app_-n-tabs ");
    // The app has another title for it, such as while someone searches.
    let out = t.send(&format!("?expand 4 app:n {view} title=Results"));
    has(&out, "+native app_-n-tabs ");
    has_not(&out, "skin-bottom-bar");
}

#[test]
fn nothing_is_selected_in_a_list_that_is_a_page() {
    let (mut t, _) = with_sources("", 4);
    let out = t.send("?expand 9 app:i1 kind=source-item in=app:l index=1 label=New");
    has_not(&out, "skin-side-item-selected");
    // It is next to the list again.
    let out = t.go_to_phone(false);
    has(&out, "skin-side-item-selected");
}

#[test]
fn only_some_apps_have_tabs() {
    let (mut t, out) = with_sources("", 4);
    has_not(&out, "app_-n-tabs");
    // People can choose it for all, or for one.
    let out = t.send("!change 0 sides_-tabs value=tabs");
    has(&out, "+view app_-n-tabs ");
    let out = t.send("!change 1 sides_-tabs value=\"tabs app=pages\"");
    has(&out, "-view app_-n-tabs");
    // Not if there are too many
    let (_, out) = with_sources("compact=auto", 8);
    has_not(&out, "app_-n-tabs");
    // Without a list, it has pages.
    let mut t = on_a_phone();
    t.send("?expand 0 app:n kind=navigation-view compact=tabs");
    let out = t.send("!resize 0 app_-n-root width=390 height=700");
    has_not(&out, "app_-n-tabs");
}

#[test]
fn more_has_the_rest() {
    let (mut t, out) = with_sources("compact=tabs", 8);
    has(&out, "+view app_-n-tab4 ");
    has_not(&out, "+view app_-n-tab5 ");
    has(&out, "+view app_-n-tabmore ");
    let out = t.send("!click 0 app_-n-tabmore seat=c:s");
    has(&out, "+text app_-n-tabmore-label content=More");
    // It is a tab like the others, and what comes from it slides in.
    has_not(&out, "physics-spring");
    has_not(&out, "!select");
    // What is chosen there has a way back to it, which the app doesn't know about.
    t.send("!pointerdown 0 app_-i6-root button=0");
    let out = t.send("!pointerup 0 app_-i6-root button=0 seat=c:s");
    has(&out, "!select 0 app:l selected=6");
    has(&out, "physics-spring");
    let out = t.send("!press 0 app_-n-back seat=c:s");
    has(&out, "physics-spring");
    has_not(&out, "!back");
}

#[test]
fn swiping_from_the_edge_of_the_screen() {
    let mut t = on_a_phone();
    t.send("?expand 0 app:n kind=navigation-view showing=content");
    t.send("!resize 0 app_-n-root width=390 height=700");
    let at = |kind: &str, x: f64| {
        format!("!{kind} 0 app_-n-root pointer-id=0 button=0 client-x={x} client-y=300 x={x}")
    };
    t.send(&at("pointerdown", 10.0));
    t.send(&at("pointermove", 30.0));
    let out = t.send(&at("pointermove", 260.0));
    has(&out, "translate-start-[");
    has(&t.send(&at("pointerup", 260.0)), "!back 0 app:n");
    // The edge is that of its screen, which is somewhere else if there is a monitor.
    let mut t = on_a_phone();
    t.send("?expand 0 app:n kind=navigation-view showing=content");
    t.send("!resize 0 app_-n-root width=390 height=700");
    t.send("+screen c:big x=0 y=0 width=1920 height=1080 main");
    t.send("+screen c:phone x=5000 y=0 width=390 height=844 device=phone");
    t.send(&at("pointerdown", 5010.0));
    t.send(&at("pointermove", 5030.0));
    has(&t.send(&at("pointermove", 5260.0)), "translate-start-[");
    // Not from anywhere else
    let mut t = on_a_phone();
    t.send("?expand 0 app:n kind=navigation-view showing=content");
    t.send("!resize 0 app_-n-root width=390 height=700");
    t.send(&at("pointerdown", 40.0));
    has_not(&t.send(&at("pointermove", 300.0)), "translate-start-[");
}

const SWIPES: &str = "swipe=\"delete=Delete,sf:trash,danger\nflag=Flag,sf:flag\"";

fn with_rows(t: &mut Test, props: &str) {
    t.send(&format!(
        "?expand 0 app:l kind=list-view count=3 item-height=40 {props}"
    ));
    t.send("?expand 1 controls:app_-l-scroll kind=scroll-view");
    t.send("!resize 0 controls_-app_-l-scroll-viewport width=390 height=400");
    for i in 0..3 {
        t.send(&format!(
            "?expand {} app:r{i} kind=list-item in=app:l index={i}",
            i + 2
        ));
    }
}

fn finger(t: &mut Test, kind: &str, row: usize, x: f64, y: f64) -> String {
    let more = format!("pointer-id=5 pointer-type=touch client-x={x} client-y={y} seat=c:s");
    t.send(&format!("!{kind} 0 app_-r{row}-root button=0 {more}"))
}

#[test]
fn swiping_a_row() {
    let mut t = on_a_phone();
    with_rows(&mut t, SWIPES);
    finger(&mut t, "pointerdown", 1, 300.0, 60.0);
    // It isn't clear yet what this is.
    has_not(
        &finger(&mut t, "pointermove", 1, 296.0, 60.0),
        "translate-start",
    );
    let out = finger(&mut t, "pointermove", 1, 160.0, 62.0);
    has(&out, "capture=true");
    has(&out, "+view app_-r1-do0 ");
    has(&out, "content=Flag");
    let out = finger(&mut t, "pointerup", 1, 160.0, 62.0);
    has(&out, "@view app_-r1-root translate-start=-148 ");
    has_not(&out, "!select");
    // Pressing another row only closes it.
    let out = finger(&mut t, "pointerdown", 2, 100.0, 100.0);
    has(&out, "@view app_-r1-root translate-start=0 ");
    has_not(&finger(&mut t, "pointerup", 2, 100.0, 100.0), "!select");
    has(&t.send("!fire 0 app_-r1-swiped"), "-view app_-r1-swipes");
}

#[test]
fn buttons_of_a_row_and_long_swipes() {
    let mut t = on_a_phone();
    with_rows(&mut t, SWIPES);
    finger(&mut t, "pointerdown", 0, 300.0, 20.0);
    finger(&mut t, "pointermove", 0, 150.0, 20.0);
    finger(&mut t, "pointerup", 0, 150.0, 20.0);
    let out = t.send("!click 0 app_-r0-do1 seat=c:s");
    has(&out, "!press 0 app:l action=flag index=0 seat=c:s");
    t.send("!fire 0 app_-r0-swiped");
    // Far enough for the first one
    finger(&mut t, "pointerdown", 1, 380.0, 60.0);
    finger(&mut t, "pointermove", 1, 40.0, 60.0);
    let out = finger(&mut t, "pointerup", 1, 40.0, 60.0);
    has(&out, "!press 1 app:l action=delete index=1 seat=c:s");
    has(&out, "translate-start=-378 ");
}

#[test]
fn up_and_down_does_not_swipe() {
    let mut t = on_a_phone();
    with_rows(&mut t, SWIPES);
    finger(&mut t, "pointerdown", 0, 300.0, 20.0);
    let out = finger(&mut t, "pointermove", 0, 285.0, 60.0);
    has_not(&out, "translate-start");
    let out = finger(&mut t, "pointermove", 0, 150.0, 60.0);
    has_not(&out, "translate-start");
}

#[test]
fn rows_are_chosen_when_the_finger_is_lifted() {
    let mut t = on_a_phone();
    with_rows(&mut t, "tap=open");
    has_not(&finger(&mut t, "pointerdown", 1, 300.0, 60.0), "!select");
    let out = finger(&mut t, "pointerup", 1, 300.0, 60.0);
    has(&out, "!select 0 app:l");
    has(&out, "!open 0 app:l");
    // It only wanted to scroll.
    finger(&mut t, "pointerdown", 2, 300.0, 100.0);
    finger(&mut t, "pointercancel", 2, 300.0, 100.0);
    has_not(&finger(&mut t, "pointerup", 2, 300.0, 100.0), "!select");
}

#[test]
fn each_object_has_its_own_device() {
    let mut t = Test::new();
    let ask = |seq: u32, id: &str, device: &str| {
        format!("?expand {seq} app:{id} kind=toolbar place=bottom class=h-12 {device}")
    };
    // The same app has a window on a phone, and one on a monitor.
    let out = t.send(&ask(0, "a", "device=phone"));
    has(&out, "h-safe-bottom-offset-toolbar-sm pb-safe");
    let out = t.send(&ask(1, "b", ""));
    has_not(&out, "h-safe-bottom-offset-toolbar-sm");
    // They swap places.
    has_not(&t.send(&ask(2, "a", "")), "h-safe-bottom-offset-toolbar-sm");
    let out = t.send(&ask(3, "b", "device=phone"));
    has(&out, "h-safe-bottom-offset-toolbar-sm");
    // What the main screen is doesn't matter, and names that nobody knows are desktops.
    let out = t.send("+appearance settings:look device=phone");
    has_not(&out, "h-safe-bottom-offset-toolbar-sm");
    let out = t.send(&ask(4, "b", "device=toaster"));
    has_not(&out, "h-safe-bottom-offset-toolbar-sm");
    let out = t.send(&ask(5, "b", "device=watch"));
    has(&out, "h-safe-bottom-offset-toolbar-sm");
}

#[test]
fn rows_that_are_asked_for_before_their_list_go_along() {
    let mut t = Test::new();
    with_rows(&mut t, "tap=open");
    let mouse = |t: &mut Test, kind: &str, row: usize| {
        t.send(&format!(
            "!{kind} 0 app_-r{row}-root button=0 pointer-id=0 client-x=300 client-y=60"
        ))
    };
    has(&mouse(&mut t, "pointerdown", 1), "!select 0 app:l");
    mouse(&mut t, "pointerup", 1);
    t.asked.reverse();
    t.go_to_phone(true);
    // Now it is a finger, which may want to scroll.
    has_not(&mouse(&mut t, "pointerdown", 1), "!select");
    mouse(&mut t, "pointerup", 1);
    t.asked.reverse();
    t.go_to_phone(false);
    has(&mouse(&mut t, "pointerdown", 2), "!select");
}

#[test]
fn nothing_can_be_swiped_with_a_mouse_on_a_desktop() {
    let mut t = Test::new();
    with_rows(&mut t, SWIPES);
    let send = |t: &mut Test, kind: &str, x: f64| {
        t.send(&format!(
            "!{kind} 0 app_-r0-root button=0 pointer-id=0 client-x={x} client-y=20"
        ))
    };
    has(&send(&mut t, "pointerdown", 300.0), "!select 0 app:l");
    has_not(&send(&mut t, "pointermove", 100.0), "translate-start");
}

#[test]
fn tables_are_folded() {
    let table = "columns=\"name=Name 240\nsize=Size 90\nkind=Kind 120\nx=X 80\"";
    let mut t = on_a_phone();
    with_rows(&mut t, table);
    let out = t.send("?expand 9 app:r0 kind=list-item in=app:l index=0");
    has(&out, "flex-row flex-wrap skin-list-item");
    has(&out, "height=60");
    has(&out, "+view app_-r0-c3 class=hidden");
    has(
        &t.send(&format!("?expand 10 app:l kind=list-view count=3 {table}")),
        "+view app_-l-head class=hidden",
    );
    // There is enough space if it is on its side.
    let out = t.send("!resize 1 controls_-app_-l-scroll-viewport width=844 height=300");
    has(&out, "@view app_-l-head class=\"relative w-full");
    has(&out, "@view app_-r0-c0 class=\"h-full");
}

#[test]
fn pulling_looks_for_something_new() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:s kind=scroll-view refreshes");
    has(&out, "+view app_-s-pull ");
    t.send("!resize 0 app_-s-viewport width=100 height=100 content-width=100 content-height=1000");
    let pull = |phase: &str, far: f64| {
        format!(
            "!scroll 0 app_-s-viewport phase={phase} delta-y=5 scroll-y=0 scroll-overflow-y={far} \
             content-height=1000 content-width=100 viewport-height=100 viewport-width=100 seat=c:s"
        )
    };
    let out = t.send(&pull("move", -90.0));
    has(&out, "@view app_-s-pull-sign ");
    let out = t.send(&pull("end", -90.0));
    has(&out, "!refresh 0 app:s seat=c:s");
    has(&out, "@view app_-s-pull height=48");
    // It isn't busy, so that is all.
    has(
        &t.send("!fire 0 app_-s-pulled"),
        "@view app_-s-pull height=0",
    );
}

#[test]
fn options_that_are_too_wide_are_in_a_menu() {
    let wide = "options=\"a=Automatic\nb=Always Show\nc=Never Show\nd=While Scrolling\"";
    let mut t = on_a_phone();
    let out = t.send(&format!("?expand 0 app:s kind=segmented value=b {wide}"));
    has(&out, "skin-select");
    has(&out, "content=\"Always Show\"");
    has_not(&out, "app_-s-option0");
    let out = t.send("!pointerdown 0 app_-s-root button=0 seat=c:s");
    has(&out, "+popup app_-s-menu at=app_-s-root");
    has(&out, "+menu-item app_-s-pick2 label=\"Never Show\"");
    let out = t.send("!activate 0 app_-s-pick2 seat=c:s");
    has(&out, "!change 0 app:s value=c seat=c:s");
    has(&t.send("!close 0 app_-s-menu"), "-popup app_-s-menu");
    // On a desktop, all of them are next to each other.
    let out = t.go_to_phone(false);
    has(&out, "+view app_-s-option0 ");
    has_not(&out, "+view app_-s-choice");
    let out = t.go_to_phone(true);
    has_not(&out, "+view app_-s-option0");
    // The same for tabs, whose pages stay.
    let out = t.send(&format!("?expand 1 app:t kind=tabs {wide}"));
    has(&out, "+view app_-t-bar ");
    has(&out, "+view app_-t-page3 ");
    has_not(&out, "app_-t-option0");
    // Short ones stay as they are.
    let out = t.send("?expand 2 app:u kind=segmented options=\"d=Day\nw=Week\"");
    has(&out, "+view app_-u-option1 ");
}

const BAR: &str = "?expand 0 app:bar kind=toolbar window=w class=\"h-safe-top-or-toolbar w-full\"
    ?expand 1 app:title kind=toolbar-item in=app:bar label=Title flexible always
    ?expand 2 app:new kind=button in=app:bar label=New icon=x";

const MENUS: &str = "+window-info windows:i window=app:w app-id=app active
    +menu app:m window=w { +menu-item app:file label=File { +menu-item app:o label=Open } }";

#[test]
fn a_toolbar_only_has_more_for_what_does_not_fit() {
    let mut t = on_a_phone();
    has_not(&t.send(BAR), "app_-bar-more");
    // The menus of the app are at the top of the screen.
    has_not(&t.send(MENUS), "app_-bar-more");
    t.send("?expand 3 app:bold kind=button in=app:bar label=Bold icon=sf:bold pressed");
    t.send("?expand 4 app:off kind=button in=app:bar label=Off icon=sf:x disabled");
    let widths = "!resize 0 app_-title-root width=120 !resize 0 app_-new-root width=38
        !resize 0 app_-bold-root width=38 !resize 0 app_-off-root width=38";
    has_not(&t.send(widths), "app_-bar-more");
    let out = t.send("!resize 0 app_-bar-row width=230");
    has(&out, "+button app_-bar-more icon=\"sf:ellipsis");
    has(&out, "opens-menu");
    let button = "controls:app_-bar-more kind=button variant=bubble icon=sf:ellipsis opens-menu";
    has(&t.send(&format!("?expand 5 {button}")), "touch-action=none");
    // The menu is there before the finger is lifted, and doesn't come again after that.
    let at = "client-x=350 client-y=70 seat=c:s";
    let root = "controls_-app_-bar-more-root";
    let out = t.send(&format!("!pointerdown 0 {root} button=0 {at}"));
    has(&out, "!ack pointerdown 0 handled=true");
    has(&out, "+popup app_-bar-over at=app_-bar-end seat=c:s");
    has(&out, "label=Bold icon=sf:bold accent type=checkbox checked");
    has(&out, "label=Off disabled icon=sf:x accent");
    has_not(&out, "label=File");
    has_not(&out, "separator");
    has_not(&t.send(&format!("!click 0 {root} {at}")), "+popup");
    t.send("!close 0 app_-bar-over reason=dismissed");
    // With the keyboard
    has(&t.send(&format!("!click 1 {root} seat=c:s")), "+popup");
    has_not(&t.go_to_phone(false), "+view app_-bar-end");
}

#[test]
fn buttons_with_menus_open_them_at_once() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:b kind=button label=Options opens-menu");
    has(&out, "touch-action=none");
    let out = t.send("!pointerdown 0 app_-b-root button=0 client-x=5 seat=c:s");
    has(&out, "!press 0 app:b seat=c:s");
    has_not(&t.send("!pointerup 0 app_-b-root button=0"), "!press");
    has_not(&t.send("!click 0 app_-b-root client-x=5"), "!press");
    has(&t.send("!click 1 app_-b-root seat=c:s"), "!press 1 app:b");
}

#[test]
fn a_toolbar_at_the_bottom() {
    let bar = "app:bar kind=toolbar place=bottom class=\"w-full h-safe-top-or-toolbar\"";
    let mut t = Test::new();
    let out = t.send(&format!("?expand 0 {bar}"));
    has(&out, "w-full h-safe-top-or-toolbar\"");
    has_not(&out, "order=");
    let out = t.go_to_phone(true);
    has(&out, "h-safe-bottom-offset-toolbar-sm pb-safe");
    has(&out, "order=1000000");
    has_not(&t.go_to_phone(false), "order=1000000");
}

#[test]
fn rows_of_settings_leave_space_for_labels() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:r kind=form-row label=Name");
    has(&out, "phone:@2xs:flex-wrap");
    has(&out, "phone:@2xs:min-w-2/5");
}

/// A toolbar above two views, of which the second one is in the content of the first
fn with_toolbar(props: &str) -> Test {
    let mut t = on_a_phone();
    t.send(BAR);
    t.send(&format!(
        "?expand 3 app:n kind=navigation-view toolbar=bar title=Lisbon sidebar-title=Places {props}"
    ));
    t
}

#[test]
fn a_toolbar_has_the_title_and_the_way_back() {
    let mut t = with_toolbar("showing=sidebar");
    t.send("!resize 0 app_-n-root width=390 height=700");
    let out = t.send(
        "?expand 4 app:n kind=navigation-view toolbar=bar title=Lisbon sidebar-title=Places \
         showing=content",
    );
    // There is no other row for that.
    has_not(&out, "app_-n-title");
    has(&out, "+view app_-bar-start class=shrink-0 order=-1");
    has(&out, "+button app_-bar-goback icon=\"sf:chevron.left");
    has(&out, "+text app_-bar-heading content=Lisbon");
    t.send(
        "?expand 5 controls:app_-bar-goback kind=button variant=bubble goes-back icon=sf:arrow.left",
    );
    let out = t.send("!click 0 controls_-app_-bar-goback-root seat=c:s");
    has(&out, "!back 0 app:n seat=c:s");
    let out = t.send(
        "?expand 6 app:n kind=navigation-view toolbar=bar title=Lisbon sidebar-title=Places \
         showing=sidebar",
    );
    has(&out, "-view app_-bar-start");
    has(&out, "+text app_-bar-heading content=Places");
    // With space for both, nothing is there.
    let out = t.send("!resize 1 app_-n-root width=900 height=700");
    has(&out, "-text app_-bar-heading");
}

const FIELD: &str = "?expand 7 app:search kind=toolbar-item in=app:bar label=Search field";
const UNFOLD: &str = "!click 0 controls_-app_-search-unfold-root seat=c:s";

/// The same in a window that is as narrow as a phone
fn with_title(props: &str) -> Test {
    let mut t = with_toolbar(props);
    t.send("!resize 0 app_-n-root width=390 height=700");
    t
}

/// With a field to search in, and the buttons that the daemon has there
fn with_field(props: &str) -> Test {
    let mut t = with_title(props);
    t.send(FIELD);
    for (id, more) in [
        ("bar-goback", "goes-back icon=sf:chevron.left"),
        ("search-unfold", "unfolds icon=sf:magnifyingglass"),
    ] {
        t.send(&format!(
            "?expand 8 controls:app_-{id} kind=button variant=bubble {more}"
        ));
    }
    t
}

#[test]
fn a_field_next_to_a_title_is_a_button() {
    let mut t = with_title("showing=content");
    let out = t.send(FIELD);
    has(&out, "+button app_-search-unfold icon=\"sf:magnifyingglass");
    has(&out, "label=Search");
    has(&out, "@view app_-search-look class=hidden");
    has_not(&out, "selected");
    // Only the app knows whether something is in it. It is a button right away then.
    let out = t.send(&format!("{FIELD} selected"));
    has(&out, "+view app_-search-look class=hidden");
    has(&out, "+button app_-search-unfold ");
    has(&out, " selected");
    has_not(&t.go_to_phone(false), "+button app_-search-unfold");

    // Without a title, there is space for it.
    let mut t = on_a_phone();
    t.send(BAR);
    has_not(&t.send(FIELD), "app_-search-unfold");
    // One that is flexible gets smaller by itself.
    let mut t = with_title("showing=content");
    let out = t.send(&format!("{FIELD} flexible"));
    has_not(&out, "app_-search-unfold");
}

#[test]
fn fields_are_all_there_while_a_toolbar_is_changed() {
    let mut t = with_field("showing=content");
    t.send("?expand 0 app:bar kind=toolbar window=w name=org.a");
    let out = t.send(".customize app:bar seat=c:s");
    has(&out, "-button app_-search-unfold");
    has_not(&out, "@view app_-search-look class=hidden");
    let out = t.send("!close 0 bars_-window");
    has(&out, "+button app_-search-unfold ");
}

#[test]
fn a_field_has_the_whole_toolbar_once_someone_wants_it() {
    let mut t = with_field("showing=content");
    let out = t.send(UNFOLD);
    has(&out, "-button app_-search-unfold");
    has(
        &out,
        "@view app_-search-root class=\"flex-col flex-1 min-w-0\"",
    );
    has(&out, "-text app_-bar-heading");
    has(&out, "@view app_-title-root class=hidden");
    has(&out, ".focus app_-search-root seat=c:s inside");
    // That is there already.
    has_not(&out, "app_-bar-goback");
    // One only goes back to the title.
    let back = "!click 0 controls_-app_-bar-goback-root seat=c:s";
    let out = t.send(back);
    has_not(&out, "!back");
    has(&out, ".blur app_-search-root seat=c:s inside");
    has(&out, "+button app_-search-unfold ");
    has(&out, "+text app_-bar-heading content=Lisbon");
    has(&t.send(back), "!back 0 app:n");
}

#[test]
fn there_is_a_way_back_from_a_field_on_the_first_page() {
    let mut t = with_field("showing=sidebar");
    has(&t.send(UNFOLD), "+button app_-bar-goback ");
    let out = t.send("!click 0 controls_-app_-bar-goback-root");
    has_not(&out, "!back");
    has(&out, "-view app_-bar-start");
    has(&out, "+text app_-bar-heading content=Places");
}

#[test]
fn the_platform_goes_back_from_a_field() {
    let mut t = on_a_phone();
    t.send("+native-widgets host:w types=\"button toolbar toolbar-title\"");
    t.send("?expand 0 app:bar kind=toolbar window=w");
    t.send("?expand 1 app:n kind=navigation-view toolbar=bar title=Lisbon showing=content");
    t.send("!resize 0 app_-n-root width=390 height=700");
    t.send(FIELD);
    let button = "?expand 8 controls:app_-search-unfold kind=button variant=bubble unfolds icon=x";
    has(&t.send(button), "+native controls_-app_-search-unfold-root");
    let out = t.send("!press 0 controls_-app_-search-unfold-root seat=c:s");
    has(&out, "@native app_-bar-root ~title back");
    let out = t.send("!back 0 app_-bar-root seat=c:s");
    has(&out, "handled=true");
    has_not(&out, "!back");
    has(&out, "title=Lisbon back");
    has(&t.send("!back 1 app_-bar-root"), "!back 0 app:n");
}

#[test]
fn another_page_folds_a_field() {
    let page = |title: &str| {
        format!(
            "?expand 9 app:n kind=navigation-view toolbar=bar title={title} sidebar-title=Places \
             showing=content"
        )
    };
    let mut t = with_field("showing=content");
    t.send(UNFOLD);
    // That is because of what someone types.
    has_not(&t.send(&page("Results")), "app_-search-unfold");
    t.send("!blur 0 app_-search-root target=text:app_-find-root");
    let out = t.send(&page("Porto"));
    has(&out, "+button app_-search-unfold ");
    has(&out, "+text app_-bar-heading content=Porto");
}

/// With a key or a swipe, which don't go to the toolbar, and while the field still has the focus
#[test]
fn leaving_a_page_folds_a_field() {
    let mut t = with_field("showing=content");
    t.send(UNFOLD);
    let out = t.send("!keydown 0 app_-n-root key=BrowserBack seat=c:s");
    has(&out, "!back 0 app:n seat=c:s");
    has(&out, ".blur app_-search-root");
    has(&out, "+button app_-search-unfold ");
}

#[test]
fn a_field_that_gets_the_focus_from_an_app_unfolds() {
    let mut t = with_field("showing=content");
    let out = t.send("!focus 0 app_-search-root target=text:app_-find-root seat=c:s");
    has(&out, "-button app_-search-unfold");
    // It has the focus already.
    has_not(&out, ".focus");
}

#[test]
fn only_the_button_of_a_field_needs_space() {
    let mut t = with_field("showing=content");
    let widths = "!resize 0 app_-title-root width=120 !resize 0 app_-new-root width=38";
    t.send(widths);
    // 54 for “Lisbon”, which has 62, 120, 38 and 38, and three times 8 between them
    has_not(&t.send("!resize 0 app_-bar-row width=282"), "app_-bar-more");
    // How wide the field is while it has everything says nothing.
    t.send(UNFOLD);
    t.send("!resize 1 app_-search-root width=282");
    let out = t.send("!click 0 controls_-app_-bar-goback-root");
    has_not(&out, "app_-bar-more");
    has(
        &t.send("!resize 1 app_-bar-row width=270"),
        "+button app_-bar-more ",
    );
}

#[test]
fn the_button_of_the_sidebar_is_before_the_title() {
    let mut t = on_a_phone();
    t.send("?expand 0 app:bar kind=toolbar window=w");
    let out = t.send(
        "?expand 8 app:side kind=button in=app:bar name=sidebar toggles=n icon=sf:sidebar.left",
    );
    has(&out, "order=-2");
    has_not(
        &t.send("?expand 9 app:other kind=button in=app:bar name=other"),
        "order=",
    );
}

/// One goes back to the sidebar then, so there is nothing to open.
#[test]
fn no_button_for_a_sidebar_that_is_a_page() {
    let mut t = with_toolbar("showing=content");
    let out = t.send(
        "?expand 8 app:side kind=button in=app:bar name=sidebar toggles=n icon=sf:sidebar.left",
    );
    has(&out, "shrink-0 hidden\"");
    t.send("!resize 0 app_-n-root width=390 height=700");
    let out = t.send("!resize 1 app_-n-root width=900 height=700");
    has(&out, "app_-side-root");
    has_not(&out, "hidden\"");
}

#[test]
fn the_innermost_page_is_in_the_toolbar() {
    let mut t = with_toolbar("showing=content");
    let inner = "app:i kind=navigation-view in=app:n toolbar=bar title=Item sidebar-title=Work";
    let out = t.send(&format!("?expand 4 {inner} panes=sidebar"));
    // The list of the inner one, from which the outer one goes back
    has(&out, "+text app_-bar-heading content=Work");
    t.send(
        "?expand 5 controls:app_-bar-goback kind=button variant=bubble goes-back icon=sf:arrow.left",
    );
    let click = "!click 0 controls_-app_-bar-goback-root";
    has(&t.send(click), "!back 0 app:n");
    let out = t.send(&format!("?expand 6 {inner} panes=content"));
    has(&out, "+text app_-bar-heading content=Item");
    has(&t.send(click), "!back 1 app:i");
    // One in the sidebar can't be seen while the content is there.
    let out = t.send(&format!("?expand 7 {inner} panes=content inside=sidebar"));
    has(&out, "+text app_-bar-heading content=Lisbon");
}

#[test]
fn tabs_for_apps_that_know_what_there_is_space_for() {
    let (mut t, out) = with_sources("compact=tabs panes=sidebar", 4);
    has(&out, "+view app_-n-tabs ");
    // The first one has a tab, so that is what one starts with.
    has(&out, "!select 0 app:l selected=1");
    let out = t.send("?expand 9 app:n kind=navigation-view compact=tabs panes=content");
    has(&out, "+view app_-n-tab1 ");
    // Not for the same list twice
    let out = t.send("?expand 10 app:i kind=navigation-view in=app:n compact=tabs panes=content");
    has_not(&out, "app_-i-tabs");
}

#[test]
fn more_is_up_to_apps_that_know_what_there_is_space_for() {
    let (mut t, _) = with_sources("compact=tabs panes=content", 8);
    let out = t.send("!click 0 app_-n-tabmore seat=c:s");
    has(&out, "!back 0 app:n seat=c:s");
    let out = t.send("?expand 9 app:n kind=navigation-view compact=tabs panes=sidebar");
    has(&out, "+view app_-n-tabmore ");
    has_not(&t.send("!click 1 app_-n-tabmore seat=c:s"), "!back");
}

#[test]
fn tabs_can_be_chosen_by_app_id() {
    let (mut t, out) = with_sources("name=org.a.Mail/lists", 4);
    has_not(&out, "app_-n-tabs");
    let out = t.send("!change 0 sides_-tabs value=\"org.a.Mail=tabs\"");
    has(&out, "+view app_-n-tabs ");
}

#[test]
fn navigation_without_a_name_has_the_app_id_of_its_window() {
    let (mut t, _) = with_sources("", 4);
    t.send("+window-info windows:i window=app:w app-id=org.a.Mail");
    let out = t.send("!change 0 sides_-tabs value=\"org.a.Mail=tabs\"");
    has(&out, "+view app_-n-tabs ");
}

#[test]
fn alerts_with_a_way_out_can_be_pulled_down() {
    let ask = |buttons: &str| {
        let mut t = on_a_phone();
        t.send(&format!(
            "?expand 0 app:ask kind=alert title=Hm parent=w {buttons}"
        ));
        t.send("!resize 0 app_-ask-al-try-column width=260 height=60");
        t.send("!resize 1 app_-ask-al-try-row width=200 height=28")
    };
    has_not(&ask(""), "closable");
    has_not(&ask("buttons=\"go=Go\ncancel=Cancel\""), "closable");
    has_not(&ask("buttons=\"go=Go\nno=No\" cancel=no"), "closable");
    has(&ask("buttons=\"go=Go\nno=No\""), "closable=false");
}

/// A list with 26 letters, of which each has ten items of 20 pixels
fn with_letters(t: &mut Test, props: &str) -> String {
    let lines: Vec<String> = ('A'..='Z')
        .enumerate()
        .map(|(i, c)| format!("{} {c}", i * 10))
        .collect();
    let sections = lines.join("\n");
    t.send(&format!(
        "?expand 0 app:l kind=list-view count=260 item-height=20 class=p-0 sections=\"{sections}\" {props}"
    ));
    t.send("?expand 1 controls:app_-l-scroll kind=scroll-view");
    t.send("!resize 0 controls_-app_-l-scroll-viewport width=390 height=400")
}

#[test]
fn a_finger_along_the_letters() {
    let mut t = on_a_phone();
    let out = with_letters(&mut t, "");
    has(&out, "+view app_-l-strip ");
    has(&out, "+text app_-l-s25-t content=Z");
    has(&out, "pe-5");
    // The first one begins in the middle, 18 pixels down.
    let out = t.send("!pointerdown 0 app_-l-strip y=40 pointer-type=touch");
    has(&out, "handled=true capture=true");
    let view = "controls_-app_-l-scroll-viewport";
    has(&out, &format!(".scroll-to {view} y=200"));
    has(&out, "+view app_-l-large ");
    has(&out, "content=B");
    // The same letter again
    let out = t.send("!pointermove 0 app_-l-strip y=42");
    has_not(&out, ".scroll-to");
    has(&out, "+view app_-l-large ");
    // Nobody gets further than to the end.
    let out = t.send("!pointermove 1 app_-l-strip y=900");
    has(&out, &format!(".scroll-to {view} y=4800"));
    has(&out, "content=Z");
    let out = t.send("!pointerup 0 app_-l-strip y=900");
    has(&out, "-view app_-l-large");
    has_not(&out, "!select");
    // Something covers the end of the list, so there is less space.
    let out = t.send("!resize 1 app_-l-strip width=20 height=200");
    has(&out, "-view app_-l-s25");
    has(&out, "+view app_-l-s1-d ");
    // While someone searches
    let out = t.send("?expand 5 app:l kind=list-view count=260 item-height=20 sections=\"\"");
    has_not(&out, "app_-l-strip");
    has_not(&out, "pe-5");
}

#[test]
fn letters_are_only_there_where_someone_wants_them() {
    let mut t = Test::new();
    has_not(&with_letters(&mut t, ""), "app_-l-strip");
    // Someone has a touchscreen.
    t.send("?expand 6 app:i kind=list-item in=app:l index=0");
    let out = t.send("!pointerdown 0 app_-i-root pointer-type=touch");
    has(&out, "+view app_-l-strip ");

    let out = with_letters(&mut Test::new(), "letters=always");
    has(&out, "+view app_-l-strip ");
    let mut t = on_a_phone();
    has_not(&with_letters(&mut t, "letters=never"), "app_-l-strip");
    // All of it can be seen.
    let mut t = on_a_phone();
    with_letters(&mut t, "");
    let out = t.send("!resize 1 controls_-app_-l-scroll-viewport width=390 height=6000");
    has(&out, "-view app_-l-letters");
}

#[test]
fn keys_go_from_letter_to_letter() {
    let mut t = Test::new();
    with_letters(&mut t, "headings");
    // Not to the headings
    let out = t.send("!keydown 0 app_-l-root key=ArrowDown");
    has(&out, "selected=1 current=1");
    let out = t.send("!keydown 1 app_-l-root key=ArrowDown mod-alt");
    has(&out, "selected=11 current=11");
    has(&out, "y=200");
    let out = t.send("!keydown 2 app_-l-root key=ArrowUp");
    has(&out, "selected=9 current=9");
    let out = t.send("!keydown 3 app_-l-root key=ArrowDown");
    has(&out, "selected=11 current=11");
    let out = t.send("!keydown 4 app_-l-root key=ArrowUp mod-alt");
    has(&out, "selected=1 current=1");
    let out = t.send("!keydown 5 app_-l-root key=ArrowUp");
    has(&out, "handled=true");
    has_not(&out, "!select");
}
