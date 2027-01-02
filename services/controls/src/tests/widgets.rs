//! Controls that are widgets of a platform

use super::*;

const ALL: &str = "+native-widgets host:w types=\"button checkbox switch slider progress-bar select \
                   radio-group segmented stepper\"";

fn on_a_platform() -> Test {
    let mut t = Test::new();
    assert_eq!(t.send(ALL), "", "there is nothing to draw yet");
    t
}

#[test]
fn nothing_changes_without_them() {
    let all = [
        "app:b kind=button label=Save variant=primary",
        "app:c kind=checkbox label=On checked",
        "app:w kind=switch",
        "app:s kind=slider value=5",
        "app:p kind=progress-bar value=1 max=2",
        "app:m kind=select options=a value=a",
        "app:r kind=radio-group options=\"a\\nb\"",
    ];
    for props in all {
        let request = format!("?expand 0 {props}");
        let drawn = Test::new().send(&request);
        has_not(&drawn, "+native ");
        // Nor do they if people want our look, or the backend only has others.
        let mut t = on_a_platform();
        t.send("+appearance settings:look look=byo");
        assert_eq!(t.send(&request), drawn);
        let mut t = Test::new();
        t.send("+native-widgets host:w types=\"window menu\"");
        assert_eq!(t.send(&request), drawn);
    }
}

#[test]
fn a_button() {
    let mut t = on_a_platform();
    let out = t.send(
        "?expand 0 app:b kind=button label=Save variant=primary default size=sm class=\"px-8 w-20\"",
    );
    has(
        &out,
        "+native app_-b-root widget=button class=w-20 label=Save size=sm",
    );
    has(&out, "variant=primary default");
    has(&out, "focusable=controls");
    has_not(&out, "+view");
    has_not(&out, "+text");
    let out = t.send("!press 0 app_-b-root seat=host:seat from=\"1 2 3 4\"");
    has(&out, "!ack press 0 handled=true");
    has(&out, "!press 0 app:b seat=host:seat from=\"1 2 3 4\"");
    // Keys are as with a drawn one.
    let out = t.send("!keydown 0 app_-b-root key=\" \"");
    has(&out, "+native app_-b-root");
    has(&out, " pressed");
    let out = t.send("!keyup 0 app_-b-root key=\" \" seat=host:seat");
    has_not(&out, " pressed");
    has(&out, "!press 1 app:b seat=host:seat");
    let out = t.send("?expand 1 app:b kind=button label=Save disabled");
    has(&out, " disabled");
    has_not(&out, "focusable");
    has_not(&t.send("!press 1 app_-b-root"), "app:b");
}

#[test]
fn buttons_with_a_sign() {
    let mut t = on_a_platform();
    let out = t.send("?expand 0 app:b kind=button label=Close sign=close variant=ghost");
    has(
        &out,
        "icon=\"sf:xmark fd:window-close\" aria-label=Close variant=plain",
    );
    has_not(&out, " label=");
}

#[test]
fn some_buttons_are_still_drawn() {
    let mut t = on_a_platform();
    for props in ["variant=bubble", "variant=row"] {
        let out = t.send(&format!("?expand 0 app:b kind=button label=A {props}"));
        has_not(&out, "+native ");
    }
    t.send("?expand 0 app:g kind=button-group");
    let out = t.send("?expand 1 app:x kind=button label=A in=app:g");
    has_not(&out, "+native ");
    // Each platform knows what they look like in a toolbar.
    let out = t.send("?expand 2 app:m kind=select options=a variant=bubble");
    has(
        &out,
        "+native app_-m-root widget=select options=\"a=a\" variant=bubble",
    );
}

#[test]
fn a_checkbox_that_remembers_by_itself() {
    let mut t = on_a_platform();
    let out = t.send("?expand 0 app:c kind=checkbox label=On default-checked");
    has(&out, "+native app_-c-root widget=checkbox label=On checked");
    let out = t.send("!change 0 app_-c-root checked=false");
    has(&out, "!change 0 app:c checked=false");
    has(&out, "+native app_-c-root");
    has_not(&out, " checked ");
    // It is off already.
    let out = t.send("!change 1 app_-c-root checked=false");
    has(&out, "!ack change 1 handled=true");
    has_not(&out, "app:c");
    has(
        &t.send("!press 0 app_-c-root"),
        "!change 1 app:c checked=true",
    );
}

#[test]
fn a_checkbox_that_the_app_decides_about() {
    let mut t = on_a_platform();
    t.send("?expand 0 app:c kind=checkbox checked=false");
    let out = t.send("!change 0 app_-c-root checked=true");
    has(&out, "!change 0 app:c checked=true");
    has_not(&out, "+native ");
    assert_eq!(t.0.daemon.get("app:c").unwrap().checked(), Some(false));
    let out = t.send("?expand 1 app:c kind=checkbox checked=true");
    has(&out, "widget=checkbox checked");
    let out = t.send("?expand 2 app:c kind=checkbox checked=mixed");
    has(&out, "widget=checkbox mixed");
    let out = t.send("!change 1 app_-c-root checked=true");
    has(&out, "!change 1 app:c checked=true");
}

#[test]
fn switches_and_the_labels_of_their_rows() {
    let mut t = on_a_platform();
    t.send("?expand 0 app:row kind=form-row label=Sound");
    let out = t.send("?expand 1 app:w kind=switch in=app:row");
    has(&out, "+native app_-w-root widget=switch aria-label=Sound");
    let out = t.send("!change 0 app_-w-root checked=true seat=host:seat");
    has(&out, "!change 0 app:w checked=true seat=host:seat");
    has(&out, "aria-label=Sound checked");
    has_not(&t.send("!change 1 app_-w-root checked=true"), "app:w");
    has(
        &t.send("!keydown 0 app_-w-root key=Enter"),
        "!change 1 app:w checked=false",
    );
    // Our themes don't matter for them.
    assert_eq!(t.send("@appearance settings:look switch-look=radio"), "");
}

#[test]
fn controls_with_options() {
    let mut t = on_a_platform();
    let options = "options=\"a=First\\nb\"";
    let out = t.send(&format!(
        "?expand 0 app:r kind=radio-group {options} inline"
    ));
    has(&out, "widget=radio-group options=\"a=First\\nb=b\" inline");
    has(&out, "focus-group");
    let out = t.send(&format!("?expand 1 app:s kind=segmented {options}"));
    has(&out, "value=a");
    has(
        &t.send("!change 0 app_-r-root value=b"),
        "!change 0 app:r value=b",
    );
    has_not(&t.send("!change 1 app_-r-root value=nothing"), "app:r");
    has(
        &t.send("!keydown 0 app_-s-root key=ArrowRight"),
        "!change 1 app:s value=b",
    );
    // The app decides about this one.
    t.send(&format!("?expand 2 app:s kind=segmented {options} value=a"));
    let out = t.send("!change 2 app_-s-root value=b");
    has(&out, "!change 2 app:s value=b");
    has(&out, "value=a");
}

#[test]
fn tabs_have_a_bar_of_the_platform_and_pages_of_ours() {
    let mut t = on_a_platform();
    let tabs = "kind=tabs class=w-full options=\"a=First\\nb\"";
    let out = t.send(&format!("?expand 0 app:t {tabs}"));
    has(&out, "+view app_-t-root");
    has(
        &out,
        "+native app_-t-bar widget=segmented class=\"max-w-full min-w-0 shrink-0\"",
    );
    let out = t.send("!change 0 app_-t-bar value=b");
    has(&out, "!change 0 app:t value=b");
    has(&out, "@view app_-t-page0 class=hidden");
    has(&t.send("+native-widgets host:w types=tabs"), "widget=tabs");
    // Outside of an expansion, there are no slots.
    let out = t.send("+native-widgets host:w types=button");
    has(&out, "+view app_-t-bar");
    has_not(&out, "::");
}

#[test]
fn a_select() {
    let mut t = on_a_platform();
    let options = "options=\"a=First\\n-\\nb\"";
    let out = t.send(&format!(
        "?expand 0 app:m kind=select {options} placeholder=None"
    ));
    has(
        &out,
        "widget=select options=\"a=First\\n-\\nb=b\" placeholder=None",
    );
    has_not(&out, " value=");
    let out = t.send("!keydown 0 app_-m-root key=Enter");
    has(&out, "!ack keydown 0 handled=false");
    has_not(&out, "+popup");
    let out = t.send("!change 0 app_-m-root value=b seat=host:seat");
    has(&out, "+native app_-m-root");
    has(&out, "!change 0 app:m value=b seat=host:seat");
    has_not(&t.send("!change 1 app_-m-root value=-"), "app:m");
}

#[test]
fn a_scroll_bar() {
    let mut t = Test::new();
    t.send("+native-widgets host:w types=scroll-bar");
    // One on top of the content is ours.
    let bar = "?expand 0 controls:app_-s-scrollbar-y kind=scrollbar direction=vertical";
    has_not(&t.send(bar), "widget=");
    t.send("+appearance settings:look scroll-bars=always");
    t.send("?expand 0 app:s kind=scroll-view");
    let root = "controls_-app_-s-scrollbar-y-root";
    let out = t.send(&format!("{bar} style=classic away"));
    has(&out, &format!("+native {root} widget=scroll-bar"));
    has(&out, "w-scroll-bar hidden");
    t.send(&format!("{bar} style=classic"));
    let size = "!resize 0 app_-s-viewport width=100 height=100 content-width=100";
    let out = t.send(&format!("{size} content-height=1000"));
    has(&out, "direction=vertical value=0 max=900 page=100");
    let out = t.send(&format!("!input 0 {root} value=200.5"));
    has(&out, "!ack input 0 handled=true");
    has(&out, " value=200.5 ");
    has(&out, ".scroll-to app_-s-viewport y=200.5");
    let out = t.send(&format!("!change 0 {root} value=5000"));
    has(&out, ".scroll-to app_-s-viewport y=900");
}

#[test]
fn a_slider() {
    let mut t = on_a_platform();
    let out = t.send("?expand 0 app:s kind=slider label=Size max=10 step=0.5 default-value=2");
    has(&out, "label=Size text=2 min=0 max=10 value=2 step=0.5");
    let out = t.send("!input 0 app_-s-root value=3.1");
    has(&out, "!ack input 0 handled=true");
    has(&out, "!input 0 app:s value=3");
    has(&out, "+native app_-s-root");
    let out = t.send("!input 1 app_-s-root value=3.2");
    has_not(&out, "app:s");
    let out = t.send("!change 0 app_-s-root value=4.1");
    has(&out, "!ack change 0 handled=true");
    has(&out, "!change 0 app:s value=4");
    has(&out, "value=4 step");
    assert!(!t.0.daemon.get("app:s").unwrap().pressed());
    // Without being dragged before
    let out = t.send("!change 1 app_-s-root value=99");
    has(&out, "!input 1 app:s value=10");
    has(&out, "!change 1 app:s value=10");
    has(
        &t.send("!keydown 0 app_-s-root key=Home"),
        "!change 2 app:s value=0",
    );
}

#[test]
fn a_slider_that_the_app_decides_about() {
    let mut t = on_a_platform();
    let out = t.send("?expand 0 app:s kind=slider value=50 plain label=Size");
    has(&out, "aria-label=Size");
    has_not(&out, " label=");
    has_not(&out, " text=");
    has(
        &t.send("!input 0 app_-s-root value=60"),
        "!input 0 app:s value=60",
    );
    let out = t.send("!change 0 app_-s-root value=70");
    has(&out, "!change 0 app:s value=70");
    has(&out, " value=50 ");
}

#[test]
fn a_stepper_and_a_bar() {
    let mut t = on_a_platform();
    let out = t.send("?expand 0 app:n kind=stepper min=1 max=9 value=2 unit=\" px\"");
    has(&out, "value=2 text=\"2 px\" step=1 min=1 max=9");
    has(&out, "less-label=Decrease more-label=Increase");
    has(
        &t.send("!change 0 app_-n-root value=12"),
        "!change 0 app:n value=9",
    );
    let out = t.send("?expand 1 app:p kind=progress-bar value=3 max=4 detail=Soon");
    has(&out, "widget=progress-bar value=0.75 detail=Soon");
    let out = t.send("?expand 2 app:q kind=progress-bar");
    has(&out, "+native app_-q-root widget=progress-bar");
    has_not(&out, "+timer");
    has_not(&out, "state-label");
    let out = t.send("?expand 3 app:r kind=progress-bar value=0 state=paused");
    has(&out, "state=paused state-label=Paused");
}

#[test]
fn another_look_while_it_runs() {
    let mut t = on_a_platform();
    t.send("?expand 0 app:b kind=button label=Save");
    t.send("?expand 1 app:c kind=checkbox label=On");
    t.send("?expand 2 app:m kind=select options=a");
    t.send("?expand 3 app:q kind=progress-bar");
    t.send("?expand 4 app:x kind=button variant=bubble label=X");
    t.send("!change 0 app_-c-root checked=true");
    let out = t.send("@appearance settings:look look=byo");
    for part in [
        "b-root", "b-label", "c-root", "c-box", "m-root", "q-root", "q-sweep",
    ] {
        has(&out, &format!(" app_-{part}"));
    }
    has(&out, "skin-checkbox-on");
    has_not(&out, "+native ");
    has_not(&out, "app_-x");
    assert_eq!(t.send("@appearance settings:look look=byo"), "");
    // A menu that is open is closed.
    has(&t.send("!pointerdown 0 app_-m-root button=0"), "+popup");
    let out = t.send("@appearance settings:look ~look");
    has(&out, "+native app_-b-root");
    has(&out, "+native app_-c-root widget=checkbox label=On checked");
    has(&out, "-popup app_-m-popup");
    has(&out, "-timer app_-q-sweep");
    has_not(&out, "+view");
    // The platform has fewer now, or none.
    let out = t.send("@native-widgets host:w types=checkbox");
    has(&out, "+view app_-b-root");
    has_not(&out, "app_-c-root");
    has(&t.send("-native-widgets host:w"), "+view app_-c-root");
}

#[test]
fn long_ones_on_a_phone_are_a_select() {
    let mut t = on_a_platform();
    let options = "options=\"a=Automatic\\nb=Always Show\\nc=Never Show\\nd=While Scrolling\"";
    let request = format!("app:s kind=segmented {options} device=phone");
    let out = t.send(&format!("?expand 0 {request}"));
    has(&out, "widget=select");
    has(
        &t.send("!change 0 app_-s-root value=c"),
        "!change 0 app:s value=c",
    );
}
