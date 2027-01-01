//! Where the buttons of a dialog are

use super::*;

const D: &str = "app_-d";

fn expand(props: &str) -> String {
    let out = Test::new().send(&format!("?expand 0 app:d kind=dialog {props}"));
    // Whatever it is, all of it can be read.
    let body = out.trim_start_matches("\x1b_B").trim_end();
    parse(body.trim_end_matches("\x1b\\")).expect("it is valid");
    out
}

/// Whether these are there, one after the other
fn has_in_order(out: &str, all: &[&str]) {
    let mut rest = out;
    for one in all {
        let Some(at) = rest.find(one) else {
            panic!("{one} isn't there, or not after those before it: {out}");
        };
        rest = &rest[at + one.len()..];
    }
}

fn row() -> String {
    format!("+view {D}-buttons ")
}

fn bar() -> String {
    format!("+view {D}-bar ")
}

#[test]
fn on_a_computer() {
    let out = expand(r#"title=New actions="cancel=Cancel\nconfirm=Create""#);
    let (title, middle, row) = (
        format!("+text {D}-title content=New class=\"text-base font-semibold"),
        format!("+scroll-view {D}-middle-scroll "),
        row(),
    );
    has_in_order(
        &out,
        &[&title, &middle, "::_ {", &row, "::cancel {", "::confirm {"],
    );
    // As it always was
    let look = "class=\"w-full shrink-0 flex-row items-center justify-end gap-buttons\"";
    has(&out, look);
    has_not(&out, &format!("{D}-space"));
    has_not(&out, "::danger");
    // A list scrolls by itself, and some have their title elsewhere.
    let out = expand(r#"title=New fills title-in-bar actions="confirm=Done""#);
    has_not(&out, "scroll-view");
    has_not(&out, "content=New");
}

#[test]
fn others_are_at_the_left() {
    let out = expand(
        r#"actions="danger=Delete\nextra=Options…\nnote=\nalso=Copy\ncancel=Cancel\nconfirm=OK""#,
    );
    let space = format!("+view {D}-space ");
    has_in_order(
        &out,
        &[
            &row(),
            "::danger {",
            "::extra {",
            &space,
            "::note {",
            "::also {",
            "::cancel {",
            "::confirm {",
        ],
    );
    let out = expand(r#"cancel-apart actions="cancel=Cancel\nconfirm=Go""#);
    has_in_order(&out, &["::cancel {", &space, "::confirm {"]);
}

#[test]
fn without_buttons() {
    for device in ["", "device=phone"] {
        let out = expand(&format!("title=Wait actions=\"\" {device}"));
        has(&out, "content=Wait");
        for part in [row(), bar(), format!("{D}-others")] {
            has_not(&out, &part);
        }
    }
    // Whoever doesn't say which there are gets a place for each.
    for device in ["", "device=phone"] {
        let out = expand(&format!("title=Wait {device}"));
        has_in_order(&out, &[&row(), "::danger {", "::confirm {"]);
        has_not(&out, &bar());
    }
}

#[test]
fn on_a_phone() {
    let out = expand(
        r#"device=phone title=New title-in-bar actions="danger=Delete\nextra=Options…\ncancel=Cancel\nconfirm=Create""#,
    );
    let (title, others) = (
        format!("+text {D}-title content=New "),
        format!("+view {D}-others "),
    );
    has_in_order(
        &out,
        &[
            &bar(),
            "::cancel {",
            &title,
            "::confirm {",
            "::_ {",
            &others,
            "::extra {",
            "::danger {",
        ],
    );
    has_not(&out, &row());
    // Only Done is at the right.
    let out = expand(r#"device=phone actions="confirm=Done""#);
    let end = format!("+view {D}-end ");
    has_in_order(&out, &[&bar(), &end, "::confirm {"]);
    has_not(&out, &others);
}

#[test]
fn what_does_not_fit_in_a_bar() {
    let long = "Do You Want to Share This Folder?";
    // A long title is below it.
    let out = expand(&format!(
        "device=phone title=\"{long}\" actions=\"cancel=Cancel\\nconfirm=Share\""
    ));
    let end = format!("+view {D}-end ");
    has_in_order(&out, &[&bar(), &end, long, "::_ {"]);
    for all in [
        // Together, they are too long.
        r#"actions="cancel=Keep Current Settings\nconfirm=Match""#,
        // Two that go on
        r#"actions="confirm=Print\nconfirm=Save""#,
        r#"question actions="cancel=Cancel\nconfirm=Unlock""#,
        r#"actions="danger=Delete""#,
    ] {
        let out = expand(&format!("device=phone {all}"));
        has(&out, &row());
        has(&out, "flex-wrap");
        has_not(&out, &bar());
    }
}

#[test]
fn it_says_when_it_moves() {
    // Both have a place for the buttons, so the orchestrator moves them there.
    let props = r#"kind=dialog actions="cancel=Cancel\nconfirm=OK""#;
    let mut t = Test::new();
    let before = t.send(&format!("?expand 0 app:d {props}"));
    let after = t.send(&format!("?expand 1 app:d {props} device=phone"));
    for out in [before, after] {
        assert_eq!(out.matches("::cancel {").count(), 1, "{out}");
        assert_eq!(out.matches("::confirm {").count(), 1, "{out}");
        assert_eq!(out.matches("::_ {").count(), 1, "{out}");
    }
}

#[test]
fn what_people_want_can_be_first() {
    let mut t = Test::new();
    t.send("+appearance settings:look button-order=confirm-first");
    let props = r#"kind=dialog actions="cancel=Cancel\nconfirm=OK""#;
    let out = t.send(&format!("?expand 0 app:d {props}"));
    assert!(
        out.find("::confirm").unwrap() < out.find("::cancel").unwrap(),
        "{out}"
    );
    t.send("+appearance settings:look");
    let out = t.send(&format!("?expand 1 app:d {props}"));
    assert!(
        out.find("::cancel").unwrap() < out.find("::confirm").unwrap(),
        "{out}"
    );
}

#[test]
fn a_theme_can_have_the_buttons_at_the_top() {
    let mut t = Test::new();
    t.send("+appearance settings:look dialog-buttons=bar");
    let props = r#"kind=dialog title=Edit actions="cancel=Cancel\nconfirm=OK""#;
    let out = t.send(&format!("?expand 0 app:d {props}"));
    assert!(
        out.find("::confirm").unwrap() < out.find("::_").unwrap(),
        "{out}"
    );
    let out = t.send(&format!("?expand 1 app:d {props} question"));
    assert!(
        out.find("::_").unwrap() < out.find("::confirm").unwrap(),
        "{out}"
    );
}
