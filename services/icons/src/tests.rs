use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

fn say(icons: &mut Icons, text: &str) {
    parse(text)
        .unwrap()
        .into_iter()
        .for_each(|c| icons.command(c));
}

#[test]
fn icons_are_sent_once_and_the_first_name_counts() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "?expand 0 files:a kind=icon name='sf:there.is.none mime:text/plain' size=20 class=mt-1",
    );
    let first = written();
    assert!(first.contains("i=1,f=32,s=40,v=40"), "{first}");
    assert!(first.contains(".expand 0 {"));
    assert!(first.contains("+view i1 width=20 height=20 class=\"shrink-0 mt-1\""));
    assert!(first.contains("$img(1)"));
    say(
        &mut icons,
        "?expand 1 other:a kind=icon name=mime:text/plain size=20",
    );
    let second = written();
    assert!(second.contains("+view i2 ") && second.contains("$img(1)"));
    assert!(!second.contains("f=32"), "it is there already");
    // The same object again
    say(
        &mut icons,
        "?expand 2 files:a kind=icon name=mime:text/plain size=40",
    );
    assert!(written().contains("+view i1 width=40 "));
}

#[test]
fn without_an_icon_there_is_what_is_inside() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    for name in ["sf:../../secret", "fd:/etc/passwd", "what:ever", "''"] {
        say(&mut icons, &format!("?expand 0 a:x kind=icon name={name}"));
        assert!(written().contains("::_ {"), "{name}");
    }
    say(&mut icons, "?expand 1 a:y kind=icon name=emoji:🦆 size=20");
    let duck = written();
    assert!(
        duck.contains("content=🦆") && duck.contains("text-[16px]"),
        "{duck}"
    );
}

#[test]
fn apps_have_the_icon_that_they_say() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "+app-icon apps:app-icon-org_a for=org_a name=org.byo.Notes background='#112233'",
    );
    let draw = |icons: &mut Icons| {
        let mut count = 0;
        while let Some(job) = icons.apps.jobs.take() {
            let picture = Picture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            };
            icons.loaded(&job, Some(picture));
            count += 1;
        }
        count
    };
    // Its space is there before the picture is, and no other name counts.
    say(
        &mut icons,
        "?expand 0 dock:a kind=icon name='app:org_a sf:app.fill' size=20",
    );
    let out = written();
    assert!(out.contains("+view i1 width=20 height=20") && !out.contains("$img"));
    // The small one, and that which every app has
    assert_eq!(draw(&mut icons), 2);
    let out = written();
    assert!(
        out.contains("+view i1-in") && out.contains("$img(1)"),
        "{out}"
    );
    // For a larger one, there is the small one until it is drawn.
    say(
        &mut icons,
        "?expand 1 dock:b kind=icon name=app:org_a size=64",
    );
    assert!(written().contains("$img(2)"));
    assert_eq!(draw(&mut icons), 1);
    assert!(written().contains("$img(3)"));
    // All sizes get tiles, and the old pictures stay until then.
    say(&mut icons, "+appearance s:look app-icon-shape=circle");
    assert!(!written().contains("a=d"));
    assert_eq!(draw(&mut icons), 3);
    assert!(written().contains("a=d"));
    say(&mut icons, "@appearance s:look app-icon-shape=circle");
    assert_eq!(draw(&mut icons), 0);
    // It goes with the setting.
    say(&mut icons, "@appearance s:look ~app-icon-shape");
    assert_eq!(draw(&mut icons), 3);
    written();
    say(&mut icons, "-app-icon apps:app-icon-org_a");
    say(
        &mut icons,
        "?expand 2 dock:c kind=icon name=app:org_a size=20",
    );
    assert!(written().contains("::_ {"));
}

#[test]
fn pictures_that_nobody_shows_are_forgotten() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "?expand 0 a:x kind=icon name=mime:text/plain size=8",
    );
    for size in 9..=9 + SPARE + 1 {
        say(
            &mut icons,
            &format!("?expand 1 a:y kind=icon name=mime:text/plain size={size}"),
        );
    }
    assert!(icons.known.len() < SPARE);
    let all = written();
    assert!(all.contains("a=d,d=I,i=2,") && !all.contains("a=d,d=I,i=1,"));
}

#[test]
fn icons_with_the_accent_color_change_with_it() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "?expand 0 a:x kind=icon name=mime:text/plain accent size=8 \
         ?expand 1 a:y kind=icon name=mime:text/plain size=8 \
         +appearance settings:look accent=multicolor",
    );
    let first = written();
    assert!(!first.contains("-view"), "they stay as they are: {first}");
    say(&mut icons, "@appearance settings:look accent='#ec4899'");
    let pink = written();
    assert!(pink.contains("-view i1-in") && pink.contains("a=d,d=I,i=1,"));
    assert!(!pink.contains("-view i2-in"), "{pink}");
    // Someone can want a color for everything else.
    say(&mut icons, "@appearance settings:look icon-colors=own");
    assert_eq!(icons.tint, None);
    say(&mut icons, "@appearance settings:look accent='#22c55e'");
    assert_eq!(icons.tint, None);
    say(&mut icons, "@appearance settings:look icon-colors=accent");
    assert_eq!(icons.tint, Tint::new("#22c55e"));
}

#[test]
fn symbols_have_the_color_that_a_class_says() {
    assert_eq!(color_of("shrink-0 opacity-50"), "fg");
    assert_eq!(color_of("text-white shrink-0"), "white");
    assert_eq!(color_of("text-fg text-white/70"), "white/70");
}

/// Wait for an answer that is made elsewhere.
fn wait(written: &impl Fn() -> String) -> String {
    let start = std::time::Instant::now();
    let mut all = String::new();
    while start.elapsed().as_secs() < 20 {
        all += &written();
        if all.ends_with("\x1b\\") {
            return all;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("there is no answer: {all}");
}

#[test]
fn others_can_ask_what_there_is() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    icons.tell();
    assert!(written().contains("+icons all version=1 theme="));
    icons.tell();
    assert_eq!(written(), "", "nothing is new");
    say(&mut icons, "+app-icon apps:app-icon-gimp name=gimp");
    icons.tell();
    assert!(written().contains("version=2"));
    say(&mut icons, "+app-icon apps:app-icon-gimp name=other");
    icons.tell();
    assert_eq!(written(), "", "it is the same app");

    say(&mut icons, "?icons 7 icons:all set=app");
    let apps = wait(&written);
    assert!(apps.contains(".icons 7 count=1"), "{apps}");
    assert!(apps.contains("text=\"gimp\\t\\t\""), "{apps}");
    say(&mut icons, "?icons 8 icons:all set=what");
    assert!(wait(&written).contains(".icons 8 error=no-such-set"));
    say(&mut icons, "?icons 9 icons:all set=mime inline");
    assert!(wait(&written).contains("image/png\\timage\\t"));
    say(&mut icons, "?icon 0 icons:all name=sf:there.is.none");
    assert!(wait(&written).contains(".icon 0 error=no-such-icon"));
    say(&mut icons, "?other 0 icons:all");
    assert!(written().contains(".other 0 error=unhandled"));
}

#[test]
fn others_can_have_a_picture() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "?picture 0 icons:all name='sf:there.is.none mime:text/plain' size=32",
    );
    let answer = wait(&written);
    let path = answer.split("path=").nth(1).expect(&answer);
    let path = path.split(['\n', ' ']).next().unwrap().trim_matches('"');
    let data = byo::memory::read(path, 1 << 20).unwrap();
    assert!(data.starts_with(b"\x89PNG"));
    assert!(answer.contains("type=image/png width="), "{answer}");
    say(
        &mut icons,
        "?picture 1 icons:all name=sf:there.is.none size=32",
    );
    assert!(wait(&written).contains("error=no-such-icon"));
}

#[test]
fn one_can_be_from_another_theme() {
    // They are fetched, so there may be none.
    if icons::file_of("sf:house", 32).is_none() {
        return;
    }
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(&mut icons, "?expand 0 a:x kind=icon name=sf:house size=16");
    assert!(written().contains("i=1,f=32"));
    let own = "?expand 1 a:y kind=icon name=sf:house size=16 symbol-theme=NudgeMonochrome";
    say(&mut icons, own);
    // Another picture, which is only a shape
    let other = written();
    assert!(other.contains("i=2,f=32"), "{other}");
    assert!(other.contains("background-image-color"), "{other}");
    assert_ne!(icons::chosen_symbols(), "NudgeMonochrome");
}

#[test]
fn some_are_drawn_by_others() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    say(
        &mut icons,
        "+app-icon apps:app-icon-clock name='fd:clock' ?expand 0 a:x kind=icon name=app:clock size=32",
    );
    assert!(written().contains("+view i1-in"));
    say(&mut icons, "+live-icon widgets:live-clock for=clock");
    let live = written();
    assert!(live.contains("-view i1-in"), "{live}");
    assert!(
        live.contains("+widget-view i1-in icon=clock size=32"),
        "{live}"
    );
    // Another theme shows what it has itself.
    say(
        &mut icons,
        "?expand 1 a:y kind=icon name=app:clock size=32 icon-theme=Nudge",
    );
    assert!(!written().contains("widget-view"));
    say(&mut icons, "+appearance x:look app-icon-shape=circle");
    let round = written();
    assert!(
        round.contains("-widget-view i1-in") && round.contains("shape=circle"),
        "{round}"
    );
    say(&mut icons, "-live-icon widgets:live-clock");
    let usual = written();
    assert!(
        usual.contains("-widget-view i1-in") && usual.contains("+view i1-in"),
        "{usual}"
    );
}

#[test]
fn others_can_have_icons_on_tiles() {
    let (out, written) = test_out();
    let mut icons = Icons::new(out);
    // What is inside is there without the sets, and tiles are for pictures only.
    say(
        &mut icons,
        "?expand 0 w:a kind=icon name='calendar:40+JAN' size=32 tile",
    );
    assert!(written().contains("::_ {"));
    say(
        &mut icons,
        "?expand 1 w:b kind=icon name=mime:text/plain size=32 tile background='#102030'",
    );
    let plain = written();
    assert!(
        plain.contains("s=64,v=64") && !plain.contains("background-image-"),
        "{plain}"
    );
    // It gets the shape of people, as those of apps.
    say(&mut icons, "+appearance x:look app-icon-shape=circle");
    let round = written();
    assert!(
        round.contains("s=64,v=64") && round.contains("+view i2-in"),
        "{round}"
    );
}

/// Draws some for people to look at: `BYO_LOOK=<folder> cargo test -p byo-icons -- --ignored look`
#[test]
#[ignore]
fn look_at_tiles() {
    let folder = std::path::PathBuf::from(std::env::var_os("BYO_LOOK").expect("a folder"));
    let names = [
        "calendar:1+JAN",
        "calendar:31+DEC",
        "calendar:17+JUL",
        "calendar:8+MAY",
        "calendar:28+FEB",
        "sf:sun.max.fill fd:weather-clear",
        "sf:cloud.moon.rain.fill fd:weather-showers-scattered",
        "sf:cloud.bolt.rain.fill fd:weather-storm",
        "sf:cloud.fog.fill fd:weather-fog",
    ];
    for theme in ["Nudge", "NudgeFlat", "Adwaita"] {
        for shape in [Shape::None, Shape::Squircle] {
            for (i, name) in names.iter().enumerate() {
                let themes = [Some(theme.to_owned()), None];
                let back = (i > 4).then_some([0x3f, 0x8f, 0xe0]);
                let tile = Tile {
                    shape: None,
                    background: back,
                };
                let tiles = Tiles {
                    shape,
                    is_shaded: true,
                    ..Tiles::default()
                };
                let picture = on_tile(name, 128, &themes, &tile, tiles).expect(name);
                let file = folder.join(format!("{theme}-{shape:?}-{i}.png"));
                std::fs::write(file, picture.to_png().unwrap()).unwrap();
            }
        }
    }
}

#[test]
fn libraries_have_different_names_for_the_same() {
    // They are fetched, so there may be none.
    let Some(ours) = icons::file_of("sf:arrow.left", 32) else {
        return;
    };
    for name in ["md:arrow_back", "fluent:Back"] {
        let names = names_of(name).join(" ");
        assert_eq!(icons::file_of(&names, 32).as_ref(), Some(&ours), "{names}");
        assert!(icons::by_name(&names, 32).is_some(), "{names}");
    }
    assert_eq!(names_of("fd:go-next  sf:plus"), ["fd:go-next", "sf:plus"]);
}

#[test]
fn lists_have_the_names_of_other_libraries() {
    // They are fetched, so there may be none.
    if icons::file_of("sf:arrow.left", 32).is_none() {
        return;
    }
    for (set, name) in [("md", "arrow_back"), ("fluent", "Back")] {
        let list = list::List::of(set, Vec::new()).unwrap();
        let lines = list.lines();
        let line = lines.lines().find(|l| l.starts_with(&format!("{name}\t")));
        assert!(line.is_some_and(|l| !l.ends_with('\t')), "{set}: {line:?}");
        let about = list::about(&format!("{set}:{name}"));
        assert!(about.contains(&val("found", "arrow.left")), "{about:?}");
    }
}
