use std::cell::RefCell;
use std::rc::Rc;

use super::*;

#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Test(Daemon, Output);

const ROOT: &str = "app_-f-root";

impl Test {
    fn new(props: &str) -> Self {
        let output = Output::default();
        let mut test = Self(Daemon::new(output.clone(), "text".into()), output);
        test.send(&format!("?expand 0 app:f kind=text-field {props}"));
        test.send(&format!("!focus 0 {ROOT} seat=c:s"));
        test
    }
    /// Returns the answer.
    fn send(&mut self, payload: &str) -> String {
        self.0.on_byo(payload.as_bytes());
        String::from_utf8(self.1.0.take()).unwrap()
    }
    fn event(&mut self, kind: &str, props: &str) -> String {
        self.send(&format!("!{kind} 0 {ROOT} seat=c:s {props}"))
    }
    fn text(&self) -> &str {
        self.0.fields["app:f"].editor.text()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}
#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn typing_tells_the_app() {
    let mut t = Test::new("default-value=ab");
    let out = t.event("textinput", "text=c");
    has(&out, "!input 0 app:f value=abc seat=c:s");
    has(&out, "!ack textinput 0 handled=true");
    has_not(&out, "!change");
    let out = t.event("keydown", "key=Enter");
    has(&out, "!change 0 app:f value=abc seat=c:s entered");
    // The app may do something else with it.
    has(&out, "!ack keydown 0 handled=false");
    has_not(&t.event("blur", ""), "!change");
}

#[test]
fn echoes_of_the_app_do_not_undo_typing() {
    let mut t = Test::new("value=\"\"");
    t.event("textinput", "text=a");
    t.event("textinput", "text=b");
    t.send("?expand 1 app:f kind=text-field value=a");
    assert_eq!(t.text(), "ab");
    t.send("?expand 2 app:f kind=text-field value=ab");
    t.send("?expand 3 app:f kind=text-field value=\"\"");
    assert_eq!(t.text(), "");
}

#[test]
fn shortcuts() {
    let mut t = Test::new("default-value=\"one two\"");
    t.event("keydown", "key=ArrowLeft mod-ctrl mod-shift");
    t.event("keydown", "key=x mod-ctrl");
    assert_eq!(t.text(), "one ");
    t.event("keydown", "key=Home");
    t.event("keydown", "key=v mod-meta");
    assert_eq!(t.text(), "twoone ");
    t.event("keydown", "key=z mod-ctrl");
    t.event("keydown", "key=z mod-ctrl");
    assert_eq!(t.text(), "one two");
    has(&t.event("keydown", "key=s mod-ctrl"), "handled=false");
}

#[test]
fn clicks_and_drags_select() {
    let mut t = Test::new("default-value=\"one two\"");
    let out = t.event("pointerdown", "button=0 client-x=10 client-y=5");
    has(&out, "?text-hit 0 app_-f-line client-x=10 client-y=5");
    has(&out, "capture=true");
    t.send(".text-hit 0 target=text:app_-f-t0 index=1");
    let out = t.event("pointermove", "client-x=20");
    has(&out, "?text-hit 1");
    // One question at a time
    has_not(&t.event("pointermove", "client-x=21"), "?text-hit");
    // It has been split at the caret by now.
    let out = t.send(".text-hit 1 target=text:app_-f-t1 index=2");
    has(&out, "+text app_-f-t1 content=ne");
    t.event("pointerup", "button=0");
    has_not(&t.event("pointermove", "client-x=30"), "?text-hit");
    t.event("textinput", "text=X");
    assert_eq!(t.text(), "oX two");
    t.event("dblclick", "client-x=50");
    t.send(".text-hit 2 target=text:app_-f-t1 index=2");
    t.event("keydown", "key=Backspace");
    assert_eq!(t.text(), "oX ");
}

#[test]
fn compositions_are_not_content() {
    let mut t = Test::new("default-value=ab placeholder=Type");
    t.event("keydown", "key=ArrowLeft");
    let out = t.event(
        "composition",
        "text=xyz cursor=1 spans=\"1-9 active, 7 oops, 3-1 dead\"",
    );
    has_not(&out, "!input");
    for (part, text) in [("t0", "a"), ("t1", "x"), ("t2", "yz"), ("t3", "b")] {
        has(&out, &format!("+text app_-f-{part} content={text}"));
    }
    has(&out, "border-fg-muted");
    has(&out, "border-accent");
    has_not(&out, "border-amber-400");
    let caret = out.find("+view app_-f-caret_c_s").unwrap();
    assert!(out.find("content=x").unwrap() < caret && caret < out.find("content=yz").unwrap());
    assert_eq!(t.text(), "ab");
    let out = t.event("textinput", "text=Q delete-before=1");
    has(&out, "value=Qb");
    has(&out, "-view app_-f-s3");
}

#[test]
fn context_for_input_methods() {
    let mut t = Test::new("default-value=\"one two\"");
    t.event("keydown", "key=ArrowLeft mod-ctrl mod-shift");
    let out = t.send(&format!("?text-context 7 {ROOT} seat=c:s"));
    has(
        &out,
        ".text-context 7 before=\"one \" selected=two after=\"\"",
    );
    has(&out, "caret=text:app_-f-caret_c_s");
    // Passwords stay secret.
    let mut t = Test::new("default-value=hunter2 purpose=password");
    let out = t.send(&format!("?text-context 7 {ROOT} seat=c:s"));
    has(&out, "before=\"\"");
    let out = t.event("textinput", "text=3");
    has(&out, "content=••••••••");
}

#[test]
fn everyone_has_a_caret() {
    let mut t = Test::new("default-value=abc");
    t.send(&format!("!focus 1 {ROOT} seat=d:s"));
    t.send(&format!("!keydown 0 {ROOT} key=Home seat=d:s"));
    let out = t.event("textinput", "text=d");
    has(&out, "app_-f-caret_c_s");
    has(&out, "app_-f-caret_d_s");
    has(&out, "bg-pink-400");
    let out = t.send(&format!("!blur 0 {ROOT} seat=d:s"));
    has(&out, "-view app_-f-caret_d_s");
    has(&out, "border-accent");
    has(&t.event("blur", ""), "border-line");
}

#[test]
fn focus_goes_to_the_part_that_takes_it() {
    let mut t = Test::new("");
    let out = t.send(".focus app:f seat=c:s");
    has(&out, ".focus app_-f-root seat=c:s");
}

#[test]
fn verbs_do_what_keys_do() {
    let mut t = Test::new("default-value=\"one two\"");
    t.send(".move app:f by=word to=backward extend seat=c:s");
    // Input methods only know the part that has the focus.
    let out = t.send(&format!(".cut {ROOT} seat=c:s"));
    has(&out, "!input 0 app:f value=\"one \" seat=c:s");
    t.send(".move app:f by=line to=backward");
    t.send(".paste app:f");
    assert_eq!(t.text(), "twoone ");
    t.send(".select app:f by=word");
    t.send(".delete app:f");
    t.send(".undo app:f");
    assert_eq!(t.text(), "twoone ");
    // Nobody is there, or knows what that is.
    for message in [
        ".delete app:f seat=d:s",
        ".delete app:f by=paragraph",
        ".delete app:other",
    ] {
        assert_eq!(t.send(message), "");
    }
}

#[test]
fn fields_survive_a_crash() {
    let mut t = Test::new("default-value=ab");
    t.event("textinput", "text=\"c d\"");
    let out = t.event("keydown", "key=ArrowLeft mod-shift");
    let line = out.lines().find(|l| l.contains("+state"));
    let state = line.expect("nothing saved").trim().to_owned();
    has(&state, "app_-f-state for=app:f text=\"abc d\"");

    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send(&state);
    let out = t.send("?expand 0 app:f kind=text-field default-value=ab");
    // Whoever was there gets the focus again, and only then is there a caret.
    has(&out, "autofocus=c:s");
    has(&out, "content=abc\u{a0}d ");
    has_not(&out, "-caret");
    t.event("focus", "");
    t.event("textinput", "text=x");
    assert_eq!(t.text(), "abc x");

    // Nobody is there any more.
    has(&t.event("blur", ""), "~autofocus");
    has(&t.send("-text-field app:f"), "-state app_-f-state");
}

#[test]
fn values_that_the_app_has_set_since_the_crash_win() {
    let state = "+state app_-f-state for=app:f text=typed committed=\"\" value=old";
    for (value, text) in [("old", "typed"), ("new", "new")] {
        let output = Output::default();
        let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
        t.send(state);
        t.send(&format!("?expand 0 app:f kind=text-field value={value}"));
        assert_eq!(t.text(), text);
    }
}

#[test]
fn passwords_are_not_saved() {
    let mut t = Test::new("purpose=password");
    has_not(&t.event("textinput", "text=secret"), "+state");
}

#[test]
fn the_middle_button_pastes_what_was_selected() {
    let hit = "!pointerdown 0 app_-f-root seat=c:s x=1 y=1 button=1";
    let mut t = Test::new("default-value=ab");
    let out = t.event("keydown", "key=a mod-ctrl");
    has(
        &out,
        "+clipboard copy1 seat=c:s types=\"text/plain;charset=utf-8\" primary",
    );
    has_not(&t.event("keydown", "key=a mod-ctrl"), "clipboard");
    has(&t.send("?paste 0 text:copy1 type=text/plain"), "text=ab");
    // It is something else than what was copied.
    t.event("keydown", "key=x mod-ctrl");
    has(&t.event("keydown", "key=v mod-ctrl"), "value=ab");
    has(&t.send(hit), "?text-hit 0");
    has_not(&t.send(".text-hit 0 error=not-found"), "value");

    let out = t.send("+clipboard x:p seat=c:s types=text/plain primary");
    has(&out, "-clipboard copy1");
    t.0.paste_selection("app:f", "c:s").unwrap();
    has(&t.send(""), "?paste 1 x:p");
    has(&t.send(".paste 1 text=c"), "value=abc");

    t.0.has_primary = false;
    has(&t.send(hit), "handled=false");
    has_not(&t.event("keydown", "key=a mod-ctrl"), "clipboard");

    let mut t = Test::new("default-value=ab purpose=password");
    has_not(&t.event("keydown", "key=a mod-ctrl"), "clipboard");
}

#[test]
fn the_clipboard_is_shared() {
    let mut t = Test::new("default-value=one");
    t.event("keydown", "key=a mod-ctrl");
    let types = "types=\"text/plain;charset=utf-8\"";
    has(
        &t.event("keydown", "key=c mod-ctrl"),
        &format!("+clipboard copy2 seat=c:s {types}"),
    );
    has(
        &t.send("?paste 7 text:copy2 type=text/plain"),
        ".paste 7 text=one",
    );
    // Someone else copies something. What was selected last isn't the same.
    has_not(
        &t.send(&format!("+clipboard x:a seat=c:s {types} primary")),
        "-clipboard copy2",
    );
    has(
        &t.send(&format!("+clipboard x:c seat=c:s {types}")),
        "-clipboard copy2",
    );
    let out = t.event("keydown", "key=v mod-ctrl");
    has(
        &out,
        "?paste 0 x:c type=\"text/plain;charset=utf-8,text/plain\"",
    );
    has(&t.send(".paste 0 text=two"), "value=two");
    has(&t.event("keydown", "key=x mod-ctrl"), "handled=true");
    t.send("-clipboard x:c");
    t.event("keydown", "key=v mod-ctrl");
    assert_eq!(t.text(), "two");
}

#[test]
fn text_can_be_dropped() {
    let mut t = Test::new("default-value=ab");
    let over = |types: &str, actions: &str| {
        format!("!dragover 0 app_-f-root seat=c:s drag=x:d types=\"{types}\" actions=\"{actions}\"")
    };
    let out = t.send(&over("text/html,text/plain", "move,copy"));
    has(&out, "!ack dragover 0 handled=true action=copy");
    has(&t.send(&over("image/png", "copy")), "handled=false");
    has(&t.send(&over("text/plain", "move")), "handled=false");

    let drop = "!drop 0 app_-f-root seat=c:s drag=x:d action=copy client-x=5 client-y=6";
    let out = t.send(drop);
    has(&out, "?text-hit 0 app_-f-line client-x=5");
    has(&out, ".focus app_-f-root seat=c:s");
    // There is no character, so it goes to the end.
    has(&t.send(".text-hit 0 error=not-found"), "?paste 1 x:d");
    let out = t.send(".paste 1 type=text/plain text=c");
    has(&out, "value=abc");
    has(&out, ".dropped x:d action=copy");
    t.send(drop);
    t.send(".text-hit 2 error=not-found");
    let out = t.send(".paste 3 error=failed");
    has(&out, ".dropped x:d");
    has_not(&out, "action");
}
