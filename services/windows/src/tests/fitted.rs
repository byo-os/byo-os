use super::*;

const SHEET: &str = "width=300 height=200 parent=a sheet modal fixed fit-height";

/// The compositor says how high the content of a window wants to be.
fn fit(t: &mut Test, name: &str, height: f64) -> String {
    t.send(&format!(
        "!fit 7 app_-{name}-content width=300 height={height:.1}"
    ))
}

/// It was opened just now, however long that has taken here.
fn is_new(t: &mut Test, name: &str) {
    let window = t.0.windows.get_mut(&format!("app:{name}")).unwrap();
    let later = Duration::from_secs(600);
    if let Some((_, until)) = &mut window.arrival {
        *until += later;
    }
    window.settles = window.settles.map(|until| until + later);
}

fn height(t: &Test, name: &str) -> f64 {
    t.window(name).drawn().h
}

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn sheets_are_as_high_as_what_is_in_them() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    has(&t.open("b", SHEET), "events=fit");
    is_new(&mut t, "b");
    // It is that high at once, as it has only begun to slide out.
    let out = fit(&mut t, "b", 320.4);
    has(&out, "!ack fit 7 handled=true");
    has(&out, "@view app_-b-content width=300 height=321");
    has(&out, "width=300 height=321 x=250 y=136");
    has_no(&out, "height 200ms");
    assert_eq!(height(&t, "b"), 321.0);
    has_no(&fit(&mut t, "b", 320.4), "!configure");

    // What the app says about it doesn't count any more.
    let out = t.open("b", &SHEET.replace("200", "500"));
    has(&out, "width=300 height=321");
    has_no(&out, "!configure");
    has_no(&out, "height 200ms");

    // From now on, it grows and shrinks.
    let out = fit(&mut t, "b", 400.0);
    has(&out, "height 200ms ease-out");
    has(&out, "width=300 height=400 x=250");
    has(&fit(&mut t, "b", 250.0), "height 200ms ease-out");
    assert_eq!(height(&t, "b"), 250.0);
    // Without the flag, it is up to the app again.
    t.open("b", "width=300 height=200 parent=a sheet modal fixed");
    assert_eq!(height(&t, "b"), 200.0);
}

#[test]
fn nothing_scrolls_before_the_height_is_known() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    // What is in it has all of the space that there could be, and nobody sees that.
    let out = t.open("b", SHEET);
    has(&out, "+view app_-b-content top=0 width=300 height=664 ");
    has(&out, "emerge-0\"");
    has_no(&out, " width=300 height=664 x=");
    assert_eq!(height(&t, "b"), 200.0);
    let out = fit(&mut t, "b", 200.0);
    has(&out, "@view app_-b-content width=300 height=200");
    has_no(&out, "emerge-0");

    // Nothing in this one scrolls, so its height is what the app says. Only now, it hears that this is too much.
    let much = "width=300 height=900 parent=a sheet fit-height";
    has_no(&t.open("c", much), " width=300 height=664 x=");
    let out = t.later(300);
    has(&out, "@view app_-c-content width=300 height=900");
    has(&out, "width=300 height=664 x=250");
    has_no(&out, "emerge-0");
    assert!(t.window("c").settles.is_none());
}

#[test]
fn no_higher_than_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    t.open("b", SHEET);
    let out = fit(&mut t, "b", 2000.0);
    has(&out, "max-height=664 width=300 height=664 ");
    // Such as a keyboard on the screen
    let out = t.send("+reserve keys:space bottom=273 keyboard");
    // The window moves up above it.
    has(&out, "width=300 height=400 ");
    assert_eq!((t.at("a").1, height(&t, "b")), (91.0, 400.0));
    t.send("-reserve keys:space");
    assert_eq!(height(&t, "b"), 673.0);
    // One that isn't cut off stays as high as it is, wherever its window goes.
    fit(&mut t, "b", 300.0);
    t.open("a", "width=600 height=400 x=100 y=600");
    assert_eq!((t.at("b").1, height(&t, "b")), (600.0, 300.0));
}

#[test]
fn dialogs_appear_with_their_height() {
    let mut t = Test::new();
    t.send(&format!("+appearance s:look {DIALOG_BOXES}"));
    t.open("a", "width=600 height=400 x=10 y=136");
    has(&t.open("b", SHEET), "opacity=0");
    is_new(&mut t, "b");
    fit(&mut t, "b", 400.0);
    // In the middle of the screen, and a bit above that
    assert_eq!((t.at("b"), height(&t, "b")), ((350.0, 161.0), 400.0));
    let shift = t.window("b").shift;
    assert!(shift.opacity == 1.0 && shift.is_direct);

    // Nobody waits for long if nothing says how high it should be.
    t.open("c", SHEET);
    assert_eq!(t.window("c").shift.opacity, 0.0);
    t.later(300);
    assert_eq!(t.window("c").shift.opacity, 1.0);
    assert_eq!(height(&t, "c"), 200.0);
}

#[test]
fn fixed_windows_are_as_high_as_what_is_in_them() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 fixed fit-height");
    is_new(&mut t, "a");
    let out = fit(&mut t, "a", 500.0);
    // Where it would be if it had been that high from the start
    assert_eq!((t.at("a"), height(&t, "a")), ((236.0, 68.0), 500.0));
    has(&out, "width=400 height=536");
    has(&out, " fit=500");
    // After that, its corner stays where it is.
    has(&fit(&mut t, "a", 400.0), "height 200ms ease-out");
    assert_eq!((t.at("a"), height(&t, "a")), ((236.0, 68.0), 400.0));

    // No height at all is fine, too.
    t.open("b", "width=400 fixed fit-height");
    fit(&mut t, "b", 200.0);
    assert_eq!(height(&t, "b"), 200.0);
}

#[test]
fn people_choose_the_size_of_other_windows() {
    let mut t = Test::new();
    has_no(
        &t.open("a", "width=400 height=300 fit-height"),
        "events=fit",
    );
    has(&fit(&mut t, "a", 500.0), "!ack fit 7 handled=false");
    assert_eq!(height(&t, "a"), 300.0);
    // Nobody can fake something that makes no sense.
    t.open("b", SHEET);
    t.send("!fit 0 app_-b-content height=nan");
    t.send("!fit 0 app_-b-content height=-5");
    assert_eq!(height(&t, "b"), 200.0);
}
