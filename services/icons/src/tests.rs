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
    say(&mut icons, "?expand 0 a:x kind=icon name=app:gimp size=32");
    assert!(written().contains("::_ {"));
    say(&mut icons, "+application apps:gimp icon='$img(apps:4)'");
    let told = written();
    assert!(
        told.contains("-view i1-in") && told.contains("$img(apps:4)"),
        "{told}"
    );
    say(&mut icons, "-icon a:x -application apps:gimp");
    assert_eq!(written(), "");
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
    say(&mut icons, "+application apps:gimp icon='$img(apps:4)'");
    icons.tell();
    assert!(written().contains("version=2"));
    say(&mut icons, "@application apps:gimp icon='$img(apps:5)'");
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
