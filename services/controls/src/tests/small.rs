//! Dials, spinners, status lights, buttons for help, and links

use super::*;

#[test]
fn a_dial_is_turned_up_and_down() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:d kind=dial label=Volume default-value=50 unit=\" dB\"");
    has(&out, "role=slider aria-valuenow=50");
    has(&out, "content=\"50 dB\"");
    has(&out, "+view app_-d-hand class=");
    has(&out, "rotate=0 ");
    let out = t.send("!pointerdown 0 app_-d-area button=0 x=22 y=22");
    has(&out, "capture=true");
    has_not(&out, "!input");
    // Half of the way up
    let out = t.send("!pointermove 0 app_-d-area x=22 y=-58 seat=c:s");
    has(&out, "!input 0 app:d value=100 seat=c:s");
    has(&out, "rotate=135");
    // More than that is as far, and the way back begins there.
    has_not(&t.send("!pointermove 1 app_-d-area x=22 y=-100"), "!input");
    let out = t.send("!pointermove 2 app_-d-area x=22 y=-84");
    has(&out, "!input 1 app:d value=90");
    // With Shift, the same way is an eighth.
    let out = t.send("!pointermove 3 app_-d-area x=22 y=-4 mod-shift");
    has(&out, "value=84");
    let out = t.send("!pointerup 0 app_-d-area button=0");
    has(&out, "!change 0 app:d value=84");
    has_not(&t.send("!lostpointercapture 0 app_-d-area"), "!change");
}

#[test]
fn a_dial_that_the_app_decides_about() {
    let mut t = Test::new();
    let props = "?expand 0 app:d kind=dial min=-12 max=12 from=0 mark=0 step=0.5";
    t.send(&format!("{props} value=3"));
    t.send("!pointerdown 0 app_-d-area button=0 x=22 y=22");
    let out = t.send("!pointermove 0 app_-d-area x=22 y=2");
    has(&out, "!input 0 app:d value=6");
    let out = t.send("!pointerup 0 app_-d-area button=0");
    has(&out, "!change 0 app:d value=6");
    has(&out, "aria-valuenow=3");
    let out = t.send("!dblclick 0 app_-d-area button=0");
    has(&out, "!change 1 app:d value=0");
    has(&out, "aria-valuenow=3");
    let out = t.send("!keydown 0 app_-d-root key=ArrowUp");
    has(&out, "!change 2 app:d value=3.5");
    has(&t.send("!keydown 1 app_-d-root key=x"), "handled=false");
}

#[test]
fn the_scale_around_a_dial() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:d kind=dial min=0 max=10");
    has(&out, "conic-gradient(from 225deg");
    has_not(&out, "skin-dial-tick");
    let out = t.send("+appearance settings:look dial-look=ticks");
    has(&out, "-view app_-d-scale");
    has(&out, "+view app_-d-tick10");
    has_not(&out, "+view app_-d-tick11");
    has_not(&out, "conic-gradient");
    // At the top is the middle, and at the lower right the end.
    let out = t.send("!pointerdown 0 app_-d-area button=0 x=22 y=1");
    has(&out, "!input 0 app:d value=5");
    let out = t.send("!pointermove 0 app_-d-area x=37 y=37");
    has(&out, "!input 1 app:d value=10");
    // It doesn't go on at the start through the gap.
    has_not(&t.send("!pointermove 1 app_-d-area x=7 y=37"), "!input");
    t.send("!pointerup 0 app_-d-area button=0");
    // One without ends does.
    t.send("?expand 1 app:e kind=dial min=0 max=360 endless default-value=350");
    t.send("!keydown 0 app_-e-root key=PageUp");
    let out = t.send("!keydown 1 app_-e-root key=ArrowUp");
    has(&out, "!change 2 app:e value=1\n");
}

#[test]
fn extreme_dials_are_harmless() {
    let mut t = Test::new();
    for (min, max, step) in [(0, 0, 1), (5, -5, 0), (0, 1, -1), (0, 1_000_000_000, 1)] {
        let out = t.send(&format!(
            "?expand 0 app:d kind=dial min={min} max={max} step={step} value=x ticks=9999"
        ));
        has_not(&out, "NaN");
        has_not(&out, "inf ");
        has_not(&out, "+view app_-d-tick41");
        has_not(&t.send("!pointerdown 0 app_-d-area button=0"), "NaN");
        has_not(&t.send("!pointerup 0 app_-d-area button=0"), "NaN");
    }
}

#[test]
fn a_spinner_goes_on_by_itself() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:s kind=spinner label=\"Looking…\"");
    has(&out, "role=progressbar aria-label=Looking…");
    has(&out, "+timer app_-s-turn delay=50");
    let out = t.send("!fire 0 app_-s-turn");
    has(&out, "rotate=21600");
    has(&out, "duration-[60000ms]");
    has(&out, "+timer app_-s-turn delay=60000");
    // It isn't begun again if something else changes.
    has_not(&t.send("?expand 1 app:s kind=spinner label=A"), "+timer");
    for _ in 0..39 {
        t.send("!fire 1 app_-s-turn");
    }
    let out = t.send("!fire 2 app_-s-turn");
    has(&out, "rotate=0");
    has_not(&out, "ease-linear");
    // Without motion, it only gets fainter.
    let out = t.send("+appearance settings:look reduced-motion");
    has(&out, "rotate=0");
    let out = t.send("!fire 3 app_-s-turn");
    has(&out, "opacity-40");
    has(&out, "rotate=0");
    has(&t.send("?expand 2 app:s kind=spinner paused"), "-timer");
    t.send("?expand 3 app:s kind=spinner");
    has(&t.send("-spinner app:s"), "-timer app_-s-turn");
}

#[test]
fn lights_say_what_they_mean() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:l kind=status-light state=bad label=Server");
    has(&out, "aria-label=\"Server, Error\"");
    has(&out, "skin-status-light-bad");
    has_not(&out, "+icon");
    let out = t.send("@appearance settings:look differentiate-without-color");
    has(&out, "-view app_-l-light");
    has(&out, "+view app_-l-sign");
    has(&out, "+text app_-l-letter content=×");
    let out = t.send("?expand 1 app:l kind=status-light state=nonsense");
    has(&out, "aria-label=Inactive");
    has(&out, "+view app_-l-sign");
    let out = t.send("@appearance settings:look ~differentiate-without-color");
    has(&out, "-view app_-l-sign");
    has(&out, "skin-status-light-off");
}

#[test]
fn links_and_help_are_pressed() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:l kind=hyperlink label=Site url=https://example.org visited");
    has(&out, "role=link aria-label=Site cursor=pointer");
    has(&out, "skin-link skin-link-visited");
    has(
        &t.send("!pointerenter 0 app_-l-root"),
        "skin-link-visited skin-link-hover",
    );
    has(
        &t.send("!pointerdown 0 app_-l-root button=0"),
        "skin-link-pressed",
    );
    has_not(&t.send("!pointerup 0 app_-l-root button=0"), "!press");
    let out = t.send("!click 0 app_-l-root seat=c:s");
    has(&out, "!press 0 app:l seat=c:s url=https://example.org");
    t.send("!focus 0 app_-l-root");
    has_not(&t.send("!keydown 0 app_-l-root key=\" \""), "!press");
    has(&t.send("!keyup 0 app_-l-root key=\" \""), "!press 1 app:l");
    // A button has to be pressed, not only let go.
    has_not(&t.send("!keyup 1 app_-l-root key=\" \""), "!press");

    let out = t.send("?expand 1 app:h kind=help-button url=help:notes");
    has(&out, "role=button aria-label=Help");
    has(&out, "content=\"?\"");
    has(&t.send("!click 1 app_-h-root"), "url=help:notes");
    let out = t.send("?expand 2 app:h kind=help-button disabled");
    has_not(&out, "focusable");
    has_not(&t.send("!click 2 app_-h-root"), "!press");
}

#[test]
fn those_of_a_platform() {
    let mut t = Test::new();
    t.send("+native-widgets host:w types=\"button spinner hyperlink dial status-light\"");
    let out = t.send("?expand 0 app:h kind=help-button url=help:notes");
    has(
        &out,
        "+native app_-h-root widget=button aria-label=Help label=\"?\"",
    );
    has(
        &t.send("!press 0 app_-h-root"),
        "!press 0 app:h url=help:notes",
    );
    let out = t.send("?expand 1 app:s kind=spinner label=Loading size=lg");
    has(&out, "widget=spinner label=Loading size=lg");
    has_not(&out, "+timer");
    let out = t.send("?expand 2 app:l kind=hyperlink label=Site url=https://a.org variant=term");
    has(
        &out,
        "widget=hyperlink label=Site url=https://a.org variant=term",
    );
    let out = t.send("?expand 3 app:x kind=status-light state=good");
    has(&out, "widget=status-light state=good aria-label=OK");
    let out = t.send("?expand 4 app:d kind=dial default-value=5 min=0 max=10");
    has(&out, "widget=dial min=0 max=10 value=5 step=1");
    let out = t.send("!input 0 app_-d-root value=7.2");
    has(&out, "!input 0 app:d value=7");
    let out = t.send("!change 0 app_-d-root value=7.4");
    has_not(&out, "!input 1");
    has(&out, "!change 0 app:d value=7");
    has(
        &t.send("!change 1 app_-d-root value=9"),
        "!change 1 app:d value=9",
    );
    // Our look again
    let out = t.send("@appearance settings:look look=byo");
    has(&out, "+view app_-d-root");
    has(&out, "+timer app_-s-turn");
    // Hosts can't draw the arc around a dial.
    has_not(&out, "conic-gradient");
    has(&out, "skin-dial-tick");
    let out = t.send("@appearance settings:look ~look");
    has(&out, "+native app_-d-root");
    has(&out, "-timer app_-s-turn");
}
