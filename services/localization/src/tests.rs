use byo::parser::parse;

use super::*;

struct Test<F> {
    localization: Localization,
    take: F,
}

fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let localization = Localization::new(out);
    let mut test = Test { localization, take };
    test.send("+region settings:region language=en");
    test
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.localization.input(parse(payload).unwrap());
        (self.take)()
    }

    fn language(&mut self, languages: &str) -> String {
        self.send(&format!("@region settings:region language=\"{languages}\""))
    }

    /// With the example that is in our folder
    fn with_example(&mut self) {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/example/po");
        self.send(&format!("?expand 0 app:main kind=catalog path=\"{path}\""));
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

const NOTES: &str = "message=\"{count} note\" plural=\"{count} notes\"";

#[test]
fn texts_follow_the_language() {
    let mut t = start();
    t.with_example();
    let out = t.send(&format!(
        "?expand 1 app:left kind=t {NOTES} arg-count=3 class=text-sm"
    ));
    has(&out, ".expand 1");
    has(&out, "+text app_-left content=\"3 notes\" class=text-sm");
    t.send("?expand 2 app:ok kind=t message=Save");
    let out = t.language("pt-BR en");
    // All in one
    assert_eq!(out.matches("\x1b_B").count(), 1, "{out}");
    has(&out, "@text app_-left content=\"3 notas\"");
    has(&out, "@text app_-ok content=Salvar");
    assert_eq!(t.language("pt-BR"), "");
    has(&t.language("ja"), "content=3件のメモ");
    has(&t.language("he"), "content=\"3 פתקים\"");
    has(&t.language("ar"), "content=\"3 ملاحظات\"");
    // Nobody has translated it to this.
    has(&t.language("sw"), "content=\"3 notes\"");
    t.send("-t app:left");
    assert!(!t.language("ja").contains("left"));
}

#[test]
fn forms() {
    let mut t = start();
    t.with_example();
    t.language("ar");
    let mut of = |n: u32| t.send(&format!("?expand 1 app:n kind=t {NOTES} arg-count={n}"));
    for (n, text) in [
        (0, "لا توجد ملاحظات"),
        (1, "ملاحظة واحدة"),
        (2, "ملاحظتان"),
        (3, "3 ملاحظات"),
        (11, "11 ملاحظة"),
        (100, "100 ملاحظة"),
    ] {
        has(&of(n).replace('"', ""), &format!("content={text}\n"));
    }
    let shared = "message=\"{name} shared a note with you\" arg-name=Ana arg-gender";
    t.language("he");
    has(
        &t.send(&format!("?expand 1 app:s kind=t {shared}=female")),
        "שיתפה",
    );
    has(
        &t.send(&format!("?expand 1 app:s kind=t {shared}=male")),
        "שיתף",
    );
}

/// A program without translations of its own gets common words, and one with some only if it is in that language.
#[test]
fn common_words() {
    let mut t = start();
    // Nobody has translated anything into the first one yet.
    t.language("cy ja");
    let cancel = "kind=t message=Cancel";
    has(
        &t.send(&format!("?expand 1 small:c {cancel}")),
        "キャンセル",
    );
    has(&t.send("?expand 1 small:c kind=t message=Close"), "閉じる");
    t.send("?expand 1 only:main kind=catalog language=pt-BR text=\"msgid \\\"A\\\"\\nmsgstr \\\"B\\\"\"");
    has(
        &t.send(&format!("?expand 2 only:c {cancel}")),
        "content=Cancel",
    );
    t.language("pt-BR");
    has(
        &t.send(&format!("?expand 2 only:c {cancel}")),
        "content=Cancelar",
    );
    has(&t.send("?expand 2 only:a kind=t message=A"), "content=B");
}

#[test]
fn the_text_can_be_asked_for() {
    let mut t = start();
    t.send("?expand 1 a:b kind=t message=\"Hi {name}\" arg-name=Ana");
    has(&t.send("?text 5 a:b"), ".text 5 text=\"Hi Ana\"");
    has(&t.send("?text 6 a:c"), ".text 6 error");
}

/// Without a `t`, with one's own catalog
#[test]
fn a_message_can_be_asked_for() {
    let mut t = start();
    t.with_example();
    t.language("pt-BR en");
    let mut ask = |more: &str| t.send(&format!("?text 5 app:main {NOTES} arg-count=3 {more}"));
    has(&ask(""), ".text 5 text=\"3 notas\" language=pt-BR");
    has(&ask("language=ja"), "text=3件のメモ language=ja");
    has(
        &ask("language=he"),
        "text=\"3 פתקים\" direction=rtl language=he",
    );
    // What someone wants isn't there.
    has(&ask("language=sw"), "text=\"3 notes\" language=en");
    has(&ask("language=sw fallback=\"cy ja\""), "language=ja");
    // After that of the source, nothing else counts.
    has(
        &ask("language=en fallback=ja"),
        "text=\"3 notes\" language=en",
    );
    // As with the language of the settings
    has(&ask("language=auto"), "language=pt-BR");
    has(&ask("language=\"../../x\""), "language=pt-BR");
    has(&t.send("?text 6 app:main"), ".text 6 error=no-message");
    has(
        &t.send("?text 7 other:main message=Save"),
        ".text 7 error=unknown",
    );
}

#[test]
fn numbers_are_those_of_the_language() {
    let mut t = start();
    t.send("?expand 0 a:m kind=catalog");
    let ask = "?text 1 a:m message=\"{n, number} km\" arg-n=12345.5";
    has(&t.send(ask), "text=\"12,345.5 km\" language=en");
    t.send("?expand 0 a:m kind=catalog language=de text=\"msgid \\\"{n, number} km\\\"\\nmsgstr \\\"{n, number} km\\\"\"");
    has(
        &t.send(&format!("{ask} language=de")),
        "text=\"12.345,5 km\" language=de",
    );
}

/// A `t` can also be asked for in another language, or with other arguments.
#[test]
fn a_text_in_another_language() {
    let mut t = start();
    t.with_example();
    t.send(&format!("?expand 1 app:left kind=t {NOTES} arg-count=3"));
    has(&t.send("?text 1 app:left language=pt-BR"), "\"3 notas\"");
    has(&t.send("?text 2 app:left arg-count=1"), "\"1 note\"");
    // It is still shown as it was.
    has(&t.send("?text 3 app:left"), "\"3 notes\"");
}

/// An empty catalog is enough to ask for words that all programs have in common.
#[test]
fn common_words_without_translations() {
    let mut t = start();
    t.send("?expand 0 small:main kind=catalog");
    has(
        &t.send("?text 1 small:main message=Cancel language=ja"),
        "text=キャンセル language=ja",
    );
}

#[test]
fn mistakes_show_the_source() {
    let mut t = start();
    t.language("de");
    t.send("?expand 0 a:m kind=catalog language=de text=\"msgid \\\"Hi {name}\\\"\\nmsgstr \\\"Hallo {name\\\"\"");
    has(
        &t.send("?expand 1 a:b kind=t message=\"Hi {name}\" arg-name=Ana"),
        "content=\"Hi Ana\"",
    );
    has(
        &t.send("?expand 1 a:b kind=t message=\"{\""),
        "content=\"{\"",
    );
    // Only the one of the settings counts.
    assert_eq!(t.send("+region other:region language=ja"), "");
}

#[test]
fn several_languages_in_one_object() {
    let mut t = start();
    t.send("?expand 0 app:main kind=catalog text-pt-BR='msgid \"Tea\"\nmsgstr \"Chá\"' text-ja='msgid \"Tea\"\nmsgstr \"茶\"'");
    t.send("?expand 1 app:tea kind=t message=Tea");
    has(&t.language("ja"), "content=茶");
    t.send("?expand 2 app:main kind=catalog text-de='msgid \"Tea\"\nmsgstr \"Tee\"'");
    has(&t.language("de"), "content=Tee");
}
