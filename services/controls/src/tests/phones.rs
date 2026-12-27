//! What is different on a phone

use super::*;

const PHONE: &str = "+appearance settings:look device=phone";

fn on_a_phone() -> Test {
    let mut t = Test::new();
    t.send(PHONE);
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
    // None of it stays if this isn't a phone any more.
    has(&t.send("+appearance settings:look"), "-view app_-n-tabs");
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
    has(&out, "physics-spring");
    has_not(&out, "!select");
    // What is chosen there has a way back to it, which the app doesn't know about.
    t.send("!pointerdown 0 app_-i6-root button=0");
    let out = t.send("!pointerup 0 app_-i6-root button=0 seat=c:s");
    has(&out, "!select 0 app:l selected=6");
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
    has(&out, "translate-x-[");
    has(&t.send(&at("pointerup", 260.0)), "!back 0 app:n");
    // Not from anywhere else
    let mut t = on_a_phone();
    t.send("?expand 0 app:n kind=navigation-view showing=content");
    t.send("!resize 0 app_-n-root width=390 height=700");
    t.send(&at("pointerdown", 40.0));
    has_not(&t.send(&at("pointermove", 300.0)), "translate-x-[");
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
        "translate-x",
    );
    let out = finger(&mut t, "pointermove", 1, 160.0, 62.0);
    has(&out, "capture=true");
    has(&out, "+view app_-r1-do0 ");
    has(&out, "content=Flag");
    let out = finger(&mut t, "pointerup", 1, 160.0, 62.0);
    has(&out, "@view app_-r1-root translate-x=-148 ");
    has_not(&out, "!select");
    // Pressing another row only closes it.
    let out = finger(&mut t, "pointerdown", 2, 100.0, 100.0);
    has(&out, "@view app_-r1-root translate-x=0 ");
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
    has(&out, "translate-x=-390 ");
}

#[test]
fn up_and_down_does_not_swipe() {
    let mut t = on_a_phone();
    with_rows(&mut t, SWIPES);
    finger(&mut t, "pointerdown", 0, 300.0, 20.0);
    let out = finger(&mut t, "pointermove", 0, 285.0, 60.0);
    has_not(&out, "translate-x");
    let out = finger(&mut t, "pointermove", 0, 150.0, 60.0);
    has_not(&out, "translate-x");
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
fn nothing_can_be_swiped_with_a_mouse_on_a_desktop() {
    let mut t = Test::new();
    with_rows(&mut t, SWIPES);
    let send = |t: &mut Test, kind: &str, x: f64| {
        t.send(&format!(
            "!{kind} 0 app_-r0-root button=0 pointer-id=0 client-x={x} client-y=20"
        ))
    };
    has(&send(&mut t, "pointerdown", 300.0), "!select 0 app:l");
    has_not(&send(&mut t, "pointermove", 100.0), "translate-x");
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
    let out = t.send("+appearance settings:look");
    has(&out, "+view app_-s-option0 ");
    has(&out, "-view app_-s-choice");
    let out = t.send(PHONE);
    has(&out, "-view app_-s-option0");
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
fn a_toolbar_has_the_menus_of_the_app() {
    let mut t = on_a_phone();
    has_not(&t.send(BAR), "app_-bar-more");
    let out = t.send(MENUS);
    has(&out, "+button app_-bar-more icon=\"sf:ellipsis");
    t.send("?expand 3 controls:app_-bar-more kind=button variant=bubble");
    let out = t.send("!click 0 controls_-app_-bar-more-root seat=c:s");
    has(&out, "+popup app_-bar-over ");
    has(&out, "label=File type=menu from=app:file");
    // One that isn't at the top of the window doesn't.
    let out = t.send("?expand 4 app:b kind=toolbar class=w-full window=w");
    has_not(&out, "app_-b-more");
    has(&t.send("+appearance settings:look"), "-view app_-bar-end");
}

#[test]
fn a_toolbar_at_the_bottom() {
    let bar = "app:bar kind=toolbar place=bottom class=\"w-full h-safe-top-or-toolbar\"";
    let mut t = Test::new();
    let out = t.send(&format!("?expand 0 {bar}"));
    has(&out, "w-full h-safe-top-or-toolbar\"");
    has_not(&out, "order=");
    let out = t.send(PHONE);
    has(&out, "h-safe-bottom-offset-toolbar-sm pb-safe");
    has(&out, "order=1000000");
    has(&t.send("+appearance settings:look"), "~order");
}

#[test]
fn rows_of_settings_leave_space_for_labels() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:r kind=form-row label=Name");
    has(&out, "phone:@2xs:flex-wrap");
    has(&out, "phone:@2xs:min-w-2/5");
}
