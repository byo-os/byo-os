use super::*;

mod containers;
mod dialogs;
mod phones;
mod small;
mod widgets;

struct Test(StdinHandler, Gathered);

impl Test {
    fn new() -> Self {
        let output = Gathered::default();
        Self(StdinHandler::new(output.clone()), output)
    }
    /// Returns the answer.
    fn send(&mut self, payload: &str) -> String {
        self.0.on_byo(payload.as_bytes());
        String::from_utf8(self.1.0.take()).unwrap()
    }
    /// A scroll-view that is 100 high, with content of `content`.
    fn scroll_view(&mut self, props: &str) {
        self.send(&format!("?expand 0 app:s kind=scroll-view {props}"));
        self.send("?expand 1 controls:app_-s-scrollbar-y kind=scrollbar scroll-position=0");
        self.send(&format!(
            "!resize 0 {} width=100 height=100 content-width=100 content-height=1000",
            "app_-s-viewport"
        ));
    }
}

const THUMB: &str = "controls_-app_-s-scrollbar-y-thumb";
const TRACK: &str = "controls_-app_-s-scrollbar-y-track";

fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn disabled_while_pressed() {
    let mut t = Test::new();
    t.send("?expand 0 app:b kind=button");
    t.send("!pointerdown 0 app_-b-root button=0");
    t.send("?expand 1 app:b kind=button disabled");
    t.send("?expand 2 app:b kind=button");
    assert!(!t.0.daemon.get("app:b").unwrap().pressed());
}

#[test]
fn other_buttons_do_nothing() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=slider");
    let out = t.send("!pointerdown 0 app_-s-track button=2 x=10 width=100");
    has(&out, "handled=false");
    has_not(&out, "capture");
    has_not(&out, "!input");
    // Nor do they end a drag.
    t.send("!pointerdown 1 app_-s-track button=0 x=10 width=100");
    t.send("!pointerup 0 app_-s-track button=2");
    t.send("!pointerleave 0 app_-s-root");
    has(
        &t.send("!pointermove 0 app_-s-track x=20 width=100"),
        "value=20",
    );
    has(
        &t.send("!pointerup 1 app_-s-track button=0"),
        "!change 0 app:s value=20",
    );
    has_not(&t.send("!lostpointercapture 0 app_-s-track"), "!change");
}

#[test]
fn controlled_slider_reports_what_the_user_wants() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=slider value=50");
    has(
        &t.send("!pointerdown 0 app_-s-track button=0 x=10 width=100"),
        "!input 0 app:s value=10",
    );
    has_not(
        &t.send("!pointermove 0 app_-s-track x=10 width=100"),
        "!input",
    );
    has(
        &t.send("!pointermove 1 app_-s-track x=50 width=100"),
        "!input 1 app:s value=50",
    );
    t.send("!pointermove 2 app_-s-track x=80 width=100");
    has(
        &t.send("!pointerup 0 app_-s-track button=0"),
        "!change 0 app:s value=80",
    );
}

#[test]
fn controlled_slider_follows_the_finger() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=slider value=50");
    t.send("!pointerdown 0 app_-s-track button=0 x=10 width=100");
    let out = t.send("!pointermove 0 app_-s-track x=30 width=100");
    has(&out, "width=30.0%");
    has(&out, "!input");
    // An app that is behind doesn't pull it back.
    has(
        &t.send("?expand 1 app:s kind=slider value=10"),
        "width=30.0%",
    );
    let out = t.send("!pointerup 0 app_-s-track button=0");
    has(&out, "width=30.0%");
    has(&out, "+timer app_-s-settle");
    // It has followed, so what it says counts again.
    t.send("?expand 2 app:s kind=slider value=30");
    has(
        &t.send("?expand 3 app:s kind=slider value=70"),
        "width=70.0%",
    );
    has_not(&t.send("!fire 0 app_-s-settle"), "width=");
}

#[test]
fn slider_goes_back_if_the_app_doesnt_want_it() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=slider value=50");
    t.send("!pointerdown 0 app_-s-track button=0 x=10 width=100");
    t.send("!pointerup 0 app_-s-track button=0");
    has(&t.send("!fire 0 app_-s-settle"), "width=50.0%");
}

#[test]
fn scrollbar_survives_patches_of_its_scroll_view() {
    let mut t = Test::new();
    t.scroll_view("");
    t.send("!scroll 0 app_-s-root scroll-y=450 content-height=1000 viewport-height=100");
    let out = t.send("?expand 2 app:s kind=scroll-view class=x");
    has(&out, "scroll-position=450");
    has_not(&out, "content-size");
    t.send("?expand 3 controls:app_-s-scrollbar-y kind=scrollbar scroll-position=450");
    t.send(&format!(
        "!pointerdown 0 {THUMB} button=0 client-y=50 height=10"
    ));
    // 90 px of track scroll by 900.
    let out = t.send(&format!("!pointermove 0 {THUMB} client-y=51 height=10"));
    has(&out, ".scroll-to app_-s-viewport y=460");
}

#[test]
fn scrollbar_input_reaches_the_app() {
    let mut t = Test::new();
    t.scroll_view("");
    let out = t.send(&format!("!pointerdown 0 {TRACK} button=0 y=50 height=100"));
    has(&out, ".scroll-to app_-s-viewport y=450");
    has(&out, "top=45.00%");
    // This is what the compositor answers.
    let out =
        t.send("!scroll 0 app_-s-viewport scroll-y=450 content-height=1000 viewport-height=100");
    has(&out, "!scroll 0 app:s scroll-x=0 scroll-y=450");
}

#[test]
fn themes_can_want_other_scroll_bars() {
    let mut t = Test::new();
    t.scroll_view("");
    let out = t.send("+appearance settings:look color-scheme=dark");
    assert_eq!(out, "", "nothing has changed");
    let out = t.send("@appearance settings:look scroll-bars=always scroll-arrows");
    has(&out, "@view app_-s-viewport");
    has(&out, "me-scroll-bar");
    has(&out, "@scrollbar app_-s-scrollbar-y style=classic arrows");
    let bar = "controls:app_-s-scrollbar-y kind=scrollbar style=classic scroll-position=0";
    let out = t.send(&format!("?expand 2 {bar} arrows"));
    has(&out, "skin-scroll-button");
    t.send("!resize 1 app_-s-viewport width=84 height=100 content-height=1000");
    let more = "controls_-app_-s-scrollbar-y-more";
    let out = t.send(&format!("!pointerdown 0 {more} button=0"));
    has(&out, "capture=true");
    has(&out, "skin-scroll-button-pressed");
    has(&out, ".scroll-to app_-s-viewport y=40");
    // It goes on until it is released.
    let again = "controls_-app_-s-scrollbar-y-again";
    has(&out, &format!("+timer {again}"));
    let out = t.send(&format!("!fire 0 {again}"));
    has(&out, ".scroll-to app_-s-viewport y=80");
    let out = t.send(&format!("!pointerup 0 {more} button=0"));
    has(&out, &format!("-timer {again}"));
    has_not(&out, "skin-scroll-button-pressed");
    has_not(&t.send(&format!("!fire 1 {again}")), ".scroll-to");
    // Without the theme, all is as before.
    let out = t.send("@appearance settings:look ~scroll-bars ~scroll-arrows");
    has(&out, "@scrollbar app_-s-scrollbar-y style=modern ~arrows");
    has_not(&out, "me-scroll-bar");
    // At the other side
    let out = t.send("@appearance settings:look scroll-bars=always scroll-bar-side=left");
    has(&out, "ms-scroll-bar");
    has(&out, "style=classic ~arrows mirrored");
    let bar = "controls:app_-s-scrollbar-y kind=scrollbar style=classic scroll-position=0";
    let out = t.send(&format!("?expand 3 {bar} mirrored"));
    has(&out, "absolute start-0 top-0 bottom-0 w-scroll-bar");
    let out = t.send("@appearance settings:look ~scroll-bars ~scroll-bar-side");
    has(&out, "style=modern ~arrows ~mirrored");
}

#[test]
fn a_knob_can_be_dragged() {
    let mut t = Test::new();
    t.send("+appearance settings:look scroll-bars=always scroll-arrows=thumb");
    t.scroll_view("");
    let bar = "controls:app_-s-scrollbar-y kind=scrollbar style=classic scroll-position=0";
    let out = t.send(&format!("?expand 2 {bar} arrows=thumb"));
    has(&out, "skin-scroll-knob");
    t.send("!resize 1 app_-s-viewport width=84 height=264 content-height=1264");
    let part = |name: &str| format!("controls_-app_-s-scrollbar-y-{name}");
    // It can go 200 pixels, for 1000 of the content.
    let knob = part("knob");
    t.send(&format!(
        "!pointerdown 0 {knob} button=0 client-x=5 client-y=20 width=16 height=48"
    ));
    let out = t.send(&format!("!pointermove 0 {knob} client-x=400 client-y=60"));
    has(&out, ".scroll-to app_-s-viewport y=200");
    t.send(&format!("!pointerup 0 {knob} button=0"));
    let end = part("end");
    has(
        &t.send(&format!("!pointerdown 1 {end} button=0")),
        ".scroll-to app_-s-viewport y=1000",
    );
}

#[test]
fn presses_on_the_track_go_on_by_pages() {
    let mut t = Test::new();
    t.send("+appearance settings:look scroll-bars=always scroll-arrows=ends");
    t.scroll_view("");
    let bar = "controls:app_-s-scrollbar-y kind=scrollbar style=classic scroll-position=0";
    t.send(&format!("?expand 2 {bar} arrows=ends"));
    t.send("!resize 1 app_-s-viewport width=84 height=100 content-height=1000");
    let track = "controls_-app_-s-scrollbar-y-track";
    let again = "controls_-app_-s-scrollbar-y-again";
    let press = |more: &str| format!("!pointerdown 0 {track} x=5 y=15 width=16 height=100 {more}");
    let out = t.send(&press("button=0"));
    has(&out, "capture=true");
    has(&out, ".scroll-to app_-s-viewport y=90");
    has(&out, &format!("+timer {again}"));
    // The thumb is below the pointer now.
    has_not(&t.send(&format!("!fire 0 {again}")), ".scroll-to");
    has(
        &t.send(&format!("!pointerup 0 {track} button=0")),
        &format!("-timer {again}"),
    );
    // These go there at once.
    for more in ["button=1", "button=0 mod-shift"] {
        has(&t.send(&press(more)), ".scroll-to app_-s-viewport y=135");
    }
    has(&t.send(&press("button=2")), "handled=false");
    // Far away from it, dragging the thumb doesn't count.
    let thumb = "controls_-app_-s-scrollbar-y-thumb";
    t.send(&format!(
        "!pointerdown 1 {thumb} button=0 client-x=5 client-y=15 width=16 height=10"
    ));
    let out = t.send(&format!("!pointermove 0 {thumb} client-x=5 client-y=24"));
    has(&out, ".scroll-to app_-s-viewport y=225");
    let out = t.send(&format!("!pointermove 1 {thumb} client-x=300 client-y=24"));
    has(&out, ".scroll-to app_-s-viewport y=135");
}

/// Those that are always there are only there if there is something to scroll.
#[test]
fn bars_go_away_if_all_fits() {
    let mut t = Test::new();
    t.send("+appearance settings:look scroll-bars=always");
    let out = t.send("?expand 0 app:s kind=scroll-view");
    has(&out, " away");
    has_not(&out, "me-scroll-bar");
    let bar = "?expand 1 controls:app_-s-scrollbar-y kind=scrollbar style=classic";
    has(
        &t.send(&format!("{bar} away")),
        "w-scroll-bar hidden pointer-events-none",
    );
    let size = "!resize 0 app_-s-viewport width=100 height=100 content-width=100";
    let out = t.send(&format!("{size} content-height=1000"));
    has(&out, "me-scroll-bar");
    has(&out, "~away");
    // It waits before that is taken back.
    let out = t.send(&format!("{size} content-height=90"));
    has(&out, "+timer app_-s-bars delay=500");
    has_not(&out, "@view app_-s-viewport");
    let out = t.send("!fire 0 app_-s-bars");
    has(&out, "@view app_-s-viewport");
    has_not(&out, "me-scroll-bar");
    has(&out, "@scrollbar app_-s-scrollbar-y style=classic");
    has(&out, " away");
    has(&t.send(bar), "skin-scroll-bar\"");
}

/// Its window probably gets higher in a moment.
#[test]
fn bars_wait_in_windows_as_high_as_their_content() {
    let mut t = Test::new();
    t.send("+appearance settings:look scroll-bars=always");
    t.send("?expand 0 app:s kind=scroll-view fits");
    let size = "!resize 0 app_-s-viewport width=100 content-width=100 content-height=200";
    let out = t.send(&format!("{size} height=100"));
    has(&out, "+timer app_-s-bars delay=150");
    has_not(&out, "me-scroll-bar");
    // It did.
    t.send(&format!("{size} height=200"));
    has_not(&t.send("!fire 0 app_-s-bars"), "me-scroll-bar");
    // It can't.
    has(&t.send(&format!("{size} height=150")), "+timer app_-s-bars");
    has(&t.send("!fire 0 app_-s-bars"), "me-scroll-bar");
}

#[test]
fn two_bars_leave_the_corner_free() {
    let mut t = Test::new();
    let view = "?expand 0 app:s kind=scroll-view direction=both";
    has(&t.send(view), "-corner class=hidden");
    t.send("!resize 0 app_-s-viewport width=100 height=100 content-width=900 content-height=900");
    let out = t.send("+appearance settings:look scroll-bars=always scroll-arrows=together");
    has(&out, "skin-scroll-corner");
    has(
        &out,
        "@scrollbar app_-s-scrollbar-x style=classic arrows=together ~mirrored corner",
    );
    let out = t.send("+appearance settings:look");
    has(
        &out,
        "@scrollbar app_-s-scrollbar-x style=modern ~arrows ~mirrored ~corner",
    );
    has(&out, "-corner class=hidden");
}

#[test]
fn tabs_can_stick_out_of_the_page() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:t kind=tabs options=\"a=One\nb=Two\"");
    has_not(&out, "shape");
    has_not(&out, "skin-tab-page");
    let out = t.send("@appearance settings:look tab-look=folder");
    has(&out, "@view app_-t-root class=\"flex flex-col-reverse");
    has(
        &out,
        "@view app_-t-page0 class=\"w-full flex-1 min-h-0 flex-col skin-tab-page\"",
    );
    has(&out, "h-full skin-tab-left skin-tab-left-selected\"");
    has(&out, "h-full skin-tab\"");
    // The app's content isn't touched.
    has_not(&out, "::");
    let out = t.send("!pointerdown 0 app_-t-bar button=0 target=controls:app_-t-label1");
    has(&out, "!change 0 app:t value=b");
    let out = t.send("@appearance settings:look ~tab-look");
    has(&out, "@view app_-t-root class=\"flex flex-col ");
    has(&out, "-view app_-t-shape1");
    has(&out, "-view app_-t-box1");
}

#[test]
fn tabs_can_be_as_wide_as_their_page() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:t kind=tabs options=\"a=One\nb=Two\"");
    has(&out, "justify-center shrink-0 pb-3");
    has(&out, "flex-auto");
    let out = t.send("@appearance settings:look tab-look=wide");
    has(
        &out,
        "@view app_-t-top class=\"w-full flex-row shrink-0 pb-3\"",
    );
    has(&out, "flex-1 items-center justify-center px-tab skin-tab");
    has_not(&out, "max-w-full");
    let out = t.send("@appearance settings:look tab-look=folder");
    has(&out, "skin-tab-left");
    let out = t.send("@appearance settings:look ~tab-look");
    has(&out, "max-w-full");
    has(&out, "flex-auto");
}

#[test]
fn steppers_can_have_arrows_above_each_other() {
    let mut t = Test::new();
    t.send("?expand 0 app:n kind=stepper min=0 max=3 default-value=0");
    let out = t.send("@appearance settings:look stepper-look=stacked");
    has(&out, "skin-stepper-side");
    has(&out, "skin-stepper-arrow-up");
    has(&out, "skin-stepper-arrow-down skin-stepper-arrow-disabled");
    has(&out, "-view app_-n-moreline2");
    let out = t.send("!pointerdown 0 app_-n-more button=0");
    has(&out, "!change 0 app:n value=1");
    let out = t.send("@appearance settings:look ~stepper-look");
    has(&out, "+view app_-n-moreline2");
    has(&out, "-view app_-n-side");
    has_not(&out, "skin-stepper-arrow");
}

/// What themes with a gap in thick bars need
#[test]
fn what_is_left_of_a_bar() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:p kind=progress-bar value=3 max=12");
    has(&out, "skin-progress-rest\" start=25.0%");
    let out = t.send("?expand 1 app:s kind=slider min=0 max=100 value=30");
    has(&out, "skin-slider-rest\" start=30.0%");
    has(&out, "skin-slider-done\" end=70.0%");
    let out = t.send("?expand 2 app:f kind=slider min=0 max=100 value=30 from=50");
    has(&out, "skin-slider-done skin-slider-done-plain");
    has(&out, "skin-slider-fill skin-slider-fill-part");
    let out = t.send("?expand 3 app:o kind=segmented options=\"a=A\nb=B\nc=C\"");
    assert_eq!(out.matches("skin-segmented-first").count(), 1, "{out}");
    assert_eq!(out.matches("skin-segmented-last").count(), 1, "{out}");
    let out = t.send("?expand 4 app:w kind=switch checked=true");
    has(&out, "skin-switch-knob skin-switch-knob-on");
}

#[test]
fn progress_in_blocks() {
    let mut t = Test::new();
    t.send("+appearance settings:look progress-block=10");
    let out = t.send("?expand 0 app:p kind=progress-bar value=0.52");
    assert!(out.contains("app_-p-room"), "{out}");
    // Only whole ones, but at least one, and all of it in the end
    let out = t.send("!resize 0 app_-p-room width=204 height=12");
    assert!(out.contains("width=110"), "{out}");
    let out = t.send("?expand 1 app:p kind=progress-bar value=0.001");
    assert!(out.contains("width=10\n"), "{out}");
    let out = t.send("?expand 2 app:p kind=progress-bar value=1");
    assert!(out.contains("100.0%"), "{out}");
    let out = t.send("@appearance settings:look ~progress-block");
    assert!(out.contains("-view app_-p-room"), "{out}");
}

#[test]
fn app_controls_scroll_position() {
    let mut t = Test::new();
    t.scroll_view("scroll-y=90");
    let out = t.send(&format!("!pointerdown 0 {TRACK} button=0 y=50 height=100"));
    has(&out, ".scroll-to app_-s-viewport y=450");
    has_not(&out, "top=45.00%");
    let out =
        t.send("!scroll 0 app_-s-viewport scroll-y=450 content-height=1000 viewport-height=100");
    has(&out, "!scroll 0 app:s scroll-x=0 scroll-y=450");
    has(&out, "top=9.00%");
    has_not(&out, "~scroll-y");
}

#[test]
fn switches() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:w kind=switch label=Wi-Fi");
    has(&out, "content=Wi-Fi");
    has(&out, "translate-start-0");
    let out = t.send("!pointerdown 0 app_-w-root seat=c:s");
    has(&out, "!change 0 app:w checked=true seat=c:s");
    has(&out, "translate-start-4");
    has(&out, "!ack pointerdown 0 handled=true");
    has_not(&out, "capture");
    // The app decides, if it says anything.
    t.send("?expand 1 app:w kind=switch checked=false");
    t.send("!focus 0 app_-w-root");
    let out = t.send("!keydown 0 app_-w-root key=\" \"");
    has(&out, "!change 1 app:w checked=true");
    has(&out, "translate-start-0");
    has(&out, "skin-focus-ring");
    t.send("?expand 2 app:w kind=switch disabled");
    let out = t.send("!pointerdown 1 app_-w-root");
    has_not(&out, "!change");
}

#[test]
fn switches_can_be_buttons() {
    let mut t = Test::new();
    t.send("?expand 0 app:w kind=switch");
    let out = t.send("@appearance settings:look switch-look=button");
    has(&out, "+view app_-w-track");
    has(&out, "skin-switch-button");
    has(&out, "skin-switch-led");
    has_not(&out, "skin-switch-knob");
    // It only changes when it is released.
    let out = t.send("!pointerdown 0 app_-w-root");
    has(&out, "skin-switch-button-pressed");
    has_not(&out, "!change");
    has_not(&t.send("!pointerup 0 app_-w-root"), "-pressed");
    let out = t.send("!click 0 app_-w-root seat=c:s");
    has(&out, "!change 0 app:w checked=true seat=c:s");
    has(&out, "skin-switch-button-on");
    has(&out, "skin-switch-led-on");
    // Someone went somewhere else with it.
    t.send("!pointerdown 1 app_-w-root");
    has_not(&t.send("!pointerleave 0 app_-w-root"), "-pressed");
    let out = t.send("!keydown 0 app_-w-root key=\" \"");
    has(&out, "!change 1 app:w checked=false");
    // An object that says nothing about it is as if there was no theme.
    let out = t.send("+appearance settings:look color-scheme=dark");
    has(&out, "skin-switch-knob");
    has(&t.send("!pointerdown 2 app_-w-root"), "!change 2 app:w");
}

#[test]
fn switches_can_be_on_and_off() {
    let mut t = Test::new();
    t.send("?expand 0 app:w kind=switch");
    let out = t.send("@appearance settings:look switch-look=radio");
    has(&out, "content=On");
    has(&out, "content=Off");
    has(&out, "skin-radio-on");
    has(&out, "-view app_-w-track");
    // Only the other one does something.
    has_not(
        &t.send("!pointerdown 0 app_-w-root target=app_-w-option1"),
        "!change",
    );
    has_not(&t.send("!pointerdown 1 app_-w-root"), "!change");
    let out = t.send("!pointerdown 2 app_-w-root target=controls:app_-w-option0 seat=c:s");
    has(&out, "!change 0 app:w checked=true seat=c:s");
    has_not(&t.send("!keydown 0 app_-w-root key=ArrowLeft"), "!change");
    let out = t.send("!keydown 1 app_-w-root key=ArrowRight");
    has(&out, "!change 1 app:w checked=false");
    let out = t.send("!keydown 2 app_-w-root key=\" \"");
    has(&out, "!change 2 app:w checked=true");
    // With a text of its own, it is a checkbox.
    let out = t.send("?expand 1 app:l kind=switch label=Sound checked=true");
    has(&out, "skin-checkbox skin-checkbox-on");
    has_not(&out, "content=Off");
    has(&t.send("!pointerdown 3 app_-l-root"), "checked=false");

    let out = t.send("@appearance settings:look switch-look=segmented");
    has(&out, "skin-segmented-selected");
    let out = t.send("@appearance settings:look switch-look=check");
    has(&out, "+view app_-w-track");
    has(&out, "-view app_-w-option1");
    has(&t.send("!pointerdown 4 app_-w-root"), "!change");
    has(
        &t.send("@appearance settings:look ~switch-look"),
        "skin-switch-knob",
    );
}

#[test]
fn rows_that_change_places() {
    let mut t = Test::new();
    let out = t.send(
        "?expand 0 app:g kind=form-group order=\"a\\nb\\nc\\nadd\"
         ?expand 1 app:head kind=form-row in=app:g label=Head
         ?expand 2 app:a kind=form-row in=app:g label=A movable
         ?expand 3 app:of-a kind=form-row in=app:g label=Part with=a
         ?expand 4 app:b kind=form-row in=app:g label=B movable
         ?expand 5 app:c kind=form-row in=app:g label=C movable
         ?expand 6 app:s kind=switch in=app:c
         ?expand 7 app:add kind=form-row in=app:g label=Add",
    );
    has(&out, "aria-label=\"Reorder B\"");
    for (row, order) in [("head", 0), ("a", 2), ("of-a", 3), ("b", 4), ("add", 8)] {
        let part = format!("+view app_-{row}-root ");
        let at = out.find(&part).unwrap_or_else(|| panic!("{part}: {out}"));
        has(out[at..].lines().next().unwrap(), &format!("order={order}"));
    }
    t.send("!resize 0 app_-a-root height=40 !resize 1 app_-of-a-root height=20");
    t.send("!resize 2 app_-b-root height=30 !resize 3 app_-c-root height=50");

    // Its label is for the switch.
    let rows = "app_-g-rows";
    let out = t.send(&format!(
        "!pointerdown 0 {rows} target=app_-c-label y=130 button=0"
    ));
    has(&out, "handled=false");
    let out = t.send(&format!(
        "!pointerdown 1 {rows} target=app_-a-label y=10 button=0"
    ));
    has(&out, "capture=true");
    // The hand isn't quiet.
    has_not(
        &t.send(&format!("!pointermove 0 {rows} y=12")),
        "translate-y=",
    );
    let out = t.send(&format!("!pointermove 1 {rows} y=38"));
    has(&out, "translate-y=28.0 ~transition z=1");
    has(&out, "translate-y=-60.0");
    // Not further than the last one, and what doesn't move stays there.
    let out = t.send(&format!("!pointermove 2 {rows} y=900"));
    has(&out, "translate-y=80.0");
    let out = t.send(&format!("!pointerup 0 {rows} y=900"));
    has(&out, "+timer app_-g-dropped");
    let out = t.send("!fire 0 app_-g-dropped");
    has(&out, "!reorder 0 app:g order=\"b\\nc\\na\" item=a");
    has(&out, "~translate-y");

    // What is taken from someone goes back.
    t.send(&format!(
        "!pointerdown 2 {rows} target=app_-b-grip y=10 button=0"
    ));
    t.send(&format!("!pointermove 3 {rows} y=60"));
    t.send(&format!("!lostpointercapture 0 {rows}"));
    has_not(&t.send("!fire 1 app_-g-dropped"), "!reorder");

    // Rows elsewhere don't matter.
    t.send(&format!(
        "!pointerdown 3 {rows} target=app_-a-label y=10 button=0"
    ));
    t.send(&format!("!pointermove 4 {rows} y=900"));
    t.send("?expand 8 other:x kind=form-row in=other:g label=X");
    t.send("-form-row other:x");
    let out = t.send(&format!("!pointerup 1 {rows} y=900"));
    has(&out, "+timer app_-g-dropped");
    t.send("!fire 2 app_-g-dropped");

    // With keys
    let out = t.send("!keydown 0 app_-a-grip key=ArrowUp");
    has(&out, "!reorder 1 app:g order=\"b\\na\\nc\" item=a");
    has(&t.send("!keydown 1 app_-a-grip key=x"), "handled=false");
    let out = t.send("!keydown 2 app_-b-grip key=Home");
    has_not(&out, "!reorder");
    // Rows can come before their group.
    let out = t.send("?expand 9 app:early kind=form-row in=app:p label=Early movable");
    has(&out, "skin-form-row");
    let out = t.send("?expand 10 app:p kind=form-group plain order=early");
    has(&out, "@view app_-early-line class=hidden");
    has(&out, "py-1 gap-2 @max-2xs:gap-2 pe-8");
    has(
        &out,
        "@view app_-early-root class=\"relative w-full shrink-0 flex flex-col   \" order=2",
    );
    // The app has the last word.
    let out = t.send("?expand 8 app:g kind=form-group order=\"a\\nb\\nc\\nadd\"");
    has(&out, "@view app_-a-root");
}

#[test]
fn settings_in_rows() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:g kind=form-group title=Reading note=Hint");
    has(&out, "content=Reading");
    has(&out, "skin-form-group\"");
    has(&out, "::_ {");
    has(&out, "-mt-px");
    let out = t.send("?expand 9 app:h kind=form-group title=Keys footer=Below");
    assert!(out.find("::_ {") < out.find("content=Below"), "{out}");
    // The ID of a row often begins like that of what is in it.
    let row = "app:wifi-r kind=form-row in=app:g label=Wi-Fi note=Home";
    let out = t.send(&format!("?expand 1 {row}"));
    has(&out, "skin-form-row");
    has(&out, "content=Home");
    has(&out, "skin-form-separator");
    let out = t.send("?expand 2 app:wifi kind=switch in=app:wifi-r");
    has(&out, "aria-label=Wi-Fi");
    let out = t.send("!click 0 app_-wifi-r-what seat=c:s");
    has(&out, "!change 0 app:wifi checked=true seat=c:s");
    has(&out, "!ack click 0 handled=true");

    t.send("?expand 3 app:b-r kind=form-row label=Ask");
    t.send("?expand 4 app:b kind=checkbox in=app:b-r events=change");
    has(&t.send("!click 1 app_-b-r-what"), "app:b checked=true");
    // It isn't clear which of the two is meant.
    t.send("?expand 5 app:b2 kind=checkbox in=app:b-r events=change");
    let out = t.send("!click 2 app_-b-r-what");
    has(&out, "handled=false");
    has_not(&out, "!change");
    let out = t.send("?expand 6 app:c kind=form-row label=No disabled");
    has_not(&out, "events=");
    // Without a label, there is only what is in it.
    let out = t.send("?expand 7 app:d kind=form-row");
    has_not(&out, "app_-d-what");
    let out = t.send("?expand 8 app:e kind=form-row label=Wide stacked=auto");
    has(&out, "@md:flex-row");
    let out = t.send("?expand 9 app:f kind=form-row label=Wide stacked");
    has_not(&out, ":flex-row");
}

#[test]
fn themes_can_want_other_groups() {
    let mut t = Test::new();
    t.send("?expand 0 app:g kind=form-group title=Reading");
    t.send("?expand 1 app:r kind=form-row in=app:g label=Size");
    let out = t.send("@appearance settings:look group-look=etched");
    has(&out, "@view app_-g-head class=\"absolute order-1");
    has(&out, "@view app_-r-line class=hidden");
    // What the app has in it stays.
    has_not(&out, "::");
    has_not(&out, "+view");
    assert_eq!(t.send("@appearance settings:look group-look=etched"), "");
    t.send("-form-row app:r");
    let out = t.send("@appearance settings:look ~group-look");
    has(&out, "-mt-px");
    has_not(&out, "app_-r-line");
}

#[test]
fn signs_on_buttons() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:x kind=button sign=close label=Close variant=ghost");
    has(&out, "+view app_-x-signa");
    has(&out, "skin-button-sign");
    has(&out, "aria-label=Close");
    has(&out, "w-control h-control");
    has_not(&out, "+text");
    has_not(&t.send("!pointerenter 0 app_-x-root"), "@text");
    let out = t.send("?expand 1 app:y kind=button sign=close label=Close variant=bubble");
    has(&out, " w-tool ");
    has(&out, "skin-button-sign");
    let out = t.send("?expand 2 app:z kind=button sign=what label=Close");
    has(&out, "content=Close");
}

#[test]
fn one_of_several() {
    let mut t = Test::new();
    let options = "options=\"a=First\nb=Second\nc=Third\"";
    let out = t.send(&format!("?expand 0 app:r kind=radio-group {options}"));
    has(&out, "content=Second");
    let out = t.send("!pointerdown 0 app_-r-root target=controls:app_-r-label1");
    has(&out, "!change 0 app:r value=b");
    let out = t.send("!keydown 0 app_-r-root key=ArrowUp");
    has(&out, "!change 1 app:r value=a");
    // There is nothing before the first one.
    has_not(&t.send("!keydown 1 app_-r-root key=ArrowUp"), "!change");

    let out = t.send(&format!("?expand 1 app:t kind=tabs {options} value=b"));
    has(&out, "::a {");
    has(&out, "+view app_-t-page0 class=hidden");
    // Until the app says otherwise, it stays there.
    let out = t.send("!pointerdown 1 app_-t-bar target=controls:app_-t-option2");
    has(&out, "!change 2 app:t value=c");
    has(&out, "@view app_-t-page2 class=hidden");
    has_not(&out, "::");
}

#[test]
fn steppers() {
    let mut t = Test::new();
    t.send("?expand 0 app:n kind=stepper min=0 max=1 step=0.1 default-value=0.2 unit=\" s\"");
    let out = t.send("!pointerdown 0 app_-n-more");
    has(&out, "!change 0 app:n value=0.3");
    has(&out, "content=\"0.3 s\"");
    has(&out, "+timer app_-n-hold delay=400");
    has(&out, "capture=true");
    let out = t.send("!fire 0 app_-n-hold");
    has(&out, "value=0.4");
    has(&out, "delay=60");
    has(&t.send("!pointerup 0 app_-n-more"), "-timer app_-n-hold");
    has_not(&t.send("!fire 1 app_-n-hold"), "!change");
    has(&t.send("!keydown 0 app_-n-root key=PageUp"), "value=1");
    has_not(&t.send("!keydown 1 app_-n-root key=ArrowUp"), "!change");
    has(&t.send("!keydown 2 app_-n-root key=Home"), "value=0");
}

#[test]
fn progress() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:p kind=progress-bar value=3 max=12 label=Copying");
    has(&out, "width=25.0%");
    has_not(&out, "+timer");
    let out = t.send("?expand 1 app:p kind=progress-bar");
    has(&out, "+timer app_-p-sweep");
    let out = t.send("!fire 0 app_-p-sweep");
    has(&out, "start-[60%]");
    has(&out, "+timer app_-p-sweep");
    has(
        &t.send("?expand 2 app:p kind=progress-bar state=paused"),
        "-timer",
    );
    has_not(&t.send("!fire 1 app_-p-sweep"), "+timer");
}

#[test]
fn shares() {
    let mut t = Test::new();
    let parts = "options=\"a=30 blue Apps\nb=10 orange Pictures\nc=0 gray None\" total=100";
    let out = t.send(&format!("?expand 0 app:s kind=share-bar {parts} legend"));
    for part in ["width=30.00%", "width=10.00%", "content=Pictures", "hidden"] {
        has(&out, part);
    }
    has_not(&out, "pointerdown");
    t.send(&format!(
        "?expand 1 app:s kind=share-bar {parts} selectable"
    ));
    let out = t.send("!pointerdown 0 app_-s-share1 seat=c:s");
    has(&out, "!change 0 app:s value=b seat=c:s");
    has(&out, "opacity-30");
    let out = t.send("!pointerdown 1 app_-s-share1 seat=c:s");
    has(&out, "!change 1 app:s value=\"\" seat=c:s");
    has_not(&out, "opacity-30");
}

#[test]
fn navigation() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:n kind=navigation-view title=Mail showing=content");
    has(&out, "::sidebar {");
    has(
        &out,
        "class=\"hidden translate-start-[-33.00%] @2xl:flex @2xl:w-[240px]",
    );
    has(&out, "+button app_-n-back");
    t.send("?expand 1 controls:app_-n-back kind=button variant=bubble label=Back");
    let out = t.send("!click 0 controls_-app_-n-back-root seat=c:s");
    has(&out, "!back 0 app:n seat=c:s");
    has_not(&out, "!press");
}

#[test]
fn places_have_an_address() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:n kind=navigation-view name=org.a panes=both route=\"/a/b\"");
    let root = |out: &str| {
        let mut lines = out.lines().map(str::to_owned);
        lines.find(|l| l.contains("view app_-n-root")).unwrap()
    };
    has(&root(&out), "route=\"/a/b\" route-name=n");
    has_not(&out, "route-part");
    let props = "name=org.a/info panes=both route-part=query route=history";
    let out = t.send(&format!("?expand 1 app:n kind=navigation-view {props}"));
    has(
        &root(&out),
        "route=history route-part=query route-name=info",
    );
    // It isn't said again each time that something else changes.
    has_not(&t.send("!resize 0 app_-n-root width=400"), "route");

    // The app says whether it has gone there, and only then whoever has asked hears of it.
    let out = t.send("!navigate 7 app_-n-root route=\"/c d\" seat=c:s");
    has(&out, "!navigate 0 app:n route=\"/c d\" seat=c:s");
    has_not(&out, "!ack");
    let out = t.send("!navigate 8 app_-n-root route=\"/e\"");
    has(&out, "!navigate 1 app:n");
    has(
        &t.send("!ack navigate 1 handled=true"),
        "!ack navigate 8 handled=true",
    );
    has(
        &t.send("!ack navigate 0 handled=false"),
        "!ack navigate 7 handled=false",
    );
    assert_eq!(t.send("!ack navigate 0 handled=true"), "", "only once");
}

#[test]
fn some_places_have_no_address() {
    let mut t = Test::new();
    for (i, props) in ["private", "private route=\"/a\"", ""].iter().enumerate() {
        let out = t.send(&format!("?expand {i} app:n kind=navigation-view {props}"));
        has_not(&out, "route");
        let out = t.send(&format!("!navigate {i} app_-n-root route=\"/b\""));
        has(&out, &format!("!ack navigate {i} handled=false"));
        has_not(&out, "!navigate");
    }
}

#[test]
fn it_says_what_has_no_route() {
    let mut sides = Sidebars::default();
    let props = |names: &[&str]| -> HashMap<String, String> {
        names.iter().map(|n| (n.to_string(), "x".into())).collect()
    };
    assert_eq!(sides.complaint("app:a", &props(&[])), None);
    sides.warn();
    assert_eq!(sides.complaint("app:a", &props(&["route"])), None);
    assert_eq!(sides.complaint("app:a", &props(&["private"])), None);
    let warning = sides.complaint("app:a", &props(&["name"])).unwrap();
    assert!(warning.starts_with("app: the navigation-view 'a' has neither"));
    assert_eq!(sides.complaint("app:a", &props(&[])), None);
    assert!(sides.complaint("app:b", &props(&[])).is_some());
}

/// A narrow one that shows the content, with a list in it
fn narrow() -> Test {
    let mut t = Test::new();
    t.send("?expand 0 app:n kind=navigation-view showing=content");
    let out = t.send("!resize 0 app_-n-root width=400 height=600");
    has(
        &out,
        "events=\"resize, scroll, keydown, auxclick, pointerdown capture\"",
    );
    t
}

#[test]
fn pages_slide() {
    let mut t = narrow();
    let out = t.send("?expand 1 app:n kind=navigation-view showing=sidebar");
    has(
        &out,
        "translate-start-[100.00%] opacity-100 @2xl:opacity-100 h-full",
    );
    has(&out, "transition=\"translate-start physics-spring(500,44)");
    has(&out, "+timer app_-n-slid delay=450");
    let out = t.send("!fire 0 app_-n-slid");
    has(
        &out,
        "@view app_-n-content class=\"hidden translate-start-[100.00%]",
    );
    has(&out, "~transition");
    // Not if only the window changes
    let out = t.send("!resize 1 app_-n-root width=900 height=600");
    has_not(&out, "physics-spring");
    let out = t.send("?expand 2 app:n kind=navigation-view showing=content");
    has_not(&out, "physics-spring");
    has_not(&out, "+timer");

    // It only fades for people who want less motion.
    let mut t = narrow();
    t.send("+appearance settings:look reduced-motion");
    let out = t.send("?expand 1 app:n kind=navigation-view showing=sidebar");
    has(
        &out,
        "translate-start-[0.00%] opacity-0 @2xl:opacity-100 h-full",
    );
    has(&out, "transition=\"opacity 150ms ease-out\"");
    has_not(&out, "physics-spring");
}

#[test]
fn swiping_back() {
    let root = "app_-n-root phase=move seat=c:s";
    let mut t = narrow();
    t.send(&format!("!scroll 0 {root} delta-x=9 delta-y=1"));
    // It is as far as the fingers are.
    let out = t.send(&format!("!scroll 1 {root} delta-x=199 delta-y=0"));
    has(&out, "handled=true");
    has(&out, "translate-start-[50.00%]");
    has_not(&out, "physics-spring");
    has_not(&out, "!back");
    let out = t.send("!scroll 2 app_-n-shield phase=end seat=c:s");
    has(&out, "!back 0 app:n seat=c:s");
    has(&out, "translate-start-[100.00%]");
    // Everyone can see already what the app says then.
    let out = t.send("?expand 1 app:n kind=navigation-view showing=sidebar");
    has_not(&out, "+timer");
    has_not(&t.send("!fire 0 app_-n-slid"), "+timer");

    // If the app stays there, the page comes back.
    let mut t = narrow();
    t.send(&format!("!scroll 0 {root} delta-x=300 delta-y=1"));
    has(
        &t.send("!scroll 1 app_-n-root phase=end seat=c:s"),
        "!back 0",
    );
    has(
        &t.send("!fire 0 app_-n-slid"),
        "+timer app_-n-slid delay=1500",
    );
    let out = t.send("!fire 1 app_-n-slid");
    has(&out, "translate-start-[0.00%]");
    has_not(&out, "!back");
}

#[test]
fn not_every_movement_goes_back() {
    let root = "app_-n-root phase=move seat=c:s";
    // Not far enough
    let mut t = narrow();
    t.send(&format!("!scroll 0 {root} delta-x=60 delta-y=1"));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let out = t.send("!scroll 1 app_-n-root phase=end seat=c:s");
    has_not(&out, "!back");
    has(&out, "translate-start-[0.00%]");
    // Down first
    t.send(&format!("!scroll 2 {root} delta-x=2 delta-y=-20"));
    let out = t.send(&format!("!scroll 3 {root} delta-x=300 delta-y=0"));
    has(&out, "handled=false");
    has_not(&out, "@view");
    t.send("!scroll 4 app_-n-root phase=end seat=c:s");
    // A wheel, or what goes on without fingers
    for phase in ["", "phase=momentum"] {
        let out = t.send(&format!(
            "!scroll 5 app_-n-root delta-x=300 delta-y=0 {phase}"
        ));
        has(&out, "handled=false");
    }
    // Nothing to go back to
    t.send("?expand 1 app:n kind=navigation-view showing=content can-go-back=false");
    let out = t.send(&format!("!scroll 6 {root} delta-x=300 delta-y=0"));
    has(&out, "handled=false");
}

#[test]
fn what_scrolls_sideways_keeps_that() {
    let mut t = narrow();
    t.send("?expand 1 app:s kind=scroll-view direction=horizontal");
    let sizes = "content-width=500 content-height=100 viewport-width=100 viewport-height=100";
    let moves = "phase=move seat=c:s delta-x=50 delta-y=0";
    let view = "app_-s-viewport";
    let out = t.send(&format!("!scroll 0 {view} {moves} scroll-x=20 {sizes}"));
    has(&out, "handled=true");
    // Now it is at its start, but it is still about that.
    let out = t.send(&format!("!scroll 1 {view} {moves} scroll-x=0 {sizes}"));
    has(&out, "handled=false");
    let out = t.send(&format!("!scroll 2 app_-n-root {moves}"));
    has(&out, "handled=false");
    t.send(&format!("!scroll 3 {view} phase=end seat=c:s {sizes}"));
    has(
        &t.send(&format!("!scroll 4 app_-n-root {moves}")),
        "handled=true",
    );

    // One that only scrolls down leaves it to others.
    let mut t = Test::new();
    t.scroll_view("");
    let sizes = "content-width=100 content-height=1000 viewport-width=100 viewport-height=100";
    let out = t.send(&format!("!scroll 0 {view} {moves} scroll-y=50 {sizes}"));
    has(&out, "handled=false");
    // What another one in it did isn't about it.
    let sizes = "content-width=50 content-height=900 viewport-width=50 viewport-height=50";
    let out = t.send(&format!(
        "!scroll 1 {view} phase=move delta-x=0 delta-y=-9 scroll-y=700 {sizes}"
    ));
    has(&out, "handled=false");
    has_not(&out, "@view");
}

#[test]
fn swiping_back_over_what_scrolls_down() {
    let mut t = narrow();
    t.send("?expand 1 app:s kind=scroll-view");
    let sizes = "content-width=100 content-height=1000 viewport-width=100 viewport-height=100";
    let at = "app_-s-viewport phase=move seat=c:s scroll-y=50";
    // A Mac says that fingers are there before they move, and they tremble a bit.
    for by in ["delta-x=0 delta-y=0", "delta-x=1 delta-y=-2"] {
        let out = t.send(&format!("!scroll 0 {at} {by} {sizes}"));
        has(&out, "handled=true");
    }
    let root = "app_-n-root phase=move seat=c:s delta-y=0";
    t.send(&format!("!scroll 1 {root} delta-x=7"));
    let out = t.send(&format!("!scroll 2 {root} delta-x=200"));
    has(&out, "handled=true");
    has(&out, "translate-start-[50.00%]");
    // The page is drawn on its own as long as it moves, to be cut off at the corners of the window.
    has(&out, "clip-corners=true");
    has(
        &t.send("!scroll 3 app_-n-shield phase=end seat=c:s"),
        "!back 0",
    );
    t.send("?expand 2 app:n kind=navigation-view showing=sidebar");
    has(&t.send("!fire 0 app_-n-slid"), "~clip-corners");
}

#[test]
fn innermost_page_goes_back() {
    let mut t = Test::new();
    for (n, id) in ["n", "i"].into_iter().enumerate() {
        t.send(&format!(
            "?expand {n} app:{id} kind=navigation-view panes=content"
        ));
        t.send(&format!("!resize {n} app_-{id}-root width=400 height=600"));
    }
    let finger = "pointer-id=101 pointer-type=touch seat=c:s client-y=50";
    for (n, id) in ["n", "i"].into_iter().enumerate() {
        let press = format!("!pointerdown {n} app_-{id}-root x=5 client-x=5 {finger}");
        has(&t.send(&press), "pointermove capture");
    }
    let moved = |t: &mut Test, seq: u32, id: &str, x: u32| {
        let at = format!("app_-{id}-root x={x} client-x={x} {finger}");
        t.send(&format!("!pointermove {seq} {at}"))
    };
    has(&moved(&mut t, 0, "n", 200), "handled=false");
    let out = moved(&mut t, 1, "i", 200);
    has(&out, "handled=true");
    has(&out, ".capture app_-i-root pointer-id=101");
    let out = t.send(&format!(
        "!pointerup 0 app_-i-root x=200 client-x=200 {finger}"
    ));
    has(&out, "!back 0 app:i seat=c:s");
    has_not(&out, "app:n");

    // The other way round
    t.send("?expand 2 app:o kind=navigation-view panes=content first=content");
    let out = t.send("?expand 3 app:o kind=navigation-view panes=sidebar first=content");
    has(&out, "flex flex-row-reverse");
    let (content, side) = (out.find("app_-o-content"), out.find("app_-o-side"));
    assert!(content < side, "{out}");
    has(&out, "bg-surface translate-start-[-33.00%]");

    // Keys, and the button of a mouse
    let out = t.send("!keydown 0 app_-n-root key=[ mod-ctrl seat=c:s");
    has(&out, "!back 1 app:n seat=c:s");
    has(&t.send("!auxclick 0 app_-n-root button=3"), "!back 2 app:n");
    has_not(&t.send("!auxclick 1 app_-n-root button=1"), "!back");
}

#[test]
fn sidebars_can_be_resized_and_closed() {
    let mut t = Test::new();
    let props = "kind=navigation-view name=org.a panes=both sidebar-width=200 collapsible";
    let out = t.send(&format!("?expand 0 app:n {props}"));
    has(&out, "+setting sides_-set-0 domain=sidebars key=org.a");
    has(&out, "flex w-[200px] flex-row");
    has(&out, "safe-corners=\"start 0 inherit inherit inherit\"");
    // What someone has chosen before
    let out = t.send("!change 0 controls:sides_-set-0 value=220");
    has(&out, "@view app_-n-inner class=\"flex w-[220px]");
    has_not(&out, "transition-");

    let out = t.send("!pointerdown 0 app_-n-grip client-x=220");
    has(&out, "capture=true");
    let out = t.send("!pointermove 0 app_-n-grip client-x=250");
    has(&out, "flex w-[250px] flex-row");
    has_not(&out, ".set");
    // As wide as it can be
    has(
        &t.send("!pointermove 1 app_-n-grip client-x=900"),
        "flex w-[360px]",
    );
    t.send("!pointermove 2 app_-n-grip client-x=250");
    let out = t.send("!pointerup 0 app_-n-grip client-x=250");
    has(&out, ".set sides_-set-0 value=250");
    let out = t.send("!dblclick 0 app_-n-grip");
    has(&out, "flex w-[200px]");
    has(&out, ".unset sides_-set-0");

    // Someone makes it so narrow that it closes.
    t.send("!pointerdown 1 app_-n-grip client-x=200");
    let out = t.send("!pointermove 3 app_-n-grip client-x=20");
    has(&out, "flex w-[0px] flex-row");
    has(&out, "transition-all");
    has(&out, "+timer app_-n-gone");
    let out = t.send("!pointerup 1 app_-n-grip seat=c:s");
    has(&out, "!change 0 app:n collapsed=true seat=c:s");
    has_not(&out, ".set");
    has(
        &t.send("!fire 0 app_-n-gone"),
        "@view app_-n-inner class=\"hidden",
    );

    // And opens it again with a button, as wide as before.
    t.send("?expand 1 app:b kind=button label=Sidebar toggles=n");
    let out = t.send("!click 0 app_-b-root seat=c:s");
    has(&out, "!change 1 app:n collapsed=false seat=c:s");
    has(&out, "flex w-[200px] flex-row");
    has_not(&out, "!press");
    has(&t.send(".toggle app:n"), "!change 2 app:n collapsed=true");
}

#[test]
fn sources_in_bands() {
    let mut t = Test::new();
    t.send("+appearance settings:a direction=vertical");
    t.send("?expand 0 app:l kind=source-list count=5 selected=1");
    let item = "kind=source-item in=app:l";
    t.send(&format!(
        "?expand 1 app:a {item} index=0 label=Places heading"
    ));
    for (i, id) in ["b", "c", "d", "e"].iter().enumerate() {
        let (seq, index) = (i + 2, i + 1);
        t.send(&format!(
            "?expand {seq} app:{id} {item} index={index} label={id}"
        ));
    }
    // The next line is at the right.
    let out = t.send("!keydown 0 app_-l-root key=ArrowRight");
    has(&out, "!select 0 app:l selected=2");
    let out = t.send("!keydown 1 app_-l-root key=ArrowLeft");
    has(&out, "!select 1 app:l selected=1");
}

#[test]
fn lists_in_bands() {
    let mut t = Test::new();
    t.send("?expand 0 app:l kind=list-view count=1000 item-height=20");
    t.send("?expand 1 controls:app_-l-scroll kind=scroll-view");
    t.send("+appearance settings:a direction=vertical");
    // One row of tall lines, if there is space to the side.
    let out = t.send("!resize 0 controls_-app_-l-scroll-viewport width=400 height=200 writing=vertical-lr turned");
    has_not(&out, "flow-normal");
    has(&out, "!range");
    // It is high and narrow now.
    let out = t.send("!resize 1 controls_-app_-l-scroll-viewport width=200 height=600 writing=vertical-lr turned");
    has(&out, "flow-normal");
    let out = t.send("!resize 2 controls_-app_-l-scroll-viewport width=400 height=200");
    has(&out, "flow-auto");
    // What is around it can be for something else, such as the characters of a Latin font.
    t.send("?expand 2 app:k kind=list-view count=1000 item-height=20");
    t.send("?expand 3 controls:app_-k-scroll kind=scroll-view");
    let out = t.send("!resize 3 controls_-app_-k-scroll-viewport width=200 height=600");
    has_not(&out, "flow-normal");
    has(&out, "!range");
    // All of a grid that says its height can be seen, so it isn't at the side.
    t.send("?expand 4 app:g kind=grid-view count=12 item-height=118 height=122");
    t.send("?expand 5 controls:app_-g-scroll kind=scroll-view");
    let out = t.send("!resize 5 controls_-app_-g-scroll-viewport width=122 height=440 writing=vertical-lr turned");
    has_not(&out, "flow-normal");
    has(&out, "!range");
    // Nothing of that is left if the language changes.
    t.send("!resize 4 controls_-app_-l-scroll-viewport width=200 height=600 writing=vertical-lr turned");
    let out = t.send("@appearance settings:a ~direction");
    has_not(&out, "flow-normal");
}

#[test]
fn sources() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:l kind=source-list count=4 selected=1");
    has(&out, "!range 0 app:l first=0 last=3");
    let item = "kind=source-item in=app:l";
    let head = "label=Places heading collapsible";
    t.send(&format!("?expand 1 app:a {item} index=0 {head}"));
    let out = t.send(&format!("?expand 2 app:b {item} index=1 label=Home icon=x"));
    has(&out, "skin-side-item skin-side-item-selected");
    has(&out, "+icon app_-b-icon name=x");
    t.send(&format!("?expand 3 app:c {item} index=2 label=Music"));
    let out = t.send(&format!(
        "?expand 4 app:d {item} index=3 heading label=More"
    ));
    has_not(&out, "app_-d-arrow");

    let out = t.send("!pointerdown 0 app_-c-root seat=c:s");
    has(&out, "!select 0 app:l selected=2 current=2 seat=c:s");
    let out = t.send("!keydown 0 app_-l-root key=ArrowUp");
    has(&out, "!select 1 app:l selected=1 current=1");
    has(&out, ".reveal app_-b-root");
    // There is nothing but headings above it.
    has_not(&t.send("!keydown 1 app_-l-root key=ArrowUp"), "!select");
    has(
        &t.send("!keydown 2 app_-l-root key=Enter"),
        "!open 0 app:l index=1",
    );

    let out = t.send("!pointerdown 1 app_-a-root");
    has(&out, "@view app_-c-root class=\"hidden");
    has(&out, "!change 0 app:a collapsed=true");
    has_not(&out, "!select");
    has(
        &t.send("!pointerdown 2 app_-a-root"),
        "@view app_-c-root class=\"flex",
    );
    has(&t.send(".select app:l selected=2"), ".reveal app_-c-root");

    let more = "action=Eject action-icon=y";
    let out = t.send(&format!("?expand 5 app:c {item} index=2 label=Disk {more}"));
    has(&out, "+button app_-c-action icon=y label=Eject");
    t.send("?expand 6 controls:app_-c-action kind=button variant=ghost label=Eject");
    let out = t.send("!click 0 controls_-app_-c-action-root");
    has(&out, "!press 0 app:c");
}

#[test]
fn tables() {
    let mut t = Test::new();
    let props =
        "kind=list-view count=2 columns=\"name=Name 200\nsize=File size 80 right\nkind=Kind\"";
    let out = t.send(&format!("?expand 0 app:l {props} sort=name"));
    has(&out, "content=\"File size\"");
    has(&out, "+view app_-l-g1");
    has_not(&out, "+view app_-l-g2");
    let out = t.send("?expand 1 app:i kind=list-item in=app:l index=0");
    has(&out, "::size {");
    has(
        &out,
        "+view app_-i-c0 class=\"h-full flex-row items-center px-item overflow-clip shrink-0\" width=200",
    );
    let out = t.send("!pointerdown 0 app_-l-h0");
    has(&out, "!sort 0 app:l column=name descending");
    has(
        &t.send("!pointerdown 1 app_-l-h1"),
        "!sort 1 app:l column=size\n",
    );
    let out = t.send("!pointerdown 2 app_-l-g0 client-x=100");
    has(&out, "capture=true");
    let out = t.send("!pointermove 0 app_-l-g0 client-x=130");
    has(&out, "@view app_-i-c0 width=230");
    has(&out, "@view app_-l-g1 start=311");
    let out = t.send("!pointerup 0 app_-l-g0");
    has(
        &out,
        "!columns 0 app:l widths=\"name=230 size=80 kind=120\"",
    );
    // The first one is narrower if there isn't enough space.
    t.send("?expand 3 controls:app_-l-scroll kind=scroll-view");
    let resize = "!resize 0 controls_-app_-l-scroll-viewport height=100 content-width=100 \
                  content-height=60 width";
    has(
        &t.send(&format!("{resize}=350")),
        "@view app_-i-c0 width=138",
    );
    has(
        &t.send(&format!("{resize}=900")),
        "@view app_-i-c0 width=230",
    );
    // It stays that way.
    has(&t.send(&format!("?expand 2 app:l {props}")), "width=230");
}

/// While someone drags the thumb, an app is asked for where it is now, not for all places
/// on the way there.
#[test]
fn one_range_after_the_other() {
    let mut t = Test::new();
    t.send("?expand 0 app:l kind=list-view count=1000 item-height=20");
    t.send("?expand 1 controls:app_-l-scroll kind=scroll-view");
    let view = "controls_-app_-l-scroll-viewport";
    let out = t.send(&format!("!resize 0 {view} width=300 height=100"));
    has(&out, "!range 0 app:l first=0 last=12");
    let mut seq = 2;
    let mut make = |t: &mut Test, index: u32| {
        seq += 1;
        t.send(&format!(
            "?expand {seq} app:i{index} kind=list-item in=app:l index={index}"
        ))
    };
    make(&mut t, 0);
    make(&mut t, 12);
    has_not(&t.send("!ack range 0 handled=true"), "!range");

    let sizes = "content-height=20000 viewport-height=100 content-width=300 viewport-width=300";
    let scroll = |t: &mut Test, y: u32| t.send(&format!("!scroll 0 {view} scroll-y={y} {sizes}"));
    // First only what is seen there
    has(&scroll(&mut t, 4000), "!range 1 app:l first=198 last=205");
    for y in [6000, 8000, 10000] {
        let out = scroll(&mut t, y);
        has(&out, "!ack scroll 0");
        has_not(&out, "!range");
        has_not(&out, "app_-i0-root");
    }
    // One that isn't waited for any more
    has_not(&t.send("!ack range 0 handled=true"), "!range");
    make(&mut t, 198);
    make(&mut t, 205);
    let out = t.send("!ack range 1 handled=true");
    has(&out, "!range 2 app:l first=498 last=505");
    // Then what is around it, once these items are there, which can be after the answer.
    let out = t.send("!ack range 2 handled=true");
    has_not(&out, "!range");
    has(&out, "+timer app_-l-late");
    has_not(&make(&mut t, 498), "!range");
    has(&make(&mut t, 505), "!range 3 app:l first=492 last=512");
    // Those that don't come at all
    t.send("!ack range 3 handled=true");
    scroll(&mut t, 0);
    let out = t.send("!fire 0 app_-l-late");
    has(&out, "!range 4 app:l first=0 last=5");
}

#[test]
fn lists() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:l kind=list-view count=1000 item-height=20 selection=multiple");
    assert!(out.contains("height=20000"), "{out}");
    assert!(!out.contains("!range"), "{out}");
    t.send("?expand 1 controls:app_-l-scroll kind=scroll-view");
    let view = "controls_-app_-l-scroll-viewport";
    let out = t.send(&format!("!resize 0 {view} width=300 height=100"));
    assert!(out.contains("!range 0 app:l first=0 last=12"), "{out}");
    for i in 0..4 {
        let out = t.send(&format!(
            "?expand {} app:i{i} kind=list-item in=app:l index={i}",
            i + 2
        ));
        assert!(out.contains(&format!("top={}", i * 20)), "{out}");
    }

    // The app is asked again only once what it made isn't enough.
    let scroll = "content-height=20000 viewport-height=100 content-width=300 viewport-width=300";
    let out = t.send(&format!("!scroll 0 {view} scroll-y=40 {scroll}"));
    assert!(!out.contains("!range"), "{out}");
    let out = t.send(&format!("!scroll 1 {view} scroll-y=1000 {scroll}"));
    assert!(out.contains("!range 1 app:l first=42 last=62"), "{out}");
    t.send(&format!("!scroll 2 {view} scroll-y=0 {scroll}"));

    let item = |i| format!("app_-i{i}-root");
    let out = t.send(&format!("!pointerdown 0 {} button=0 seat=c:s", item(1)));
    assert!(
        out.contains("!select 0 app:l selected=1 current=1 seat=c:s"),
        "{out}"
    );
    assert!(out.contains("!ack pointerdown 0 handled=true"), "{out}");
    let out = t.send(&format!("!pointerdown 1 {} button=0 mod-shift", item(3)));
    assert!(out.contains("selected=1-3 current=3"), "{out}");
    let out = t.send(&format!("!pointerdown 2 {} button=0 mod-ctrl", item(2)));
    assert!(out.contains(r#"selected="1 3""#), "{out}");
    // For a menu
    let out = t.send(&format!("!pointerdown 3 {} button=2", item(3)));
    assert!(
        !out.contains("!select") && out.contains("handled=false"),
        "{out}"
    );
    let out = t.send("!pointerdown 4 app_-l-root button=2");
    assert!(!out.contains("!select"), "{out}");

    let out = t.send("!keydown 0 app_-l-root key=End");
    assert!(out.contains("selected=999"), "{out}");
    assert!(out.contains(&format!(".scroll-to {view} y=19912")), "{out}");
    let out = t.send("!keydown 1 app_-l-root key=ArrowRight");
    assert!(out.contains("!ack keydown 1 handled=false"), "{out}");
    let out = t.send("!keydown 2 app_-l-root key=Enter");
    assert!(out.contains("!open 0 app:l index=999"), "{out}");

    // Those that are gone aren't selected any more.
    t.send("?expand 9 app:l kind=list-view count=3 item-height=20 selection=multiple");
    let out = t.send("!keydown 3 app_-l-root key=a mod-ctrl");
    assert!(out.contains("selected=0-2"), "{out}");
}

/// A list of `count` items with the first ones made
fn list(props: &str) -> Test {
    let mut t = Test::new();
    t.send(&format!(
        "?expand 0 app:l kind=list-view item-height=20 {props}
         ?expand 1 controls:app_-l-scroll kind=scroll-view
         !resize 0 controls_-app_-l-scroll-viewport width=300 height=100"
    ));
    for i in 0..10 {
        let seq = i + 2;
        t.send(&format!(
            "?expand {seq} app:i{i} kind=list-item in=app:l index={i}"
        ));
    }
    t
}

/// Some apps say `selected` again after each `!select`.
#[test]
fn selections_go_on_from_where_they_began() {
    let mut t = list("count=100 selection=multiple");
    let say = |t: &mut Test, selected: &str| {
        t.send(&format!(
            "?expand 20 app:l kind=list-view item-height=20 count=100 selection=multiple \
             selected={selected}"
        ));
    };
    t.send("!pointerdown 0 app_-i7-root button=0");
    say(&mut t, "7");
    let out = t.send("!keydown 0 app_-l-root key=ArrowUp mod-shift");
    has(&out, "selected=6-7 current=6");
    say(&mut t, "6-7");
    let out = t.send("!keydown 1 app_-l-root key=ArrowUp mod-shift");
    has(&out, "selected=5-7 current=5");
    // What the app decides about is where it begins.
    say(&mut t, "2");
    let out = t.send("!keydown 2 app_-l-root key=ArrowDown mod-shift");
    has(&out, "selected=2-3 current=3");

    // Where it began can be gone.
    t.send("!pointerdown 1 app_-i9-root button=0");
    t.send("?expand 21 app:l kind=list-view item-height=20 count=5 selection=multiple");
    let out = t.send("!pointerdown 2 app_-i2-root button=0 mod-shift");
    has(&out, "selected=0-2");
}

#[test]
fn lists_that_get_shorter() {
    let mut t = list("count=1000");
    t.send(
        "!scroll 0 controls_-app_-l-scroll-viewport scroll-y=8000 content-height=20000 \
         viewport-height=100 content-width=300 viewport-width=300",
    );
    let out = t.send("?expand 20 app:l kind=list-view item-height=20 count=10");
    has(&out, "first=0 last=9");
}

#[test]
fn items_get_other_indices_while_pressed() {
    let mut t = list("count=100 draggable");
    let at = "button=0 client-x=10 client-y=10 x=10 y=10";
    t.send(&format!("!pointerdown 0 app_-i3-root {at}"));
    t.send("?expand 20 app:i3 kind=list-item in=app:l index=4");
    let away = "client-x=90 client-y=10 x=90 y=10";
    let out = t.send(&format!("!pointermove 0 app_-i3-root {away}"));
    has(&out, "!dragstart 0 app:l index=4");
    // Nor is one dragged that is gone.
    t.send(&format!("!pointerdown 1 app_-i5-root {at}"));
    t.send("-list-item app:i5");
    let out = t.send(&format!("!pointermove 1 app_-i6-root {away}"));
    has_not(&out, "!dragstart");
}

#[test]
fn ids_that_begin_like_those_of_other_controls() {
    let mut t = Test::new();
    t.send("?expand 0 app:mode kind=segmented options=\"a=A\nb=B\"");
    t.send("?expand 1 app:mode-reset kind=button label=Reset");
    t.send("?expand 2 app:s kind=select options=a disabled=false");
    t.send("?expand 3 app:s-more kind=button label=More");
    for (i, id) in ["mode-reset", "s-more"].iter().enumerate() {
        t.send(&format!("!pointerdown {i} app_-{id}-root button=0"));
        let out = t.send(&format!("!click {i} app_-{id}-root"));
        has(&out, &format!("!press {i} app:{id}"));
    }
    let out = t.send("!pointerdown 2 app_-s-root button=0");
    has(&out, "handled=true");
}

#[test]
fn controls_that_are_off_forget_the_pointer() {
    let mut t = Test::new();
    let usual = t.send("?expand 0 app:s kind=switch checked=false");
    t.send("!pointerenter 0 app_-s-root !pointerdown 0 app_-s-root button=0");
    t.send("?expand 1 app:s kind=switch checked=false disabled");
    t.send("!pointerleave 0 app_-s-root");
    let out = t.send("?expand 2 app:s kind=switch checked=false");
    assert_eq!(out.replace(".expand 2", ""), usual.replace(".expand 0", ""));
}

#[test]
fn other_tabs_close_while_one_is_held() {
    let mut t = Test::new();
    t.send(&TABS.replace("new overview", "active=c order='a b c'"));
    let press = "button=0 client-x=10 client-y=10 width=96 height=28 seat=c:s";
    t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
    t.send("!pointermove 0 app_-v-tv-i-b client-x=20 client-y=10");
    t.send("-tab app:a");
    has_not(&t.send("!pointerup 0 app_-v-tv-i-b"), "!move");
}

#[test]
fn selects_show_the_focus() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=select options=\"a=A\nb=B\"");
    has(&t.send("!focus 0 app_-s-root"), "skin-select-focus");
    has_not(&t.send("!blur 0 app_-s-root"), "skin-select-focus");
    // It hears about that also while it can't be used.
    t.send("!focus 1 app_-s-root ?expand 1 app:s kind=select options=a disabled");
    t.send("!blur 1 app_-s-root");
    let out = t.send("?expand 2 app:s kind=select options=a");
    has_not(&out, "skin-select-focus");
    has(&out, "focusable=controls");
}

#[test]
fn keys_on_buttons() {
    let mut t = Test::new();
    let root = "app_-b-root";
    has(
        &t.send("?expand 0 app:b kind=button label=B class=w-9"),
        "focusable=controls",
    );
    let out = t.send(&format!("!focus 0 {root} seat=c:s"));
    // What the app says about its place comes after it.
    has(&out, "skin-button-focus w-9");
    let out = t.send(&format!("!keydown 0 {root} key=' ' seat=c:s"));
    has(&out, "!ack keydown 0 handled=true");
    has(&out, "skin-button-pressed");
    has_not(&out, "!press");
    let out = t.send(&format!("!keydown 1 {root} key=' ' repeat seat=c:s"));
    has(&out, "handled=true");
    let out = t.send(&format!("!keyup 0 {root} key=' ' seat=c:s"));
    has(&out, "!ack keyup 0 handled=true");
    has(&out, "!press 0 app:b seat=c:s");
    assert!(!t.0.daemon.get("app:b").unwrap().pressed());

    // One can think better of it.
    t.send(&format!("!keydown 2 {root} key=' '"));
    let out = t.send(&format!("!keydown 3 {root} key=Escape"));
    has(&out, "!ack keydown 3 handled=true");
    has_not(&t.send(&format!("!keyup 1 {root} key=' '")), "!press");
    t.send(&format!("!keydown 4 {root} key=' '"));
    has_not(&t.send(&format!("!blur 0 {root}")), "skin-button-focus");
    has_not(&t.send(&format!("!keyup 2 {root} key=' '")), "!press");
    // It was held before the button had the focus.
    t.send(&format!("!keydown 5 {root} key=' ' repeat"));
    has_not(&t.send(&format!("!keyup 3 {root} key=' '")), "!press");

    // These are for the window. If it doesn't want Enter, there is a click.
    let out = t.send(&format!(
        "!keydown 6 {root} key=Enter !keydown 7 {root} key=Escape !keydown 8 {root} key=' ' mod-ctrl"
    ));
    assert_eq!(out.matches("handled=false").count(), 3, "{out}");
    let out = t.send(&format!("!click 0 {root} target={root} seat=c:s"));
    has(&out, "!press 1 app:b seat=c:s");
    let out = t.send("?expand 1 app:b kind=button label=B disabled");
    has_not(&out, "focusable");
}

#[test]
fn focus_in_groups_of_buttons() {
    let mut t = Test::new();
    has(&t.send("?expand 0 app:g kind=button-group"), "focus-group");
    t.send("?expand 1 app:b kind=button in=app:g icon=x label=B");
    // The group would cut it off if it was around the button itself.
    let out = t.send("!focus 0 app_-b-root");
    has(&out, "@view app_-b-back");
    has(&out, "skin-button-focus");
    has_not(&out, "app_-b-root");
    has(&t.send("?expand 2 app:t kind=toolbar"), "focus-group");
}

#[test]
fn a_controller_has_a_ring_of_its_own() {
    let mut t = Test::new();
    t.send("?expand 0 app:c kind=checkbox label=C");
    has_not(
        &t.send("!focus 0 app_-c-root directional"),
        "skin-focus-ring",
    );
    t.send("!blur 0 app_-c-root");
    has(&t.send("!focus 1 app_-c-root"), "skin-focus-ring");

    // In a sidebar, it is around the row where one is.
    t.send("?expand 1 app:l kind=source-list count=2 selected=1");
    let row = |i| {
        format!(
            "?expand {} app:i{i} kind=source-item in=app:l index={i} label=R",
            i + 2
        )
    };
    has_not(&t.send(&row(0)), "focus-mark");
    has(&t.send(&row(1)), "focus-mark");
    let out = t.send("!keydown 0 app_-l-root key=ArrowUp");
    has(&out, "focus-mark");
    has(&out, "~focus-mark");
}

#[test]
fn keys_on_checkboxes_and_sliders() {
    let mut t = Test::new();
    t.send("?expand 0 app:c kind=checkbox label=C");
    has(&t.send("!focus 0 app_-c-root"), "skin-focus-ring");
    t.send("!keydown 0 app_-c-root key=' '");
    let out = t.send("!keyup 0 app_-c-root key=' '");
    has(&out, "!change 0 app:c checked=true");

    let out = t.send("?expand 1 app:s kind=slider min=0 max=1 step=0.1 default-value=0.5");
    has(&out, "focus-group");
    let root = "app_-s-root";
    has(
        &t.send(&format!("!focus 1 {root}")),
        "skin-slider-track skin-focus-ring",
    );
    let mut key = |key: &str| t.send(&format!("!keydown 1 {root} key={key}"));
    let out = key("ArrowRight");
    has(&out, "!input 0 app:s value=0.6");
    has(&out, "!change 1 app:s value=0.6");
    has(&key("Home"), "!change 2 app:s value=0");
    let out = key("ArrowDown");
    has(&out, "handled=true");
    has_not(&out, "!change");
    has(&key("PageUp"), "!change 3 app:s value=1");
    has(&key("x"), "handled=false");
}

#[test]
fn separators_in_the_menu_of_a_select() {
    let mut t = Test::new();
    let options = "options=\"-\na=A\n-\n-\nb=B\nc=C\n-\" icons=\"\nsf:star\n\"";
    t.send(&format!("?expand 0 app:s kind=select {options}"));
    let out = t.send("!pointerdown 0 app_-s-root button=0");
    assert_eq!(out.matches("type=separator").count(), 1, "{out}");
    let at = |part: &str| {
        out.find(part)
            .unwrap_or_else(|| panic!("no {part} in {out}"))
    };
    assert!(at("app_-s-option0") < at("app_-s-line1"), "{out}");
    assert!(at("app_-s-line1") < at("app_-s-option1"), "{out}");
    // They don't count, neither for icons nor for what was chosen.
    has(&out, "label=B type=radio icon=sf:star");
    let out = t.send("!activate 0 app_-s-option1");
    has(&out, "!change 0 app:s value=b");
}

#[test]
fn options_that_change_while_the_menu_is_open() {
    let mut t = Test::new();
    t.send("?expand 0 app:s kind=select options=\"a=A\nb=B\nc=C\"");
    t.send("!pointerdown 0 app_-s-root button=0");
    t.send("?expand 1 app:s kind=select options=\"a=A\nc=C\"");
    let out = t.send("!activate 0 app_-s-option1");
    assert!(!out.contains("!change"), "{out}");
    let out = t.send("!activate 1 app_-s-option2");
    assert!(out.contains("!change 0 app:s value=c"), "{out}");
}

#[test]
fn enter_only_opens_what_is_selected() {
    let mut t = Test::new();
    t.send("?expand 0 app:l kind=list-view count=3 item-height=20");
    t.send("!keydown 0 app_-l-root key=ArrowDown");
    assert!(
        t.send("!keydown 1 app_-l-root key=Enter")
            .contains("!open 0 app:l")
    );
    t.send("!pointerdown 0 app_-l-root button=0");
    let out = t.send("!keydown 2 app_-l-root key=Enter");
    assert!(
        !out.contains("!open") && out.contains("handled=false"),
        "{out}"
    );
}

#[test]
fn selects() {
    let mut t = Test::new();
    let props = "kind=select options=\"a=First\nb\nc=Third\" value=b class=w-40";
    let out = t.send(&format!("?expand 3 app:s {props}"));
    has(&out, ".expand 3 {");
    has(&out, "content=b");
    has(
        &t.send("!pointerdown 0 app_-s-root button=2"),
        "handled=false",
    );
    let out = t.send("!pointerdown 1 app_-s-root button=0 seat=c:s");
    has(
        &out,
        "+popup app_-s-popup at=app_-s-root match-width choice seat=c:s",
    );
    has(&out, "+menu-item app_-s-option1 label=b type=radio checked");
    has(&out, "+menu-item app_-s-option2 label=Third type=radio\n");
    // It still has the value that the app gave it.
    let out = t.send("!activate 0 app_-s-option2 seat=c:s");
    has(&out, "!change 0 app:s value=c seat=c:s");
    has(&out, "content=b");
    has(&t.send("!close 0 app_-s-popup"), "-popup app_-s-popup");
    has(
        &t.send(&format!("?expand 4 app:s {props}").replace("value=b", "value=c")),
        "Third",
    );

    // Without a value, it keeps what was chosen.
    t.send("?expand 5 app:u kind=select options=\"a\nb\"");
    t.send("!keydown 0 app_-u-root key=Enter");
    has(&t.send("!activate 1 app_-u-option0"), "content=a");
    has(&t.send("-select app:u"), "-popup app_-u-popup");
    t.send("?expand 6 app:d kind=select options=a disabled");
    has(
        &t.send("!pointerdown 2 app_-d-root button=0"),
        "handled=false",
    );
}

#[test]
fn selects_with_icons() {
    let mut t = Test::new();
    let props = "kind=select options=\"a=First\nb\nc=Third\" icons=\"app:x sf:app\n\n$img(app:3)\"";
    let out = t.send(&format!("?expand 0 app:s {props} default-value=a"));
    has(&out, "+icon app_-s-icon name=\"app:x sf:app\" size=16");
    let out = t.send("!pointerdown 0 app_-s-root button=0");
    has(&out, "label=First type=radio checked icon=\"app:x sf:app\"");
    has(&out, "label=b type=radio\n");
    has(&out, "icon=$img(app:3)");
    // One without an icon has no space for it.
    let out = t.send("!activate 0 app_-s-option1");
    has(&out, "+view app_-s-sign class=hidden");
    let out = t.send("!activate 1 app_-s-option2");
    has(&out, "background-image=$img(app:3)");
}

#[test]
fn grids() {
    let mut t = Test::new();
    t.send("?expand 0 app:g kind=grid-view count=10 item-width=100 item-height=100 selected=0");
    t.send("?expand 1 controls:app_-g-scroll kind=scroll-view");
    let view = "controls_-app_-g-scroll-viewport";
    let out = t.send(&format!("!resize 0 {view} width=420 height=150"));
    assert!(out.contains("height=300"), "{out}");
    let out = t.send("?expand 2 app:i kind=list-item in=app:g index=5");
    assert!(
        out.contains("start=107.5") || out.contains("start=107"),
        "{out}"
    );
    // One that comes out of another one, a row above it and next to that
    let moves = "moves=\"start 280ms ease-out\" from=0";
    let out = t.send(&format!(
        "?expand 3 app:j kind=list-item in=app:g index=5 {moves}"
    ));
    has(&out, "transition=\"start 280ms ease-out\"");
    has(
        &out,
        "enter=\"translate-start-[-105px] translate-y-[-100px]",
    );
    let mut press = |key: &str| t.send(&format!("!keydown 0 app_-g-root key={key}"));
    assert!(press("ArrowRight").contains("selected=1"));
    assert!(press("ArrowDown").contains("selected=5"));
    assert!(press("End").contains("selected=9"));
    assert!(press("ArrowUp").contains("selected=5"));
    assert!(press("ArrowRight").contains("selected=6"));
    // Nothing is below it, but there is another row.
    assert!(press("ArrowDown").contains("selected=9"));
}

#[test]
fn grids_keep_their_columns_while_hidden() {
    let mut t = Test::new();
    t.send("?expand 0 app:g kind=grid-view count=10 item-width=100 item-height=100");
    t.send("?expand 1 controls:app_-g-scroll kind=scroll-view");
    let view = "controls_-app_-g-scroll-viewport";
    t.send(&format!("!resize 0 {view} width=420 height=150"));
    for (width, height) in [(0, 0), (420, 150)] {
        let out = t.send(&format!("!resize 1 {view} width={width} height={height}"));
        assert!(!out.contains("app_-g-content"), "{out}");
    }
}

#[test]
fn lines_are_as_high_as_in_the_theme() {
    let mut t = Test::new();
    t.send("+appearance settings:look item-size=20");
    has(
        &t.send("?expand 0 app:l kind=list-view count=3"),
        "height=60",
    );
    let high = t.send("?expand 1 app:h kind=list-view count=3 item-height=46");
    has(&high, "height=138");
    let exact = t.send("?expand 2 app:e kind=list-view count=3 item-height=26 exact");
    has(&exact, "height=78");
    has(
        &t.send("+appearance settings:look"),
        "@view app_-l-content height=84",
    );
}

/// Several buttons share a bubble, and know that they are in it.
#[test]
fn button_group() {
    let mut t = Test::new();
    let group = t.send("?expand 0 app:past kind=button-group separators");
    assert!(
        group.contains("skin-group skin-group-lines") && group.contains("::_"),
        "{group}"
    );
    let back = t.send(
        "?expand 1 app:back kind=button in=app:past icon='sf:arrow.left' label=Back disabled",
    );
    assert!(
        back.contains("+icon ") && back.contains("name=sf:arrow.left"),
        "{back}"
    );
    assert!(
        back.contains("skin-group-line") && !back.contains("pointerdown"),
        "{back}"
    );
    let forward = t.send("?expand 2 app:forward kind=button in=app:past label=Forward selected");
    assert!(forward.contains("content=Forward") && forward.contains("skin-bubble-selected"));
    let root = "app_-forward-root";
    let out = t.send(&format!("!click 0 {root} seat=c:s"));
    assert!(
        out.contains("!press ") && out.contains("app:forward"),
        "{out}"
    );
    // Themes can show that nothing in it can be pressed.
    assert!(!out.contains("skin-group-idle"), "{out}");
    let out = t.send("?expand 6 app:forward kind=button in=app:past label=Forward disabled");
    has(&out, "skin-group-idle");
    let out = t.send("?expand 7 app:forward kind=button in=app:past label=Forward");
    has(&out, "@view app_-past-root");
    assert!(!out.contains("skin-group-idle"), "{out}");
    // With nothing to press, there is only an outline, and others look as always.
    let group = t.send("?expand 3 app:past kind=button-group disabled");
    assert!(
        group.contains("skin-group skin-group-disabled") && !group.contains("-lines"),
        "{group}"
    );
    let plain = t.send("?expand 4 app:save kind=button label=Save");
    assert!(plain.contains("skin-button"), "{plain}");
    let alone = t.send("?expand 5 app:up kind=button variant=bubble icon='fd:go-up'");
    assert!(
        alone.contains("w-tool") && !alone.contains("-line"),
        "{alone}"
    );
}

/// Themes can have round buttons for going back and forward, without apps knowing about it.
#[test]
fn round_buttons_go_back_and_forward() {
    let mut t = Test::new();
    t.send("?expand 0 app:past kind=button-group separators");
    let out = t.send("?expand 1 app:back kind=button in=app:past icon='sf:x fd:go-previous'");
    has(&out, "skin-bubble-back skin-group-back skin-group-only");
    let out = t.send("?expand 2 app:on kind=button in=app:past icon='fd:go-next' disabled");
    has(&out, "skin-bubble-back skin-group-back skin-group-last");
    // The other one isn't alone any more.
    has(&out, "@view app_-back-back class=");
    has(&out, "skin-bubble-back skin-group-back skin-group-first");
    t.send("?expand 3 app:steps kind=button-group");
    t.send("?expand 4 app:before kind=button in=app:steps icon='fd:go-previous'");
    t.send("?expand 5 app:today kind=button in=app:steps label=Today");

    let out = t.send("@appearance settings:look navigation-look=round");
    has(
        &out,
        "@view app_-past-root class=\"flex-row items-center shrink-0 skin-navigation",
    );
    has(&out, "-icon app_-back-icon");
    has(
        &out,
        "skin-navigation-button skin-navigation-button-disabled",
    );
    has(&out, "skin-navigation-sign skin-navigation-sign-disabled");
    // There is something else between these.
    has_not(&out, "app_-steps-root");
    has_not(&out, "+view app_-before-");
    let out = t.send("?expand 6 app:on kind=button in=app:past icon='fd:go-next'");
    has_not(&out, "+icon");
    has_not(&out, "@view");
    // It isn't only for that any more.
    let out = t.send("?expand 7 app:up kind=button in=app:past icon='fd:go-up'");
    has(&out, "@view app_-past-root");
    has(&out, "-view app_-back-arrow");
    has(&out, "+icon app_-back-icon");
    let out = t.send("-button app:up");
    has(&out, "+view app_-back-arrow");
    let out = t.send("@appearance settings:look ~navigation-look");
    has(&out, "+icon app_-on-icon");
    has_not(&out, "skin-navigation");
}

const BAR: &str = "?expand 0 app:bar kind=toolbar name=org.a window=w
    ?expand 1 app:title kind=toolbar-item in=app:bar label=Title flexible always
    ?expand 2 app:gap kind=toolbar-space in=app:bar
    ?expand 3 app:past kind=button-group in=app:bar label=Go
    ?expand 4 app:back kind=button in=app:past label=Back
    ?expand 5 app:on kind=button in=app:past label=On disabled
    ?expand 6 app:new kind=button in=app:bar label=New icon=x
    ?expand 7 app:print kind=button in=app:bar label=Print hidden";

/// Things are where people want them, without the app knowing about it.
#[test]
fn toolbar() {
    let mut t = Test::new();
    let out = t.send(BAR);
    assert!(
        out.contains("+setting bars_-set-0 domain=toolbars key=org.a"),
        "{out}"
    );
    // It is in the toolbar, so it is a bubble, and not there unless someone wants it.
    let print = &out[out.find("+view app_-print-root").unwrap()..];
    assert!(print.contains("hidden\""), "{out}");
    let out = t.send("!change 0 bars_-set-0 value=\"new\\nspace\\ntitle\\n-past\"");
    for part in [
        "@view app_-new-root order=1 ",
        "@view app_-title-root ",
        "order=3",
        "+view app_-bar-ex0 ",
        "@view app_-gap-root class=hidden",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let past = &out[out.find("@view app_-past-root ~order").unwrap()..];
    assert!(past.contains("hidden\""), "{out}");
    // Another version of the app has something new, that nobody has decided about.
    let out = t.send("?expand 8 app:zoom kind=button in=app:bar label=Zoom");
    assert!(out.contains("@view app_-zoom-root order=2 "), "{out}");
}

/// Themes and people can have the names of things below them.
#[test]
fn names_in_a_toolbar() {
    let mut t = Test::new();
    t.send("+appearance settings:look toolbar-look=labels");
    t.send(BAR);
    let out = t.send("?expand 7 app:go kind=button-group in=app:bar label=Go…");
    has(&out, "+view app_-go-look ");
    has(&out, "+text app_-go-caption content=Go class=");
    has(&out, "skin-toolbar-caption");
    // What has its name in it doesn't need it twice.
    let out = t.send("?expand 8 app:done kind=button in=app:bar label=Done");
    has(&out, "+view app_-done-look ");
    has_not(&out, "app_-done-caption");
    // Samples of them, and buttons elsewhere, are as always.
    let out = t.send("?expand 9 app:up kind=button variant=bubble icon='fd:go-up' label=Up");
    has_not(&out, "app_-up-caption");
    has(
        &t.send("@appearance settings:look ~toolbar-look"),
        "-text app_-go-caption",
    );
    let out = t.send("@appearance settings:look toolbar-look=labels");
    has(&out, "+text app_-go-caption");
    // One can choose it right there.
    let out = t.send("!pointerdown 0 app_-bar-root button=2 client-x=4 client-y=4");
    has(
        &out,
        "+menu-item app_-bar-captions label=\"Icon and Text\" type=radio checked",
    );
    let out = t.send("!activate 0 app_-bar-icons");
    has(&out, ".set bars_-look value=icons");
}

/// Otherwise, something would go because there is no space for it, and come back for the space that it has left, forever.
#[test]
fn a_button_for_more_of_another_size() {
    let mut t = Test::new();
    t.send(BAR);
    t.send("!resize 0 app_-past-root width=80 !resize 1 app_-new-root width=60");
    let out = t.send("!resize 2 app_-bar-row width=224");
    assert!(out.contains("+button app_-bar-more"), "{out}");
    // It is smaller than ours, so the row is wider.
    let out = t.send("!resize 0 app_-bar-end width=22 !resize 3 app_-bar-row width=194");
    assert!(!out.contains("-view app_-bar-end"), "{out}");
    let out = t.send("!resize 4 app_-bar-row width=197");
    assert!(!out.contains("-view app_-bar-end"), "{out}");
    let out = t.send("!resize 5 app_-bar-row width=198");
    assert!(out.contains("-view app_-bar-end"), "{out}");
}

#[test]
fn narrow_toolbar() {
    let mut t = Test::new();
    t.send(BAR);
    t.send("!resize 0 app_-past-root width=80 !resize 1 app_-new-root width=60");
    // 48 + 16 + 80 + 60, and three times 8 between them
    let out = t.send("!resize 2 app_-bar-row width=228");
    assert!(!out.contains("app_-bar-more"), "{out}");
    let out = t.send("!resize 3 app_-bar-row width=227");
    assert!(out.contains("+button app_-bar-more"), "{out}");
    assert!(out.contains("@view app_-new-root ~order"), "{out}");
    assert!(!out.contains("@view app_-past-root"), "{out}");
    t.send("?expand 9 controls:app_-bar-more kind=button variant=bubble");
    let out = t.send("!click 0 controls_-app_-bar-more-root seat=c:s");
    assert!(
        out.contains("+menu-item app_-bar-do-new label=New"),
        "{out}"
    );
    let out = t.send("!activate 0 app_-bar-do-new seat=c:s");
    assert!(out.contains("app:new seat=c:s"), "{out}");
    // The row is smaller with the button in it, but that isn't less space.
    let out = t.send("!resize 4 app_-bar-row width=188");
    assert!(out.contains("-view app_-bar-end"), "{out}");
}

#[test]
fn customize_toolbar() {
    let mut t = Test::new();
    t.send(BAR);
    let out = t.send(".customize app:bar seat=c:s");
    assert!(out.contains("parent=app:w"), "{out}");
    assert!(!out.contains("modal"), "{out}");
    // What is in the toolbar can be dragged, and doesn't do anything else.
    assert!(
        out.contains("@view app_-title-root {\n+view bars_-in0-title-on"),
        "{out}"
    );
    // What isn't is in the window, and looks as it would there.
    assert!(out.contains("+view bars_-out0-print "), "{out}");
    assert!(out.contains("+view bars_-out0-print-s-b0-root"), "{out}");
    assert!(!out.contains("+view bars_-out0-title"), "{out}");
    t.send("!resize 0 app_-title-root width=100 height=32");
    t.send("!resize 0 app_-past-root width=80 height=32");
    t.send("!pointerdown 0 bars_-out0-print-grab button=0 client-x=10 client-y=200");
    let out = t.send("!pointermove 0 bars_-out0-print-grab client-x=30 client-y=150");
    assert!(out.contains("+drag bars_-drag "), "{out}");
    assert!(!out.contains("pointerenter"), "it isn't in the way: {out}");
    let over = "types=application/x-byo-toolbar-item drag=controls:bars_-drag";
    // Before the middle of the first
    let out = t.send(&format!("!dragover 0 app_-bar-row x=20 {over}"));
    assert!(out.contains("handled=true action=move"), "{out}");
    assert!(out.contains("@view app_-print-root order=1 "), "{out}");
    assert!(
        out.contains("opacity-0"),
        "there is only a space for it: {out}"
    );
    assert!(!out.contains(".set"), "{out}");
    let out = t.send(&format!("!drop 0 app_-bar-row x=20 {over}"));
    assert!(
        out.contains(".set bars_-set-0 value=\"print\\ntitle\\nspace\\npast\\nnew\" type=list"),
        "{out}"
    );
    assert!(out.contains("-drag bars_-drag"), "{out}");
    assert!(out.contains("+view bars_-in0-print-on"), "{out}");
    // The title has to stay.
    t.send("!pointerdown 1 bars_-in0-title-on button=0 client-x=10 client-y=20");
    t.send("!pointermove 1 bars_-in0-title-on client-x=10 client-y=50");
    let out = t.send(&format!("!dragover 1 bars_-body {over}"));
    assert!(out.contains("handled=false"), "{out}");
    let out = t.send("!dragend 0 bars_-drag");
    assert!(out.contains("-drag bars_-drag"), "{out}");
    // Keys do the same.
    let out = t.send("!keydown 0 bars_-in0-print-on key=ArrowRight seat=c:s");
    assert!(out.contains("value=\"title\\nprint\\n"), "{out}");
    assert!(out.contains(".focus bars_-in0-print-on seat=c:s"), "{out}");
    // Others are dragged out into the window.
    t.send("!pointerdown 2 bars_-in0-print-on button=0 client-x=10 client-y=20");
    t.send("!pointermove 2 bars_-in0-print-on client-x=10 client-y=90");
    let out = t.send(&format!("!dragover 2 bars_-body {over}"));
    assert!(out.contains("+view bars_-out0-print "), "{out}");
    let out = t.send(&format!("!drop 1 bars_-body {over}"));
    assert!(
        out.contains(".unset bars_-set-0"),
        "as it was at first: {out}"
    );
    // Its own events don't come back to it.
    t.send("?expand 9 controls:bars_-done kind=button label=Done");
    let out = t.send("!click 0 controls_-bars_-done-root seat=c:s");
    assert!(out.contains("-app-window bars_-window"), "{out}");
    assert!(out.contains("-view bars_-in0-title-on"), "{out}");
}

const TABS: &str = "?expand 0 app:v kind=tab-view new overview detachable class=flex-1
    ?expand 1 app:a kind=tab in=app:v label=Apples
    ?expand 2 app:b kind=tab in=app:v label=Bananas
    ?expand 3 app:c kind=tab in=app:v label=Cherries";

#[test]
fn arrows_in_the_bar_of_tabs() {
    let mut t = Test::new();
    has(&t.send(TABS), "focusable=controls focus-group");
    let bar = "app_-v-tv-tabs";
    has(
        &t.send(&format!("!focus 0 {bar} seat=c:s")),
        "skin-focus-ring",
    );
    let out = t.send(&format!("!keydown 0 {bar} key=ArrowRight seat=c:s"));
    has(&out, "!select 0 app:b seat=c:s");
    // It stays where it is, so that one can go on.
    has_not(&out, ".focus");
    t.send(&format!("!keydown 1 {bar} key=ArrowRight"));
    let out = t.send(&format!("!keydown 2 {bar} key=ArrowRight"));
    has(&out, "handled=true");
    has_not(&out, "!select");
    has_not(&t.send(&format!("!blur 0 {bar}")), "skin-focus-ring");
}

#[test]
fn tab_view() {
    let mut t = Test::new();
    let out = t.send(TABS);
    assert!(
        out.contains(".expand 0 {") && out.contains("::content"),
        "{out}"
    );
    assert!(out.contains("+view app_-a-tv-root"), "{out}");
    // Each page is there, but only one is shown.
    let page = |out: &str, tab: &str| {
        let at = out.rfind(&format!("+view app_-{tab}-tv-root")).unwrap();
        !out[at..].lines().next().unwrap().contains("hidden")
    };
    assert!(page(&out, "a") && !page(&out, "b") && !page(&out, "c"));
    let press = "button=0 client-x=10 client-y=10 width=100 height=28 seat=c:s";
    let out = t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
    assert!(out.contains("!select 0 app:b seat=c:s"), "{out}");
    assert!(page(&out, "b") && !page(&out, "a"), "{out}");
    // Otherwise, nothing may have it, and keys would do nothing.
    assert!(out.contains(".focus app_-v-tv-root seat=c:s"), "{out}");
    assert!(out.contains("capture=true"), "{out}");
    t.send("!pointerup 0 app_-v-tv-i-b");
    let out = t.send("!pointerdown 1 app_-v-tv-x-c button=0 seat=c:s");
    assert!(out.contains("!close 0 app:c seat=c:s"), "{out}");
    let out = t.send("!keydown 0 app_-v-tv-root key=Tab code=Tab mod-ctrl seat=c:s");
    assert!(out.contains("!select 1 app:c"), "{out}");
    let out = t.send("!keydown 1 app_-v-tv-root key=x code=KeyX");
    assert!(out.contains("handled=false"), "{out}");
    // Without the focus in the bar, arrows are for the page.
    let out = t.send("!keydown 2 app_-v-tv-root key=ArrowLeft");
    assert!(out.contains("handled=false"), "{out}");
    let out = t.send(".step app:v by=1 .step app:v to=c");
    assert!(out.contains("!select 2 app:a"), "{out}");
    assert!(out.contains("!select 3 app:c"), "{out}");
    // It was the last one, so the one before it is next.
    let out = t.send("-tab app:c");
    assert!(out.contains("!select 4 app:b"), "{out}");
    assert!(out.contains("-view app_-v-tv-i-c"), "{out}");
    assert!(!out.contains(".focus"), "nobody has asked for that: {out}");
    t.send("!pointerdown 2 app_-v-tv-x-b button=0 seat=c:s");
    let out = t.send("-tab app:b");
    assert!(out.contains(".focus app_-v-tv-root seat=c:s"), "{out}");
    assert!(out.contains("!select 5 app:a"), "{out}");
    // If all of it goes, there is nothing to say.
    t.send("?expand 9 app:b kind=tab in=app:v");
    let out = t.send("-tab app:a -tab app:b -tab-view app:v");
    assert!(!out.contains("!select") && !out.contains("@view"), "{out}");
}

#[test]
fn app_decides_about_tabs() {
    let mut t = Test::new();
    t.send(&TABS.replace("new overview", "active=c order='c b a'"));
    let press = "button=0 client-x=10 client-y=10 width=96 height=28 seat=c:s";
    let out = t.send(&format!("!pointerdown 0 app_-v-tv-i-a {press}"));
    assert!(out.contains("!select 0 app:a"), "{out}");
    assert!(!out.contains("+view"), "nothing changes yet: {out}");
    // It moves from the end to the start.
    let out = t.send("!pointermove 0 app_-v-tv-i-a client-x=-200 client-y=12");
    assert!(out.contains("translate-start=-200.00"), "{out}");
    assert!(out.contains("translate-start=100.00"), "{out}");
    let out = t.send("!pointerup 0 app_-v-tv-i-a");
    assert!(
        out.contains("!move 0 app:a index=0 order=\"a c b\""),
        "{out}"
    );
}

#[test]
fn tabs_leave_the_window() {
    let mut t = Test::new();
    t.send(TABS);
    t.send("?expand 4 app:w kind=tab-view detachable ?expand 5 app:d kind=tab in=app:w");
    let press = "button=0 client-x=10 client-y=10 width=96 height=28 seat=c:s";
    let out_of = |t: &mut Test| {
        t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
        t.send("!pointermove 0 app_-v-tv-i-b client-x=20 client-y=90 seat=c:s")
    };
    let out = out_of(&mut t);
    assert!(out.contains("+drag app_-v-tv-drag "), "{out}");
    // Into another window
    let over = "drag=controls:app_-v-tv-drag x=80 width=96 seat=c:s";
    let out = t.send(&format!("!dragover 0 app_-w-tv-i-d {over}"));
    assert!(out.contains("handled=true action=move"), "{out}");
    let out = t.send(&format!("!drop 0 app_-w-tv-i-d {over}"));
    assert!(out.contains("!attach 0 app:w tab=b index=1"), "{out}");
    t.send("!pointerup 0 app_-v-tv-i-b !dragend 0 app_-v-tv-drag action=move");
    // Nowhere
    out_of(&mut t);
    t.send("!pointerup 1 app_-v-tv-i-b client-x=500 client-y=400");
    let out = t.send("!dragend 1 app_-v-tv-drag");
    assert!(
        out.contains("!detach 0 app:b x=500.00 y=400.00 seat=c:s"),
        "{out}"
    );
    // Escape
    out_of(&mut t);
    let out = t.send("!dragend 2 app_-v-tv-drag");
    assert!(!out.contains("!detach"), "{out}");
}

#[test]
fn tabs_become_pictures_of_their_windows() {
    let mut t = Test::new();
    t.send(TABS);
    t.send("?expand 4 app:w kind=tab-view detachable ?expand 5 app:d kind=tab in=app:w");
    t.send("!resize 0 app_-v-tv-body width=800 height=400");
    let press = "button=0 client-x=130 client-y=40 x=30 y=10 width=96 height=28 seat=c:s";
    let tear = |t: &mut Test| {
        t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
        t.send("!pointermove 0 app_-v-tv-i-b client-x=140 client-y=90 seat=c:s")
    };
    let line = |out: &str, id: &str| {
        let found = out.lines().rfind(|l| l.contains(id));
        found
            .unwrap_or_else(|| panic!("{id} isn't in {out}"))
            .to_owned()
    };
    let out = tear(&mut t);
    // It grows from the tab to a picture, which is 320 px wide.
    let card = line(&out, "+view app_-v-tv-card ");
    has(&card, "width=320.00 height=188.00");
    has(
        &card,
        "enter=\"translate-x-[-30.0px] translate-y-[-10.0px] w-[96.0px] h-[28.0px]\"",
    );
    has(&out, "$view(app_-b-tv-clip)");
    // The one after it closes the gap.
    has(
        &line(&out, "+view app_-v-tv-i-c "),
        "translate-start=-100.00",
    );
    has(&line(&out, "+view app_-v-tv-i-b "), "opacity-0");

    // Over another bar, it is a tab again, and there is space for it.
    let over = "drag=controls:app_-v-tv-drag x=10 width=96 seat=c:s";
    let out = t.send(&format!("!dragover 0 app_-w-tv-i-d {over}"));
    has(
        &line(&out, "+view app_-w-tv-i-d "),
        "translate-start=100.00",
    );
    let card = line(&out, "+view app_-v-tv-card ");
    has(&card, "width=96.00 height=28.00");
    has_not(&card, "enter=");
    // The pointer is in that space now, which changes nothing.
    let out = t.send(&format!("!dragover 1 app_-w-tv-tabs {over}"));
    has_not(&out, "+view");
    let out = t.send("!dragleave 0 app_-w-tv-i-d drag=controls:app_-v-tv-drag");
    has(&line(&out, "+view app_-w-tv-i-d "), "translate-start=0.00");
    has(&line(&out, "+view app_-v-tv-card "), "width=320.00");

    // Let go, it stays there until the app has taken the tab away.
    t.send("!pointerup 0 app_-v-tv-i-b client-x=500 client-y=400");
    let out = t.send("!dragend 0 app_-v-tv-drag");
    has(&out, "-drag app_-v-tv-drag");
    let ghost = line(&out, "+view app_-v-tv-ghost ");
    has(&ghost, "translate-x=470.00 translate-y=390.00 width=320.00");
    has(&ghost, "exit=opacity-0");
    has(
        &out,
        ".opens windows:manager client=app from=\"470 390 320 188\"",
    );
    assert!(out.find(".opens") < out.find("!detach"), "{out}");
    let token = |start: &str| {
        let line = line(&out, start);
        let at = line.find(" token=").expect("it has one") + " token=".len();
        line[at..at + 16].to_owned()
    };
    assert_eq!(token(".opens"), token("!detach"));
    let out = t.send("-tab app:b");
    has(&out, "-view app_-v-tv-ghost");
    has(&line(&out, "+view app_-v-tv-i-c "), "translate-start=0.00");
}

#[test]
fn tabs_go_back() {
    let mut t = Test::new();
    t.send(TABS);
    t.send("!resize 0 app_-v-tv-body width=800 height=400");
    let press = "button=0 client-x=130 client-y=40 x=30 y=10 width=96 height=28 seat=c:s";
    let tear = |t: &mut Test| {
        t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
        t.send("!pointermove 0 app_-v-tv-i-b client-x=140 client-y=90 seat=c:s");
        t.send("!pointermove 1 app_-v-tv-i-b client-x=300 client-y=300 seat=c:s");
    };
    let line = |out: &str, id: &str| {
        let found = out.lines().rfind(|l| l.contains(id));
        found
            .unwrap_or_else(|| panic!("{id} isn't in {out}"))
            .to_owned()
    };
    // Escape: from the pointer to where it was
    tear(&mut t);
    let out = t.send("!dragend 0 app_-v-tv-drag");
    has_not(&out, "!detach");
    has(
        &out,
        "translate-x=100.00 translate-y=30.00 width=96.00 height=28.00",
    );
    has(
        &out,
        "enter=\"translate-x-[270.0px] translate-y-[290.0px] w-[320.0px] h-[188.0px]\"",
    );
    let out = t.send("!fire 0 app_-v-tv-flown");
    has(&out, "-view app_-v-tv-ghost");
    has_not(&line(&out, "+view app_-v-tv-i-b "), "opacity-0");

    // The app does nothing.
    tear(&mut t);
    t.send("!pointerup 0 app_-v-tv-i-b client-x=300 client-y=300");
    has(&t.send("!dragend 1 app_-v-tv-drag"), "!detach 0 app:b");
    let out = t.send("!fire 1 app_-v-tv-flown");
    has(&out, "+timer app_-v-tv-flown delay=200");
    has(&out, "translate-x=100.00 translate-y=30.00 width=96.00");
    has(&t.send("!fire 2 app_-v-tv-flown"), "-view app_-v-tv-ghost");

    // Back into its own bar, in front of the first one
    tear(&mut t);
    let over = "drag=controls:app_-v-tv-drag x=10 width=96 seat=c:s";
    t.send(&format!("!dragover 0 app_-v-tv-i-a {over}"));
    t.send("!pointerup 1 app_-v-tv-i-b client-x=20 client-y=40");
    let out = t.send(&format!("!drop 0 app_-v-tv-i-a {over}"));
    has(&out, "!move 0 app:b index=0 order=\"b a c\"");
    let out = t.send("!dragend 2 app_-v-tv-drag action=move");
    has(&out, "-drag app_-v-tv-drag");
    has_not(&out, "app_-v-tv-ghost");
}

#[test]
fn standard_menus_know_about_tabs() {
    let mut t = Test::new();
    let out = t.send(&TABS.replace("detachable", "detachable window=w"));
    has(
        &out,
        "+app-actions app_-v-tv-actions for=app:v names=\"previous-tab next-tab detach-tab\" \
         disabled=\"all-tabs merge-windows\" window=app:w",
    );
    let out = t.send("!resize 0 app_-v-tv-body width=800 height=400");
    has(&out, "disabled=merge-windows");
    has_not(&t.send("!ping 0 _"), "app-actions");
    let action = "app_-v-tv-actions seat=c:s name";
    let out = t.send(&format!("!activate-action 0 {action}=previous-tab"));
    has(&out, "!select 0 app:c seat=c:s");
    has(&out, "!ack activate-action 0 handled=true");
    let out = t.send(&format!("!activate-action 1 {action}=detach-tab"));
    has(&out, "!detach 0 app:c seat=c:s");
    let out = t.send(&format!("!activate-action 2 {action}=all-tabs"));
    has(&out, "!overview 0 app:v open");

    // Those of another app stay where they are.
    t.send(
        "?expand 4 app:w kind=tab-view detachable ?expand 5 app:d kind=tab in=app:w
         ?expand 6 app:e kind=tab in=app:w
         ?expand 7 other:w kind=tab-view detachable ?expand 8 other:d kind=tab in=other:w",
    );
    let out = t.send(&format!("!activate-action 3 {action}=merge-windows"));
    has(&out, "!attach 0 app:v tab=d index=3 seat=c:s");
    has(&out, "!attach 1 app:v tab=e index=4 seat=c:s");
    has_not(&out, "!attach 2");
    has(&t.send("-tab-view app:v"), "-app-actions app_-v-tv-actions");
}

#[test]
fn standard_menus_know_about_lists() {
    let mut t = Test::new();
    t.send("?expand 0 app:l kind=list-view count=3 selection=multiple events=\"focus, blur\"");
    let out = t.send("!focus 0 app_-l-root seat=c:s over");
    has(
        &out,
        "+app-actions app_-l-actions for=app:l names=select-all seat=c:s over",
    );
    has(&out, "!focus 0 app:l seat=c:s over");
    let out = t.send("!activate-action 0 app_-l-actions name=select-all seat=c:s");
    has(&out, "!select 0 app:l selected=0-2 seat=c:s");
    let out = t.send("!blur 0 app_-l-root seat=c:s");
    has(&out, "-app-actions app_-l-actions");
    has(&out, "!blur 0 app:l seat=c:s");
    t.send("!focus 1 app_-l-root seat=c:s");
    has(&t.send("-list-view app:l"), "-app-actions app_-l-actions");
    // There is nothing to say about one with a single selection.
    t.send("?expand 1 app:s kind=list-view count=3");
    has_not(&t.send("!focus 2 app_-s-root seat=c:s"), "+app-actions");
}

#[test]
fn tab_overview() {
    let mut t = Test::new();
    t.send(TABS);
    let out = t.send(".overview app:v");
    assert!(!out.contains("!overview"), "there is no space: {out}");
    t.send("!resize 0 app_-v-tv-body width=800 height=400");
    let out = t.send(".overview app:v seat=c:s");
    assert!(out.contains("!overview 0 app:v open seat=c:s"), "{out}");
    assert!(out.contains("+text-field app_-v-tv-find"), "{out}");
    assert!(out.contains(".focus app_-v-tv-find seat=c:s"), "{out}");
    assert!(out.contains("scale=0.4250"), "{out}");
    let out = t.send("!input 0 app_-v-tv-find value=CHER");
    let hidden = |tab: &str| {
        let at = out.find(&format!("+view app_-{tab}-tv-root")).unwrap();
        out[at..].lines().next().unwrap().contains("hidden")
    };
    assert!(hidden("a") && hidden("b") && !hidden("c"), "{out}");
    let out = t.send("!change 0 app_-v-tv-find value=CHER entered seat=c:s");
    assert!(out.contains("!select 0 app:c seat=c:s"), "{out}");
    assert!(out.contains(".focus app_-v-tv-root seat=c:s"), "{out}");
    // Its page isn't there yet.
    has(&out, "+timer app_-v-tv-landed");
    has_not(&out, "-text-field");
    has(&out, "!overview 1 app:v seat=c:s");
    let out = t.send("!fire 0 app_-v-tv-landed");
    has(&out, "-text-field app_-v-tv-find");
}

/// What was last said about an object
fn last<'a>(out: &'a str, start: &str) -> &'a str {
    let mut lines = out.lines().rev();
    let line = lines.find(|l| l.trim_start().starts_with(start));
    line.unwrap_or_else(|| panic!("{start}: {out}"))
}

#[test]
fn pages_become_pictures_and_back() {
    let mut t = Test::new();
    t.send(TABS);
    t.send("!resize 0 app_-v-tv-body width=800 height=400");
    let out = t.send(".overview app:v");
    // The active one gets smaller, and the others are just there.
    let clip = "+view app_-a-tv-clip ";
    has(last(&out, clip), "translate-start 280ms ease-out");
    has(last(&out, clip), "width=800.00 height=400.00");
    has_not(last(&out, "+view app_-b-tv-clip "), "transition");
    has(last(&out, "+view app_-b-tv-root "), "opacity-100");
    // Not even open yet, it goes back.
    let out = t.send(".overview app:v");
    has(
        last(&out, clip),
        "translate-start=0.00 translate-y=0.00 scale=1",
    );
    has(last(&out, "+view app_-b-tv-root "), "opacity-0");
    has(&out, "!overview 1 app:v");
    // And open again, until it is there.
    has(last(&t.send(".overview app:v"), clip), "scale=0.4250");
    let out = t.send("!fire 0 app_-v-tv-landed");
    has_not(last(&out, clip), "transition");
    // If one is gone, the others move up.
    let out = t.send("-tab app:b");
    has(last(&out, "+view app_-c-tv-root "), "translate-start 220ms");
    // A new one that the app wants to show becomes the page.
    let out = t.send("?expand 9 app:n kind=tab in=app:v label=New .step app:v to=n");
    let page = last(&out, "+view app_-n-tv-clip ");
    has(page, "enter=\"translate-start-[352px]");
    has(page, "scale=1");
    has(&out, "!overview 3 app:v");
    // The app thinks that it is still open.
    let out = t.send(".overview app:v open=false");
    has_not(&out, "!overview");
    let out = t.send("!fire 1 app_-v-tv-landed");
    has_not(last(&out, "+view app_-n-tv-root "), "hidden");
}

#[test]
fn folders_have_an_overview_that_does_not_move() {
    let mut t = Test::new();
    t.send("+appearance a:look tab-look=folder");
    t.send(&TABS.replace("new overview", "new overview variant=bubble"));
    t.send("!resize 0 app_-v-tv-body width=800 height=400");
    let out = t.send(".overview app:v");
    has(&out, "scale=0.4250");
    has_not(&out, "280ms");
    has_not(&out, "opacity 180ms");
    has_not(&out, "bubble");
    let out = t.send(".overview app:v");
    has(&out, "!overview 1 app:v");
    has_not(&out, "+timer");
}

#[test]
fn tabs_next_to_a_toolbar() {
    let mut t = Test::new();
    let out = t.send(&TABS.replace("new overview", "new variant=bubble"));
    has_not(&out, "skin-document-tab-bar");
    has(last(&out, "+view app_-v-tv-new "), "skin-bubble");
    // Nobody knows yet how wide they are.
    has(last(&out, "+view app_-v-tv-glider "), "hidden");
    has(
        last(&out, "+view app_-v-tv-i-a "),
        "skin-document-tab-bubble ",
    );
    let out = t.send("!resize 0 app_-v-tv-tabs width=1000 height=28");
    let glider = "+view app_-v-tv-glider ";
    has(last(&out, glider), "start=0.00 width=240.00");
    has_not(last(&out, glider), "transition");
    has(
        last(&out, "+view app_-v-tv-i-a "),
        "skin-document-tab-bubble-item",
    );
    let press = "button=0 client-x=10 client-y=10 width=240 height=28 seat=c:s";
    let out = t.send(&format!("!pointerdown 0 app_-v-tv-i-b {press}"));
    has(last(&out, glider), "start=244.00 width=240.00");
    has(last(&out, glider), "start 180ms ease-out");
    // It stays with the pointer.
    let out = t.send("!pointermove 0 app_-v-tv-i-b client-x=40 client-y=10");
    has(last(&out, glider), "start=274.00");
    has_not(last(&out, glider), "transition");
    // The look is up to the theme.
    let out = t.send("+appearance a:look tab-look=folder");
    has(&out, "-view app_-v-tv-glider");
    has(
        last(&out, "+view app_-v-tv-i-b "),
        "skin-document-tab skin-document-tab-selected",
    );
}

impl Test {
    /// An alert that has been laid out: the words, and the buttons next to each other
    fn alert(&mut self, props: &str, (width, height): (u32, u32), row: u32) -> String {
        self.send(&format!("?expand 0 app:ask kind=alert title=Hm {props}"));
        let out = self.send(&format!(
            "!resize 0 app_-ask-al-try-column width={width} height={height}"
        ));
        has_not(&out, "+app-window");
        self.send(&format!(
            "!resize 1 app_-ask-al-try-row width={row} height=28"
        ))
    }
}

/// The labels of the buttons, in the order in which they are drawn, and the space between them
fn row(out: &str) -> Vec<&str> {
    let lines = out.lines().filter_map(|l| {
        if l.contains("-al-space") {
            return Some("-");
        }
        let label = l.strip_prefix("+button ")?.split_once("label=")?.1;
        Some(label.split(' ').next().unwrap_or(label))
    });
    lines.collect()
}

#[test]
fn alerts_have_their_buttons_where_they_belong() {
    let three = "buttons='no=No\ncancel=Cancel\nsave=Save'";
    for (props, expected) in [
        (
            format!("{three} danger=no default=save"),
            vec!["No", "-", "Cancel", "Save"],
        ),
        (
            "buttons='cancel=Cancel\ndelete=Delete' danger=delete".to_owned(),
            vec!["Delete", "-", "Cancel"],
        ),
        (
            "buttons='go=Go\ncancel=Cancel'".to_owned(),
            vec!["-", "Cancel", "Go"],
        ),
        (String::new(), vec!["-", "OK"]),
    ] {
        let out = Test::new().alert(&props, (260, 60), 200);
        assert_eq!(row(&out), expected, "{props}");
    }
    // They don't fit.
    let out = Test::new().alert(&format!("{three} danger=no"), (260, 60), 500);
    assert_eq!(row(&out), ["Save", "No", "Cancel"]);
    // Three buttons with space between, the words, and what is around them
    has(&out, &format!("height={}", 40 + 60 + 16 + 3 * 28 + 2 * 8));
}

#[test]
fn alerts_of_the_platform() {
    let mut t = Test::new();
    t.send("+native-widgets c:w types='alert no-check button'");
    let props = "parent=w text=Really field=a danger=go buttons='go=Go\ncancel=Cancel'";
    let out = t.alert(props, (260, 60), 200);
    has(
        &out,
        "+native-dialog app_-ask-al-window kind=alert title=Hm text=Really parent=app:w field=a {",
    );
    has(&out, "+native-item app_-ask-al-b0 label=Go danger");
    has(
        &out,
        "+native-item app_-ask-al-b1 label=Cancel default cancel",
    );
    has_not(&out, "app-window");
    let out = t.send("!press 0 controls:app_-ask-al-b0 text=abc seat=c:s");
    has(&out, "!press 0 app:ask button=go text=abc seat=c:s");
    has(
        &t.send("!close 0 controls:app_-ask-al-window"),
        "!press 1 app:ask button=cancel",
    );
    // It changes where it is.
    let out = t.send(&format!("?expand 1 app:ask kind=alert title=Wrong {props}"));
    has(&out, "kind=alert title=Wrong");
    // What the app puts into it can only be in one of ours, and so can a checkbox here.
    has(
        &t.send("!resize 2 app_-ask-al-more width=260 height=56"),
        "+app-window app_-ask-al-window",
    );
    let mut t = Test::new();
    t.send("+native-widgets c:w types='alert no-check button'");
    has(&t.alert("check=Always", (260, 60), 200), "+app-window");
}

#[test]
fn alerts_are_as_large_as_what_is_in_them() {
    let mut t = Test::new();
    let out = t.alert("parent=w", (350, 60), 200);
    has(&out, "parent=app:w");
    has(&out, "width=391 height=144");
    has(&out, "-view app_-ask-al-try");
    let out = t.send("!resize 2 app_-ask-al-column width=351 height=80");
    has(&out, "width=391 height=164");
    // All of it is in the expansion, so nobody has to take it away.
    has_not(&t.send("-alert app:ask"), "window");
}

#[test]
fn alerts_can_have_more_in_them() {
    let mut t = Test::new();
    let ask = |title: &str| format!("?expand 0 app:ask kind=alert title={title}");
    // What the app has put into it counts for how large it is.
    let out = t.send(&ask("Hm"));
    has(
        &out,
        ".expand 0 {\n+alert-parts app_-ask-al-all {\n+view app_-ask-al-try ",
    );
    has(&out, "+view app_-ask-al-more ");
    has(&out, "::_ {");
    t.send("!resize 0 app_-ask-al-try-column width=260 height=100");
    let out = t.send("!resize 1 app_-ask-al-try-row width=200 height=28");
    // It is moved into the window before the trial goes.
    let more = out.find("+view app_-ask-al-more ").unwrap();
    assert!(more < out.find("-view app_-ask-al-try").unwrap(), "{out}");
    has_not(&out, "::_");
    // It stays there when something else changes, and the trial only has its height.
    t.send("!resize 2 app_-ask-al-more width=260 height=56");
    let out = t.send(&ask("New"));
    assert_eq!(out.matches("::_ {").count(), 1, "{out}");
    assert!(
        out.find("+app-window").unwrap() < out.find("::_ {").unwrap(),
        "{out}"
    );
    has(
        &out,
        "+view app_-ask-al-try-more class=\"-mt-2 h-[56px] shrink-0\"",
    );
    // The same once more, such as after a restart of the orchestrator, is all there again.
    has(&t.send(&ask("New")), "+app-window app_-ask-al-window");
}

#[test]
fn alerts_with_buttons_of_another_theme() {
    let mut t = Test::new();
    t.alert("", (260, 60), 200);
    let row = |height| format!("!resize {height} app_-ask-al-row width=300 height={height}");
    // The default button can have a frame, which nobody needs to be told.
    has_not(&t.send(&row(34)), "-al-try");
    has(&t.send(&row(40)), "+view app_-ask-al-try ");
    t.send("!resize 3 app_-ask-al-try-column width=260 height=70");
    let out = t.send("!resize 4 app_-ask-al-try-row width=200 height=40");
    has(&out, "height=166");
    has(&out, "-view app_-ask-al-row");
    has_not(&t.send(&row(41)), "-al-try");
}

#[test]
fn services_ask_above_apps() {
    let window = |id: &str, props: &str| {
        let mut t = Test::new();
        t.send(&format!("?expand 0 {id} kind=alert title=Hm {props}"));
        let prefix = id.replace(':', "_-");
        t.send(&format!(
            "!resize 0 {prefix}-al-try-column width=260 height=60"
        ));
        let out = t.send(&format!(
            "!resize 1 {prefix}-al-try-row width=200 height=28"
        ));
        let line = out.lines().find(|l| l.starts_with("+app-window "));
        line.unwrap().to_owned()
    };
    assert!(window("transfer:ask", "").contains(" over"));
    // Behind the windows of that app, nobody would find it.
    let line = window("transfer:ask", "app-id=org.byo.Devices");
    assert!(line.contains(" over") && !line.contains("app-id"), "{line}");
    for (id, props) in [
        ("transfer:ask", "parent=w"),
        ("app-notes:ask", ""),
        ("attached-1:ask", ""),
    ] {
        let line = window(id, props);
        assert!(!line.contains(" over"), "{line}");
    }
}

#[test]
fn keys_in_alerts() {
    let mut t = Test::new();
    t.alert(
        "buttons='delete=Delete\ncancel=Cancel' danger=delete",
        (260, 60),
        200,
    );
    let body = "app_-ask-al-body";
    // Enter does nothing dangerous.
    let out = t.send(&format!("!keydown 0 {body} key=Enter seat=c:s"));
    has(&out, "!press 0 app:ask button=cancel seat=c:s");
    let out = t.send(&format!("!keydown 1 {body} key=Escape"));
    has(&out, "button=cancel");
    // One can go there, though.
    has(
        &t.send(&format!("!keydown 2 {body} key=d")),
        "skin-button-focus",
    );
    let out = t.send(&format!("!keydown 3 {body} key=Enter"));
    has(&out, "button=delete");
    t.send(&format!("!keydown 4 {body} key=Tab"));
    let out = t.send(&format!("!keydown 5 {body} key=' '"));
    has(&out, "button=cancel");
}

#[test]
fn alerts_say_what_was_typed_and_checked() {
    let mut t = Test::new();
    let props = "buttons='go=Go\ncancel=Cancel' field='' required check=Always";
    has(&t.alert(props, (260, 100), 200), "disabled");
    let enter = "app_-ask-al-body key=Enter target=text:controls_-app_-ask-al-field-root";
    has_not(&t.send(&format!("!keydown 0 {enter}")), "!press");
    t.send("!input 0 app_-ask-al-field value='a b'");
    t.send("?expand 1 controls:app_-ask-al-check kind=checkbox label=Always");
    t.send("!click 0 controls_-app_-ask-al-check-root");
    let out = t.send(&format!("!keydown 1 {enter}"));
    has(&out, r#"!press 0 app:ask button=go text="a b" checked"#);
    // And with the pointer
    t.send("?expand 2 controls:app_-ask-al-b1 kind=button label=Cancel");
    let out = t.send("!click 1 controls_-app_-ask-al-b1-root seat=c:s");
    has(&out, "!press 1 app:ask button=cancel");
}

#[test]
fn ids_that_begin_like_others() {
    let mut t = Test::new();
    t.send("?expand 0 app:fruit kind=toolbar-item label=Fruit");
    t.send("?expand 1 app:fruit-menu kind=select options=\"a=A\nb=B\" value=a");
    let out = t.send("!pointerdown 0 app_-fruit-menu-root button=0 seat=c:s");
    has(&out, "+popup app_-fruit-menu-popup");
}

/// One that is in no scroll-view, such as for the page of a website
fn single_bar(t: &mut Test, props: &str) {
    t.send(&format!("?expand 0 web:bar kind=scrollbar {props}"));
    t.send(".scrolled web:bar position=0 content=1000 viewport=100");
}

#[test]
fn a_single_scrollbar_tells_its_owner() {
    let mut t = Test::new();
    single_bar(&mut t, "");
    t.send("!pointerdown 0 web_-bar-thumb button=0 client-y=0 height=10");
    let out = t.send("!pointermove 0 web_-bar-thumb client-y=45");
    has(&out, "!scroll 0 web:bar position=450");
    has_not(&out, "scroll-to");
    // While it is dragged, what the owner says is late.
    let out = t.send(".scrolled web:bar position=100 content=1000 viewport=100");
    has(&out, "top=45.00%");
    t.send("!pointerup 0 web_-bar-thumb button=0");
    let out = t.send(".scrolled web:bar position=100 content=1000 viewport=100");
    has(&out, "top=10.00%");
    // Going there where the track is pressed
    let out = t.send("!pointerdown 1 web_-bar-track button=0 y=100 height=100");
    has(&out, "!scroll 1 web:bar position=900");
}

#[test]
fn a_single_scrollbar_is_seen_while_it_is_moved() {
    let mut t = Test::new();
    t.send("?expand 0 web:bar kind=scrollbar");
    has_not(
        &t.send(".scrolled web:bar position=0 content=80 viewport=100"),
        "+timer",
    );
    let out = t.send(".scrolled web:bar position=0 content=1000 viewport=100");
    has(&out, "+timer web_-bar-fade delay=2000");
    // It doesn't come again because the page has got longer, or because of what makes no sense.
    has_not(
        &t.send(".scrolled web:bar position=0 content=2000 viewport=100"),
        "+timer",
    );
    has_not(&t.send(".scrolled web:bar position=NaN content=x"), "NaN");
    has(&t.send("!fire 0 web_-bar-fade"), "skin-scroll-thumb-hidden");
    has(&t.send(".scrolled web:bar position=30"), "+timer");
    // Those of a scroll-view only follow that.
    t.scroll_view("");
    let out = t.send(".scrolled controls:app_-s-scrollbar-y position=30");
    assert_eq!(out, "");
}

#[test]
fn a_single_scrollbar_looks_as_the_theme_says() {
    let mut t = Test::new();
    t.send("+appearance a scroll-bars=always scroll-arrows");
    single_bar(&mut t, "");
    let out = t.send("?expand 1 web:bar kind=scrollbar");
    has(&out, "web_-bar-less");
    has(&out, "skin-scroll-bar");
    let out = t.send("!pointerdown 0 web_-bar-more button=0");
    has(&out, "capture=true");
    has(&out, "!scroll 0 web:bar position=40");
    t.send("!pointerup 0 web_-bar-more button=0");

    let out = t.send("+appearance a");
    has(&out, "-view web_-bar-less");
    has(&out, "-view web_-bar-grip");
    has_not(&out, "-view web_-bar-root");
    has(&out, "+view web_-bar-root");
    has_not(&out, "+view web_-bar-less");
    let out = t.send("+appearance a scroll-bar-side=left");
    has(&out, "start-0");
}
