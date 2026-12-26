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
}
