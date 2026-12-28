use super::*;

const ROOT: &str = "panel_dictionary_-p1-root";

/// Have a panel next to a word at 100, 100.
fn open(t: &mut Test, props: &str) -> String {
    t.2 += 1;
    let seq = t.2;
    t.send(&format!(
        "?expand {seq} dictionary:p1 kind=floating-panel title=Dictionary width=380 {props}"
    ))
}

const WORD: &str = "max-height=340 anchor=\"100 100 1 20\" transient";

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

/// How high it has become
fn drawn(t: &mut Test, height: i32) -> String {
    t.send(&format!("!resize 0 {ROOT} width=380 height={height}"))
}

#[test]
fn a_panel_is_next_to_something() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    let out = open(&mut t, WORD);
    has(&out, ".expand 2 {\n+view panel_dictionary_-p1-wrap ");
    has(&out, "order=890000 focus-over opacity=1");
    has(&out, "left=100 width=380 max-height=370 top=126");
    has(&out, "content=Dictionary");
    has(&out, "::_ {");
    // It isn't a window, and the active one stays so.
    has_no(&out, "window-info");
    has_no(&out, "!activate");
    assert!(t.window("a").active);

    // The word is at the bottom.
    let out = open(&mut t, "max-height=340 anchor=\"900 700 1 20\"");
    has(&out, "left=612 width=380 max-height=370 bottom=106");
    // Nothing is next to it.
    let out = open(&mut t, "height=300");
    has(&out, "left=310 width=380 max-height=330 top=235 height=330");
    let out = open(&mut t, "place=top-right height=300");
    has(&out, "left=612 width=380 max-height=330 top=8 height=330");
    has_no(&out, "catch0");
}

#[test]
fn a_press_next_to_a_panel_closes_it() {
    let mut t = Test::new();
    let out = open(&mut t, WORD);
    has(&out, "+view panel_dictionary_-p1-catch0 ");
    let out = t.pointer("pointerdown", "panel_dictionary_-p1-catch0", 900, 700);
    has(&out, "!close 0 dictionary:p1 seat=c:s");
    has(&out, "handled=true");
    // So does Escape if nobody in it wants that, and the cross.
    let out = t.send(&format!("!keydown 0 {ROOT} key=Escape seat=c:s"));
    has(&out, "!close 1 dictionary:p1");
    t.pointer("pointerdown", "panel_dictionary_-p1-close", 470, 140);
    let out = t.pointer("click", "panel_dictionary_-p1-close", 470, 140);
    has(&out, "!close 2 dictionary:p1");
    // It is only gone once its owner wants that.
    assert_eq!(t.send("-floating-panel dictionary:p1"), "");
    let out = t.pointer("click", "panel_dictionary_-p1-close", 470, 140);
    has_no(&out, "!close 3");
}

#[test]
fn a_panel_that_is_moved_stays_there() {
    let mut t = Test::new();
    open(&mut t, WORD);
    drawn(&mut t, 200);
    let out = t.pointer("pointerdown", "panel_dictionary_-p1-head", 200, 140);
    has_no(&out, ".capture");
    // It may still be a click.
    has_no(&t.pointer("pointermove", ROOT, 202, 140), "!moved");
    let out = t.pointer("pointermove", ROOT, 250, 240);
    has(&out, &format!(".capture {ROOT}"));
    has(&out, "!moved 0 dictionary:p1");
    has(&out, "left=150 width=380 max-height=370 top=226");
    // What is next to it can be used now.
    has(&out, "-view panel_dictionary_-p1-catch0");
    let out = t.pointer("pointermove", ROOT, 5000, 5000);
    has(&out, "left=620 width=380 max-height=370 top=600");
    has_no(&out, "!moved");
    let out = t.pointer("pointerup", ROOT, 5000, 5000);
    has(
        &out,
        "+state panel_dictionary_-p1-state for=dictionary:p1 x=620 y=600",
    );
    // What gets higher stays on the screen.
    has(&drawn(&mut t, 300), "top=500");
    // The word doesn't matter any more.
    let out = open(&mut t, "max-height=340 anchor=\"5 5 1 20\" transient");
    has(&out, "left=620 ");
    has_no(&out, "catch0");
    has(
        &t.send("-floating-panel dictionary:p1"),
        "-state panel_dictionary_-p1-state",
    );
    // The next one is next to its own word.
    has(&open(&mut t, WORD), "left=100 ");
}

#[test]
fn the_background_of_a_panel_moves_it() {
    let mut t = Test::new();
    open(&mut t, WORD);
    drawn(&mut t, 200);
    // Something in it can be dragged itself, or a finger scrolls it.
    for not in ["on-draggable", "pointer-type=touch"] {
        t.send(&format!(
            "!pointerdown 0 {ROOT} client-x=200 client-y=200 button=0 seat=c:s {not}"
        ));
        has_no(&t.pointer("pointermove", ROOT, 250, 240), "!moved");
    }
    let out = t.pointer("pointerdown", ROOT, 200, 200);
    has(&out, "!ack pointerdown 0 handled=false");
    has(&t.pointer("pointermove", ROOT, 250, 240), "!moved 0");
}

#[test]
fn panels_that_are_opened_again() {
    let mut t = Test::new();
    has(
        &open(&mut t, "place=top"),
        "left=310 width=380 max-height=768 top=24",
    );
    drawn(&mut t, 60);
    t.pointer("pointerdown", "panel_dictionary_-p1-head", 400, 30);
    t.pointer("pointermove", ROOT, 400, 130);
    t.pointer("pointerup", ROOT, 400, 130);
    t.send("-floating-panel dictionary:p1");
    let out = open(&mut t, "place=top");
    has(&out, "top=124");
    has(&out, "!moved 1 dictionary:p1");
}

#[test]
fn a_panel_next_to_an_object() {
    let mut t = Test::new();
    let out = open(&mut t, "height=100 at=text:t index=4");
    has(&out, "?measure 1 text:t index=4");
    has(&out, "focus-over opacity=0");
    let out = t.send(".measure 1 x=100 y=100 height=20");
    has(&out, "focus-over opacity=1");
    has(&out, "left=100 width=380 max-height=130 top=126 height=130");
    // Nobody knows where the other one is.
    let out = open(&mut t, "height=100 at=text:u");
    has(&out, "?measure 2 text:u");
    assert_eq!(t.send(".measure 2 error=unhandled"), "");
}

#[test]
fn panels_have_the_dot_of_windows() {
    let mut t = Test::new();
    let out = open(&mut t, WORD);
    has(&out, "+view panel_dictionary_-p1-closedot ");
    has_no(&out, "panel_dictionary_-p1-sign");
    let out = t.pointer("pointerenter", "panel_dictionary_-p1-buttons", 110, 140);
    has(&out, "scale-0");
}

#[test]
fn panels_have_the_frame_of_the_theme() {
    let mut t = Test::new();
    open(&mut t, WORD);
    let theme = "+appearance s:look window-signs=squares titlebar-height=18 \
                 window-button-width=16 window-button-height=14 window-frame-width=4";
    let out = t.send(theme);
    has(&out, "-view panel_dictionary_-p1-top");
    has(&out, "+view panel_dictionary_-p1-bar ");
    has(&out, "skin-titlebar-active");
    has(&out, "height=16 surface=chrome");
    has(&out, "+view panel_dictionary_-p1-close ");
    has_no(&out, "panel_dictionary_-p1-minimize");
    has(&out, "skin-window skin-window-active");
    // The frame doesn't cover the word.
    has(&out, "left=100 width=380 max-height=356 top=130");
    let out = t.pointer("pointerdown", "panel_dictionary_-p1-close", 470, 140);
    has(&out, "skin-window-button-pressed");
    let out = t.pointer("click", "panel_dictionary_-p1-close", 470, 140);
    has(&out, "!close 0 dictionary:p1");
    let out = t.send("+appearance s:look");
    has(&out, "+view panel_dictionary_-p1-head ");
    has(&out, "-view panel_dictionary_-p1-line");
}

#[test]
fn panels_of_apps_belong_to_their_windows() {
    let mut t = Test::new();
    t.send("?expand 1 app-x:w kind=app-window width=400 height=300");
    let panel = |t: &mut Test, parent: &str| {
        t.send(&format!(
            "?expand 9 app-x:p kind=floating-panel width=200 height=100 {parent}"
        ))
    };
    let order = t.0.windows["app-x:w"].order + 5;
    has(&panel(&mut t, ""), &format!("order={order} "));
    // The window of another app isn't theirs.
    t.open("a", "width=400 height=300");
    has(&panel(&mut t, "parent=app:a"), &format!("order={order} "));
    let out = t.send(".minimize app-x:w");
    has(&out, "pointer-events-none hidden\"");
    let out = t.send("-app-window app-x:w");
    has_no(&out, &format!("order={order} "));
    has(&panel(&mut t, ""), "pointer-events-none hidden\"");
}

#[test]
fn panels_come_from_below_on_a_phone() {
    let mut t = Test::new();
    t.send("!resize 0 screen width=390 height=844");
    open(&mut t, WORD);
    let out = t.send("+reserve panel:space top=44 safe +appearance s:look device=phone");
    has(&out, "left=0 width=390 max-height=404 bottom=0");
    has(&out, "+view panel_dictionary_-p1-grip ");
    // A keyboard is below it.
    let out = t.send("+reserve keys:space bottom=273 keyboard");
    has(&out, "max-height=384 bottom=273");
    t.send("-reserve keys:space");
    let pull = |t: &mut Test, to: i32| {
        t.pointer("pointerdown", "panel_dictionary_-p1-head", 200, 500);
        has(
            &t.pointer("pointermove", ROOT, 200, to),
            &format!("translate-y={}", to - 500),
        );
        t.pointer("pointerup", ROOT, 200, to)
    };
    let out = pull(&mut t, 540);
    has(&out, "translate-y=0");
    has_no(&out, "!close");
    has(&pull(&mut t, 640), "!close 0 dictionary:p1");
}

#[test]
fn samples_have_the_frame_of_windows() {
    let mut t = Test::new();
    t.send("+appearance s:look window-signs=squares");
    let sample = "kind=window-sample width=400 height=300 left=10 title=Files menus=\"File\nEdit\"";
    let out = t.send(&format!("?expand 1 app:a {sample} window-buttons=left"));
    has(&out, "+view sample_app_-a-around");
    has(&out, "+text sample_app_-a-title content=Files");
    has(&out, "::_");
    // It is no window.
    assert!(!out.contains("+window-info"), "{out}");
    assert!(t.0.windows.is_empty());
    assert!(!out.contains("content=Edit"), "{out}");

    // It follows the theme, but for what it says itself.
    let out = t.send("@appearance s:look window-buttons=right window-signs=boxes");
    has(&out, "+view sample_app_-a-bar");
    let old = t.0.samples_look();
    let out = t.send(&format!("?expand 2 app:a {sample} menu-bar=window"));
    has(&out, "content=Edit");
    assert_ne!(old, t.0.samples_look());
    t.send("-window-sample app:a");
    assert_eq!(t.send("@appearance s:look window-signs=squares"), "");
}
