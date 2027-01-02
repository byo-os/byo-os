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
        Self::of("text-field", props)
    }
    fn of(kind: &str, props: &str) -> Self {
        let output = Output::default();
        let mut test = Self(Daemon::new(output.clone(), "text".into()), output);
        test.send(&format!("?expand 0 app:f kind={kind} {props}"));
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

/// Returns what was sent after the last character.
fn type_in(t: &mut Test, text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        out = t.event("textinput", &format!("text=\"{c}\""));
    }
    out
}

/// The region counts for the whole process, so tests that change it run again in one of their own. Returns whether this is that one.
fn is_alone(name: &str) -> bool {
    if std::env::var_os("TEXT_TEST_ALONE").is_some() {
        return true;
    }
    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    let test = test.args(["--exact", &format!("tests::{name}")]);
    let output = test.env("TEXT_TEST_ALONE", "1").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    false
}

#[test]
fn masks() {
    let mut t = Test::new("format=br.cpf");
    let out = type_in(&mut t, "3905x");
    assert_eq!(t.text(), "390.5");
    has_not(&out, "!input");
    let out = type_in(&mut t, "3344706");
    has(
        &out,
        "!input 10 app:f value=390.533.447-06 seat=c:s plain=39053344706 format=br.cpf problem=wrong",
    );
    // Undoing goes back to what one has seen.
    t.event("keydown", "key=z mod-ctrl");
    assert_eq!(t.text(), "");
    t.event("keydown", "key=z mod-ctrl mod-shift");
    assert_eq!(t.text(), "390.533.447-06");
    // It only looks wrong once someone is done.
    let out = t.event("blur", "");
    has(&out, "skin-field-wrong");
    has(&out, "aria-invalid=true");
    has(
        &out,
        "!change 0 app:f value=390.533.447-06 seat=c:s plain=39053344706 format=br.cpf problem=wrong",
    );
    let out = t.send("+appearance a:b differentiate-without-color");
    has(&out, "+view app_-f-wrong");
    has(&t.event("focus", ""), "-view app_-f-wrong");
    t.event("keydown", "key=Backspace");
    let out = type_in(&mut t, "5");
    has(&out, "value=390.533.447-05");
    has_not(&out, "problem");
    has_not(&t.event("blur", ""), "skin-field-wrong");
}

#[test]
fn values_of_masks() {
    let mut t = Test::new("format=mac value=00005e005301");
    assert_eq!(t.text(), "00:00:5e:00:53:01");
    // The app has the other form.
    t.event("keydown", "key=Backspace");
    t.send("?expand 1 app:f kind=text-field format=mac value=00005e00530");
    assert_eq!(t.text(), "00:00:5e:00:53:0");
    t.send("?expand 2 app:f kind=text-field format=mac value=ffffffffffff");
    assert_eq!(t.text(), "ff:ff:ff:ff:ff:ff");
    let out = Test::new("mask=\"AA-00\"").send("?expand 1 app:f kind=text-field mask=\"AA-00\"");
    has(&out, "content=AA-00");
    // Without any that we know, it is an ordinary one.
    let mut t = Test::new("format=nothing");
    type_in(&mut t, "abc");
    assert_eq!(t.text(), "abc");
}

#[test]
fn of_the_country() {
    if !is_alone("of_the_country") {
        return;
    }
    let mut t = Test::new("format=phone");
    t.send("+region settings:region country=BR language=pt-BR currency=BRL");
    let out = type_in(&mut t, "11961234567");
    has(&out, "value=\"(11) 96123-4567\"");
    has(&out, "plain=\"+5511961234567\" format=br.phone");
    has(
        &t.send("?text-context 0 app_-f-root seat=c:s"),
        "spelling=off",
    );
}

#[test]
fn numbers() {
    let mut t = Test::new("format=number value=1234.5 min=0 max=2000");
    assert_eq!(t.text(), "1,234.5");
    let out = t.event("keydown", "key=ArrowUp");
    has(
        &out,
        "!input 0 app:f value=1235.5 seat=c:s text=\"1,235.5\"",
    );
    // The app sets what it was told.
    t.send("?expand 1 app:f kind=text-field format=number value=1235.5 min=0 max=2000");
    assert_eq!(t.text(), "1,235.5");
    let out = t.event("keydown", "key=ArrowUp mod-shift");
    has(&out, "value=1245.5");
    has(&type_in(&mut t, "00"), "value=1245.5");
    t.event("keydown", "key=a mod-ctrl");
    let out = type_in(&mut t, "3000");
    has(&out, "value=3000 seat=c:s text=\"3,000\" problem=too-large");
}

#[test]
fn money() {
    if !is_alone("money") {
        return;
    }
    let mut t = Test::new("format=accounting currency=USD value=-1234.5");
    assert_eq!(t.text(), "(1,234.50)");
    let out =
        t.send("?expand 1 app:f kind=text-field format=accounting currency=USD value=-1234.5");
    has(&out, "+text app_-f-before content=$");
    has(&out, "ms-auto");
    t.event("keydown", "key=a mod-ctrl");
    t.event("keydown", "key=Backspace");
    assert_eq!(t.text(), "");
    type_in(&mut t, "5");
    let out = t.event("keydown", "key=Enter");
    has(&out, "!change 0 app:f value=5 seat=c:s text=5.00 entered");
    // The same number, as it is written elsewhere
    let out = t.send("+region settings:region country=DE language=de currency=EUR");
    has(&out, "content=\"5,00\"");
    has(&out, "+text app_-f-after content=$");
    assert_eq!(t.text(), "5,00");
}

#[test]
fn combo_box() {
    let options = "options=\"de=Germany\nfr=France\nfi=Finland\"";
    let mut t = Test::of("combo-box", &format!("{options} value=de"));
    assert_eq!(t.text(), "Germany");
    let out = t.send("!pointerdown 0 app_-f-open button=0 seat=c:s");
    has(
        &out,
        "+popup app_-f-list at=app_-f-root match-width choice passive seat=c:s current=app_-f-o0 {",
    );
    has(&out, "+menu-item app_-f-o0 label=Germany checked");
    has(&out, "aria-expanded=true");
    t.event("keydown", "key=a mod-ctrl");
    let out = type_in(&mut t, "f");
    has(&out, "@popup app_-f-list ~current {");
    has(&out, "+menu-item app_-f-o0 label=France");
    has(&out, "-menu-item app_-f-o2");
    has(&out, "value=f");
    has(&t.event("keydown", "key=ArrowDown"), "current=app_-f-o0");
    let out = t.event("keydown", "key=Enter");
    has(&out, "-popup app_-f-list");
    has(&out, "value=fr seat=c:s text=France");
    has(&out, "!ack keydown 0 handled=true");
    // Something else is fine, too.
    t.event("keydown", "key=a mod-ctrl");
    type_in(&mut t, "Italy");
    has(&t.event("blur", ""), "!change 1 app:f value=Italy seat=c:s");
}

#[test]
fn only_what_is_in_the_list() {
    let options = "options=\"de=Germany\nfr=France\" strict default-value=de";
    let mut t = Test::of("combo-box", options);
    t.event("keydown", "key=a mod-ctrl");
    type_in(&mut t, "Italy");
    t.event("blur", "");
    assert_eq!(t.text(), "Germany");
    t.event("focus", "");
    t.event("keydown", "key=a mod-ctrl");
    type_in(&mut t, "france");
    has(&t.event("blur", ""), "value=fr");
    assert_eq!(t.text(), "France");
    t.event("focus", "");
    type_in(&mut t, " ");
    t.event("keydown", "key=Escape");
    t.send("!pointerdown 0 app_-f-open button=0 seat=c:s");
    let out = t.send("!activate 0 app_-f-o0 seat=c:s");
    has(&out, "text=Germany");
    has(&out, "!ack activate 0 handled=true");
}

#[test]
fn tokens() {
    let people = "options=\"ana@b.c=Ana Silva\nben@b.c=Ben\" format=email";
    let mut t = Test::of(
        "token-field",
        &format!("{people} default-values=\"old@b.c\""),
    );
    let out = type_in(&mut t, "an");
    has(&out, "+menu-item app_-f-o0 label=\"Ana Silva\"");
    has(&out, "current=app_-f-o0");
    let out = t.event("keydown", "key=Enter");
    has(&out, "content=\"Ana Silva\"");
    has(
        &out,
        "!change 0 app:f values=\"old@b.c\\nana@b.c=Ana Silva\" seat=c:s",
    );
    assert_eq!(t.text(), "");
    let out = type_in(&mut t, "nobody,");
    has(&out, "skin-token-wrong");
    has(&out, "wrong=1");
    // The first one only selects it.
    let out = t.event("keydown", "key=Backspace");
    has(&out, "skin-token-selected");
    has_not(&out, "!change");
    has(&t.event("keydown", "key=Backspace"), "!change 2");
    t.event("keydown", "key=ArrowLeft");
    let out = t.event("keydown", "key=c mod-ctrl");
    has(&out, "+clipboard");
    let out = type_in(&mut t, "x");
    has(&out, "!change 3 app:f values=old@b.c seat=c:s");
    assert_eq!(t.text(), "x");
}

#[test]
fn several_tokens_at_once() {
    let mut t = Test::of("token-field", "values=\"a\nb\"");
    let out = t.event("textinput", "text=\"c\nd; c\\n\"");
    has(&out, "values=\"a\\nb\\nc\\nd\"");
    // What the app says counts, unless it only says what it was told.
    t.send("?expand 1 app:f kind=token-field values=\"a\nb\nc\nd\"");
    let out = t.send("?expand 2 app:f kind=token-field values=\"a\"");
    has(&out, "content=a");
    has_not(&out, "content=b");
    // What was typed becomes one when someone goes on to the next field.
    type_in(&mut t, "e");
    has(&t.event("blur", ""), "values=\"a\\ne\"");
    let out = t.send("!pointerdown 0 app_-f-x1 button=0 seat=c:s");
    has(&out, "values=");
}

#[test]
fn choices_come_back_after_a_crash() {
    let mut t = Test::of("token-field", "values=a");
    let out = type_in(&mut t, "b,");
    has(&out, "values=\"a\\nb\"");
    let state = out[out.rfind("state app_-f-state").unwrap()..].to_owned();
    assert!(state.contains("said-values") || out.contains("values"));
    let output = Output::default();
    let mut new = Test(Daemon::new(output.clone(), "text".into()), output);
    new.send(
        "+state app_-f-state for=app:f text=c committed=\"\" seats=\"\" kind=token-field values=\"a\nb\" said-values=a",
    );
    let out = new.send("?expand 0 app:f kind=token-field values=a");
    has(&out, "content=b");
    has(&out, "content=c");
}

#[test]
fn masks_in_a_browser() {
    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send("+native-widgets c:w types=text-edit");
    let out = t.send("?expand 0 app:f kind=text-field format=number");
    has(&out, "purpose=number");
    t.send("!focus 0 app_-f-edit seat=c:s");
    t.send("!input 0 app_-f-edit value=123 seat=c:s");
    let out = t.send("!input 1 app_-f-edit value=1234 seat=c:s");
    has(&out, "value=\"1,234\" revision=1");
    has(&out, ".select app_-f-edit from=5 to=5");
    has(&out, "!input 1 app:f value=1234");
    let out = t.send("!keydown 0 app_-f-edit key=ArrowUp seat=c:s");
    has(&out, "value=1235");
}

#[test]
fn tokens_in_a_browser() {
    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send("+native-widgets c:w types=text-edit");
    let out = t.send("?expand 0 app:f kind=token-field values=a");
    has(&out, "keys-at-start=\"Backspace,ArrowLeft\"");
    t.send("!focus 0 app_-f-edit seat=c:s");
    let out = t.send("!input 0 app_-f-edit value=\"b,c\" seat=c:s");
    has(&out, "values=\"a\\nb\"");
    has(&out, "value=c revision=1");
    t.send("!input 1 app_-f-edit value=\"\" seat=c:s");
    let out = t.send("!keydown 0 app_-f-edit key=Backspace seat=c:s");
    has(&out, "skin-token-selected");
    has(&out, "!ack keydown 0 handled=true");
    let out = t.send("!keydown 1 app_-f-edit key=Backspace seat=c:s");
    has(&out, "!change 1 app:f values=a");
}

#[test]
fn places_that_the_app_says() {
    let mut t = Test::new("default-value=\"é one one\" multiline events=\"input,selection\"");
    let out = t.send(".select app:f from=2 to=5 seat=c:s");
    // It was already told where the caret was when the focus came.
    has(&out, "!selection 1 app:f from=2 to=5 caret=5 seat=c:s");
    has(&out, "marks=\"2-5 bg-selected");
    let out = t.send(".select app:f from=2 to=5 seat=c:s");
    has_not(&out, "!selection");
    let out = t.send(".mark app:f ranges=\"2-5, 6-9\"");
    has(
        &out,
        "2-5 bg-warning/40 rounded-sm, 6-9 bg-warning/40 rounded-sm",
    );
    let out = t.send(".replace app:f ranges=\"2-5, 6-9\" text=two seat=c:s");
    has(&out, "!input 0 app:f value=\"é two two\"");
    t.event("keydown", "key=z mod-ctrl");
    assert_eq!(t.text(), "é one one");
}

#[test]
fn standard_edit_menu() {
    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send("?expand 0 app:f kind=text-field default-value=\"one two\"");
    let out = t.event("focus", "");
    has(
        &out,
        "+app-actions actions0 for=app:f names=select-all \
         disabled=\"undo redo cut copy paste paste-plain delete\" seat=c:s",
    );
    let choose = "!activate-action 0 text:actions0 seat=c:s name";
    let out = t.send(&format!("{choose}=select-all"));
    has(&out, "names=\"cut copy delete select-all\"");
    has(&out, "!ack activate-action 0 handled=true");
    let out = t.send(&format!("{choose}=cut"));
    assert_eq!(t.text(), "");
    has(&out, "names=\"undo paste paste-plain\"");
    t.send(&format!("{choose}=undo"));
    assert_eq!(t.text(), "one two");
    t.event("keydown", "key=End");
    t.send(&format!("{choose}=paste"));
    assert_eq!(t.text(), "one twoone two");
    // It is only changed if it says something else.
    has_not(&t.event("textinput", "text=a"), "app-actions");
    // Someone else can't do something for whoever has the focus.
    let out = t.send("!activate-action 1 text:actions0 seat=c:other name=select-all");
    has(&out, "!ack activate-action 1 handled=false");
    has(&t.event("blur", ""), "-app-actions actions0");

    t.send("?expand 1 app:f kind=text-field read-only value=x");
    let out = t.event("focus", "over");
    has(&out, "names=select-all");
    has(&out, "seat=c:s over");
    has(&t.send("-text-field app:f"), "-app-actions actions1");
    // Nobody gets passwords.
    t.send("?expand 2 app:p kind=text-field purpose=password default-value=x");
    let out = t.send("!focus 1 app_-p-root seat=c:s .select app:p seat=c:s");
    has(&out, "disabled=\"undo redo cut copy\"");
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
    let out = t.send(".text-hit 1 target=text:app_-f-t0 index=3");
    has(&out, "marks=\"1-3 bg-");
    t.event("pointerup", "button=0");
    has_not(&t.event("pointermove", "client-x=30"), "?text-hit");
    t.event("textinput", "text=X");
    assert_eq!(t.text(), "oX two");
    t.event("dblclick", "client-x=50");
    t.send(".text-hit 2 target=text:app_-f-t0 index=5");
    // Once more, for all of it
    t.event("pointerdown", "button=0 client-x=50");
    t.send(".text-hit 3 target=text:app_-f-t0 index=5");
    t.event("keydown", "key=Backspace");
    assert_eq!(t.text(), "");
    t.event("textinput", "text=\"a b\"");
    t.event("dblclick", "client-x=50");
    t.send(".text-hit 4 target=text:app_-f-t0 index=2");
    t.event("keydown", "key=Backspace");
    assert_eq!(t.text(), "a ");
}

#[test]
fn fingers_from_the_edge_of_a_phone_go_back() {
    let mut t = Test::new("default-value=\"one two\"");
    let from_edge = "button=0 client-x=6 client-y=5";
    has(&t.event("pointerdown", from_edge), "capture=true");
    t.event("pointerup", "button=0");
    t.send("?expand 1 app:f kind=text-field default-value=\"one two\" device=phone");
    let out = t.event("pointerdown", from_edge);
    has_not(&out, "capture");
    has_not(&out, "?text-hit");
    has_not(&t.event("pointermove", "client-x=80"), "?text-hit");
    t.event("pointerup", "button=0");
    // A tap there is still one.
    t.event("pointerdown", from_edge);
    has(&t.event("click", from_edge), "?text-hit");
    has(
        &t.event("pointerdown", "button=0 client-x=30"),
        "capture=true",
    );
    t.event("pointerup", "button=0");
    // Another field can be on a monitor at the same time.
    t.send("?expand 2 app:g kind=text-field default-value=one");
    let out = t.send(&format!("!pointerdown 0 app_-g-root seat=c:s {from_edge}"));
    has(&out, "capture=true");
}

#[test]
fn fields_in_toolbars_wait_for_a_click() {
    let mut t = Test::new("default-value=\"one two\" variant=bubble");
    let out = t.send("?expand 1 app:f kind=text-field default-value=\"one two\" variant=bubble");
    has(&out, "focusable=tab");
    // It has the focus, so one can select something.
    has(&t.event("pointerdown", "button=0"), "capture=true");
    t.event("pointerup", "button=0");
    has(&t.event("click", "button=0"), "handled=false");
    t.event("blur", "");

    // Without it, one can drag the window there.
    let out = t.event("pointerdown", "button=0 client-x=10 client-y=5");
    has(&out, "handled=false");
    has_not(&out, "?text-hit");
    has(&t.event("pointermove", "client-x=13"), "handled=false");
    has(&t.event("pointerup", "client-x=13"), "handled=false");
    let out = t.event("click", "button=0 client-x=11 client-y=5");
    has(&out, "?text-hit 1");
    has(&out, ".focus app_-f-root seat=c:s");

    // It was dragged, so that wasn't for the field.
    t.event("pointerdown", "button=0 client-x=10 client-y=5");
    let out = t.event("click", "button=0 client-x=16 client-y=5");
    has(&out, "handled=true");
    has_not(&out, ".focus");
    // The app has selected something already.
    t.event("pointerdown", "button=0 client-x=10 client-y=5");
    t.send(".select app:f by=all seat=c:s");
    let out = t.event("click", "button=0 client-x=10 client-y=5");
    has(&out, ".focus");
    has_not(&out, "?text-hit");
    // The menu needs the focus, too.
    let out = t.event("pointerdown", "button=2");
    has(&out, "?text-hit 2");
    has(&out, ".focus");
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
    has(&out, "+text app_-f-t0 content=axyzb");
    has(&out, "1-2 border-b border-fg-muted");
    has(&out, "2-4 border-b-2 border-accent");
    has_not(&out, "border-amber-400");
    has(&out, "2 bg-fg\"");
    has(&out, ".reveal app_-f-t0 index=2");
    assert_eq!(t.text(), "ab");
    let out = t.event("textinput", "text=Q delete-before=1");
    has(&out, "value=Qb");
    has(&out, "content=Qb");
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
    has(&out, "caret=text:app_-f-t0 caret-index=4");
    has_not(&out, "multiline");
    // Only what is next to the caret
    let mut t = Test::new("default-value=\"one twö\" multiline enter=send");
    t.event("keydown", "key=ArrowLeft");
    let out = t.send(&format!("?text-context 8 {ROOT} seat=c:s around=2"));
    has(&out, ".text-context 8 before=tw selected=\"\" after=ö");
    has(&out, "caret-index=6 multiline enter=send");
    // Passwords stay secret.
    let mut t = Test::new("default-value=hunter2 purpose=password");
    let out = t.send(&format!("?text-context 7 {ROOT} seat=c:s"));
    has(&out, "before=\"\"");
    let out = t.event("textinput", "text=3");
    has(&out, "content=••••••••");
}

#[test]
fn some_can_only_be_read() {
    let mut t = Test::new("default-value=abc read-only events=\"input,change\"");
    for (kind, props) in [
        ("textinput", "text=d"),
        ("keydown", "key=Backspace"),
        ("composition", "text=e"),
    ] {
        let out = t.event(kind, props);
        assert!(!out.contains("!input"), "{out}");
        assert!(
            !out.contains("content=ab") || out.contains("content=abc"),
            "{out}"
        );
    }
    let out = t.send(".select app:f from=0 to=2 seat=c:s");
    has(&out, "marks=\"0-2 bg-selected");
}

#[test]
fn everyone_has_a_caret() {
    let mut t = Test::new("default-value=abc");
    t.send(&format!("!focus 1 {ROOT} seat=d:s"));
    t.send(&format!("!keydown 0 {ROOT} key=Home seat=d:s"));
    let out = t.event("textinput", "text=d");
    has(&out, "marks=\"4 bg-fg, 0 bg-pink-400\"");
    let out = t.send(&format!("!blur 0 {ROOT} seat=d:s"));
    has(&out, "marks=\"4 bg-fg\"");
    has(&out, "skin-field skin-field-focus");
    has_not(&t.event("blur", ""), "skin-field-focus");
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
        ".delete app:f by=oops",
        ".delete app:other",
    ] {
        assert_eq!(t.send(message), "");
    }
}

#[test]
fn fields_survive_a_crash() {
    let mut t = Test::new("default-value=ab");
    let line = |out: &str| {
        let line = out.lines().find(|l| l.contains("@state app_-f-state "));
        let line = line.expect("nothing saved").trim();
        line.split_once("-state ").unwrap().1.to_owned()
    };
    // Only what is different is sent.
    let text = line(&t.event("textinput", "text=\"c d\""));
    has_not(&text, "committed");
    let text = text.split(" seats=").next().unwrap().to_owned();
    let seats = line(&t.event("keydown", "key=ArrowLeft mod-shift"));
    has_not(&seats, "text=");
    let state = format!("+state app_-f-state for=app:f {text} committed=ab {seats}");
    has(&state, "app_-f-state for=app:f text=\"abc d\"");

    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send(&state);
    let out = t.send("?expand 0 app:f kind=text-field default-value=ab");
    // Whoever was there gets the focus again, and only then is there a caret.
    has(&out, "autofocus=c:s");
    has(&out, "content=abc\u{a0}d ");
    has_not(&out, "marks");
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
        ".paste 7 type=\"text/plain;charset=utf-8\" text=one",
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

const LINES: &str = "multiline default-value=\"one\\ntwo\\nthree\"";

#[test]
fn several_lines_have_scroll_bars() {
    let mut t = Test::new("");
    let out = t.send(&format!("?expand 1 app:g kind=text-field {LINES}"));
    has(
        &out,
        "+scroll-view app_-g-scroll class=\"flex-1 min-block-0 inline-full\"",
    );
    has(&out, "+view app_-g-line");
    let out = t.send(&format!(
        "?expand 2 app:h kind=text-field grow wrap=off {LINES}"
    ));
    has(
        &out,
        "+scroll-view app_-h-scroll class=\"shrink min-block-0 inline-full\"",
    );
    has(&out, "direction=both");
    has_not(&t.send("?expand 3 app:i kind=text-field"), "scroll-view");
}

#[test]
fn a_page_is_what_one_sees() {
    let mut t = Test::new(LINES);
    t.event("keydown", "key=Home mod-ctrl");
    let out = t.event("keydown", "key=PageDown");
    has(&out, "?text-move 0 app_-f-root");
    has(&out, "by=page to=forward");
}

#[test]
fn paragraphs_keep_their_ids() {
    let mut t = Test::new(LINES);
    t.event("keydown", "key=Home mod-ctrl");
    let out = t.event("keydown", "key=End");
    // The end of a line depends on where it wraps.
    has(
        &out,
        "?text-move 0 app_-f-line text=text:app_-f-t0 index=0 by=edge to=forward",
    );
    has_not(&out, "!ack");
    let out = t.send(".text-move 0 target=text:app_-f-t0 index=3");
    has(&out, "marks=\"3 bg-fg\"");
    has(&out, "!ack keydown 0 handled=true");
    let out = t.event("keydown", "key=Enter");
    assert_eq!(t.text(), "one\n\ntwo\nthree");
    has(&out, "+text app_-f-t3 content=\" \"");
    has_not(&out, "content=two");
    has_not(&out, "-text");
    let out = t.event("keydown", "key=Delete");
    assert_eq!(t.text(), "one\ntwo\nthree");
    assert_eq!(out.matches("-text app").count(), 1);
}

#[test]
fn up_and_down() {
    let mut t = Test::new(LINES);
    let out = t.event("keydown", "key=ArrowUp");
    has(&out, "text=text:app_-f-t2 index=5 by=line to=backward");
    t.send(".text-move 0 target=text:app_-f-t1 index=3 x=40");
    // It wants to be where it was.
    let out = t.event("keydown", "key=ArrowUp mod-shift");
    has(&out, "text=text:app_-f-t1 index=3 by=line to=backward x=40");
    t.send(".text-move 1 target=text:app_-f-t0 index=3 x=40");
    t.event("textinput", "text=\"!\"");
    assert_eq!(t.text(), "one!\nthree");
    // Up from the first line, one gets to the start.
    t.event("keydown", "key=ArrowUp");
    t.send(".text-move 2 target=text:app_-f-t0 index=4 end");
    t.event("textinput", "text=x");
    assert_eq!(t.text(), "xone!\nthree");
    // With one line, they are for the app.
    let mut t = Test::new("");
    has(&t.event("keydown", "key=ArrowUp"), "handled=false");
}

#[test]
fn enter_can_submit() {
    let mut t = Test::new("multiline submit");
    t.event("textinput", "text=a");
    let out = t.event("keydown", "key=Enter");
    has(&out, "!change 0 app:f value=a seat=c:s entered");
    t.event("keydown", "key=Enter mod-shift");
    assert_eq!(t.text(), "a\n");
}

#[test]
fn emacs_keys() {
    let mut t = Test::new("multiline default-value=\"one two\\nthree\"");
    t.send("+key-bindings settings:keys style=pc text-editing=emacs");
    t.event("keydown", "key=< mod-alt mod-shift");
    // Killing goes on where it was, and takes the line break along.
    t.event("keydown", "key=d mod-alt");
    t.event("keydown", "key=k mod-ctrl");
    t.event("keydown", "key=k mod-ctrl");
    assert_eq!(t.text(), "three");
    t.event("keydown", "key=e mod-ctrl");
    t.event("keydown", "key=Backspace mod-alt");
    t.event("keydown", "key=y mod-ctrl");
    assert_eq!(t.text(), "three");
    t.event("keydown", "key=y mod-alt");
    assert_eq!(t.text(), "one two\n");
    // Select from a mark on, and take that.
    t.event("keydown", "key=\" \" mod-ctrl");
    t.event("keydown", "key=b mod-alt");
    t.event("keydown", "key=w mod-ctrl");
    assert_eq!(t.text(), "one ");
}

#[test]
fn a_mac_has_some_of_them() {
    let mut t = Test::new("default-value=\"one two\"");
    t.send("+key-bindings settings:keys style=mac");
    t.event("keydown", "key=a mod-ctrl");
    t.event("keydown", "key=k mod-ctrl");
    assert_eq!(t.text(), "");
    t.event("keydown", "key=y mod-ctrl");
    assert_eq!(t.text(), "one two");
}

#[test]
fn vim_in_one_line() {
    let mut t = Test::new("value='one two'");
    let out = t.send("+key-bindings settings:keys style=mac text-editing=vim");
    has_not(&out, "content=Insert");
    let key = |t: &mut Test, key: &str| t.event("keydown", &format!("key={key} text={key}"));
    // One can type at once.
    has(&key(&mut t, "x"), "handled=false");
    t.event("textinput", "text=x");
    assert_eq!(t.text(), "one twox");
    has(&t.event("keydown", "key=Escape"), "handled=true");
    key(&mut t, "0");
    key(&mut t, "d");
    key(&mut t, "w");
    assert_eq!(t.text(), "twox");
    // There is no other line.
    for keys in ["o", "O", "/", "y", "y", "p", "J"] {
        let keys = if keys == "/" { "\"/\"" } else { keys };
        key(&mut t, keys);
    }
    assert!(!t.text().contains('\n'), "{:?}", t.text());
    // The lists below search fields get these, and Escape is as usual now.
    has(&t.event("keydown", "key=ArrowDown"), "handled=false");
    has(&t.event("keydown", "key=Escape"), "handled=false");
    // Someone else, or the same one later, starts to type again.
    t.send(&format!("!blur 0 {ROOT} seat=c:s !focus 1 {ROOT} seat=c:s"));
    has(&key(&mut t, "d"), "handled=false");
}

#[test]
fn vim_keys() {
    let mut t = Test::new(LINES);
    let out = t.send("+key-bindings settings:keys style=mac text-editing=vim");
    has(&out, "content=Normal");
    let key = |t: &mut Test, key: &str| t.event("keydown", &format!("key={key} text={key}"));
    key(&mut t, "g");
    has(&key(&mut t, "g"), "marks=\"0-1 bg-fg/50 rounded-sm\"");
    // Letters aren't typed.
    has(&key(&mut t, "d"), "handled=true");
    key(&mut t, "d");
    assert_eq!(t.text(), "two\nthree");
    has(&key(&mut t, "A"), "content=Insert");
    has(&key(&mut t, "x"), "handled=false");
    t.event("textinput", "text=x");
    // Escape again right after that closes nothing. After something else, it is for others.
    has(&t.event("keydown", "key=Escape"), "handled=true");
    has(&t.event("keydown", "key=Escape"), "handled=true");
    key(&mut t, "j");
    has(&t.event("keydown", "key=Escape"), "handled=false");
    key(&mut t, "\".\"");
    assert_eq!(t.text(), "twox\nthreex");
    // What was yanked can be pasted elsewhere, and the other way around.
    key(&mut t, "y");
    has(&key(&mut t, "y"), "+clipboard copy1");
    has(
        &t.send("?paste 0 text:copy1 type=text/plain"),
        "text=\"threex\\n\"",
    );
    t.send("+clipboard x:c seat=c:s types=text/plain");
    has(&key(&mut t, "p"), "?paste 0 x:c");
    t.send(".paste 0 text=\"!\"");
    assert_eq!(t.text(), "twox\nthreex!");
    // ⌘Z is what it is everywhere.
    t.event("keydown", "key=z mod-meta");
    assert_eq!(t.text(), "twox\nthreex");
    has(&t.event("blur", ""), "-view app_-f-status");
    // One line is too small for that.
    let mut t = Test::new("");
    t.send("+key-bindings settings:keys text-editing=vim");
    has(&t.event("keydown", "key=d"), "handled=false");
}

const TOOLS: &str =
    "+writing-tools assistant:writing available provider=Ollama languages=\"German\\nFrench\"";

/// Open the menu with the keyboard, and choose something in it.
fn choose(t: &mut Test, name: &str) -> String {
    t.event("keydown", "key=ContextMenu");
    let out = t.send(&format!("!activate 0 app_-f-menu-{name} seat=c:s"));
    t.send("!close 0 app_-f-menu reason=done");
    out
}

#[test]
fn writing_tools() {
    let mut t = Test::new("default-value=\"one two\" multiline");
    // Nobody has chosen who does it.
    has_not(&t.event("keydown", "key=ContextMenu"), "Writing Tools");
    t.send("!close 0 app_-f-menu reason=done");
    t.send(TOOLS);
    let out = t.event("keydown", "key=ContextMenu");
    has(
        &out,
        "+menu-item app_-f-menu-writing label=\"Writing Tools\" {",
    );
    has(&out, "+menu-item app_-f-menu-write-to1 label=French");
    t.send("!close 0 app_-f-menu reason=done");

    // Nothing is selected, so it is about everything.
    let out = choose(&mut t, "write-shorten");
    has(
        &out,
        "?write 0 assistant:writing action=shorten text=\"one two\" seat=c:s can-replace can-insert at=",
    );
    has(&out, " index=7");
    has_not(&t.send(".write 0 error=cancelled"), "!input");
    choose(&mut t, "write-to0");
    let out = t.send(".write 1 how=replace text=eins");
    has(&out, "!input 0 app:f value=eins seat=c:s");
    t.event("keydown", "key=z mod-ctrl");
    assert_eq!(t.text(), "one two");

    // Only what is selected
    t.send(".select app:f from=4 to=7 seat=c:s");
    has(
        &choose(&mut t, "write-to0"),
        "action=translate text=two seat=c:s language=German",
    );
    // It is somewhere else by now.
    t.send(".select app:f from=0 to=0 seat=c:s");
    t.event("textinput", "text=\"at \"");
    t.send(".write 2 how=replace text=zwei");
    assert_eq!(t.text(), "at one zwei");
    // Nobody asked for this.
    t.send(".write 2 how=replace text=drei");
    assert_eq!(t.text(), "at one zwei");

    t.send(".select app:f from=0 to=2 seat=c:s");
    let out = choose(&mut t, "write-in-app");
    has(&out, "apps:byo-translate text=at seat=c:s");
    has(&out, "?share ");
}

#[test]
fn writing_tools_dont_replace_something_else() {
    let mut t = Test::new("default-value=\"one two\" multiline");
    t.send(TOOLS);
    t.send(".select app:f from=4 to=7 seat=c:s");
    choose(&mut t, "write-rewrite");
    t.event("keydown", "key=Backspace");
    let out = t.send(".write 0 how=replace text=three");
    assert_eq!(t.text(), "one ");
    has(
        &out,
        "+alert writing-problem title=\"The text has changed\"",
    );
    let out = t.send("!press 0 writing-problem button=copy seat=c:s");
    has(&out, "-alert writing-problem");
    has(&out, "+clipboard copy");
    // It is only looked at for something that is gone.
    choose(&mut t, "write-summarize");
    let out = t.send("-text-field app:f");
    has(&out, ".stop assistant:writing seat=c:s");
}

#[test]
fn where_writing_tools_are() {
    let mut t = Test::new("default-value=secret purpose=password");
    t.send(TOOLS);
    has_not(&t.event("keydown", "key=ContextMenu"), "Writing Tools");
    has_not(&choose(&mut t, "write-rewrite"), "?write");

    let mut t = Test::new("value=\"only this\" read-only");
    t.send(TOOLS);
    let out = t.event("keydown", "key=ContextMenu");
    has(&out, "label=Summarize");
    has(&out, "label=German");
    has_not(&out, "label=Rewrite");
    t.send("!close 0 app_-f-menu reason=done");
    has_not(&choose(&mut t, "write-summarize"), "can-replace");

    // A word that is only selected because someone has clicked on it doesn't count.
    let mut t = Test::new("default-value=\"one two\"");
    t.send(TOOLS);
    t.event("pointerdown", "button=2 client-x=9 client-y=8");
    t.send(".text-hit 0 target=text:app_-f-t0 index=5");
    let out = t.send("!activate 0 app_-f-menu-write-rewrite seat=c:s");
    has(&out, "text=\"one two\"");
    has_not(&out, "can-insert");
}

#[test]
fn looking_up() {
    let mut t = Test::new("default-value=\"The dog, barks\"");
    // Nobody does that.
    has_not(&t.event("keydown", "key=ContextMenu"), "Look Up");
    t.send("!close 0 app_-f-menu reason=done");
    t.send("+dictionary dictionary:all version=1");
    t.send(".select app:f from=5 to=5 seat=c:s");
    let out = t.event("keydown", "key=ContextMenu");
    has(
        &out,
        "+menu-item app_-f-menu-look-up label=\"Look Up “dog”\"",
    );
    t.send("!close 0 app_-f-menu reason=done");
    has(
        &choose(&mut t, "look-up"),
        ".look-up dictionary:all text=dog seat=c:s at=text:app_-f-t0 index=4",
    );
    // More than one word, without what is around them
    t.send(".select app:f from=3 to=14 seat=c:s");
    has(&choose(&mut t, "look-up"), "text=\"dog, barks\"");
    t.send("-dictionary dictionary:all");
    has_not(&choose(&mut t, "look-up"), ".look-up");

    let mut t = Test::new("default-value=secret purpose=password");
    t.send("+dictionary dictionary:all");
    has_not(&t.event("keydown", "key=ContextMenu"), "Look Up");
}

#[test]
fn reading_aloud() {
    let mut t = Test::new("default-value=\"Ä one two\"");
    has_not(&t.event("keydown", "key=ContextMenu"), "Speak");
    t.send("!close 0 app_-f-menu reason=done");
    let out = t.send("+speech speech:main");
    has(&out, "names=\"select-all speak\"");
    has(&out, "stop-speaking\"");
    has(
        &t.event("keydown", "key=ContextMenu"),
        "label=\"Speak Text\"",
    );
    t.send("!close 0 app_-f-menu reason=done");
    t.send(".select app:f from=2 to=9 seat=c:s");
    has(
        &t.event("keydown", "key=ContextMenu"),
        "label=\"Speak Selection\"",
    );
    t.send("!close 0 app_-f-menu reason=done");
    has(
        &choose(&mut t, "speak"),
        ".speak speech:main text=\"one two\" for=text:app_-f-root seat=c:s",
    );
    let out = t.send("+speech speech:main speaking");
    has(&out, "names=\"cut copy delete select-all stop-speaking\"");
    let out = t.send(&format!("!speaking 0 {ROOT} from=4 to=7"));
    has(&out, "6-9 bg-accent/25 rounded-sm");
    has(&out, "!ack speaking 0 handled=true");
    has(
        &choose(&mut t, "stop-speaking"),
        ".stop speech:main seat=c:s",
    );
    has_not(&t.send(&format!("!spoken 0 {ROOT}")), "bg-accent/25");
    // The text has changed since then.
    choose(&mut t, "speak");
    t.event("textinput", "text=x");
    has_not(
        &t.send(&format!("!speaking 1 {ROOT} from=0 to=3")),
        "bg-accent/25",
    );
    // From the menu Edit
    let out = t.send("!activate-action 0 actions0 name=speak seat=c:s");
    has(&out, ".speak speech:main text=\"Ä x\"");
}

#[test]
fn dictating() {
    let mut t = Test::new("");
    has(&t.send("+dictation dictation:main"), "names=dictate");
    has(&choose(&mut t, "dictate"), ".start dictation:main seat=c:s");
    let out = t.send("-dictation dictation:main");
    has_not(&out, "dictate");

    for props in ["read-only value=a", "purpose=password", "disabled"] {
        let mut t = Test::new(props);
        t.send("+speech speech:main +dictation dictation:main");
        has_not(&t.event("keydown", "key=ContextMenu"), "Dictation");
    }
    let mut t = Test::new("default-value=secret purpose=password");
    t.send("+speech speech:main");
    has_not(&choose(&mut t, "speak"), ".speak");
}

#[test]
fn words_that_are_wrong() {
    let mut t = Test::new("default-value=\"wrod ok\"");
    t.0.spelling = Rc::new(Spelling::with("SET UTF-8\nTRY word\n", "2\nword\nok\n"));
    // Until someone was there, it is only shown.
    let out = t.send("?expand 1 app:f kind=text-field");
    has(&out, "marks=\"0-4 border-b-2 border-dotted border-danger, ");
    // It isn't wrong while it is being typed.
    has_not(&t.event("textinput", "text=\" od\""), "8-10 border-b-2");
    has(&t.event("textinput", "text=\" \""), "8-10 border-b-2");

    has(
        &t.event("pointerdown", "button=2 client-x=9 client-y=8"),
        "?text-hit 0",
    );
    let out = t.send(".text-hit 0 target=text:app_-f-t0 index=2");
    has(
        &out,
        "+popup app_-f-menu x=9 y=8 seat=c:s {\n+menu-item app_-f-menu-fix0 label=word",
    );
    has(&out, "0-4 bg-");
    let out = t.send("!activate 0 app_-f-menu-fix0 seat=c:s !close 0 app_-f-menu reason=done");
    has(&out, "!input 2 app:f value=\"word ok od \"");
    has(&out, "!ack activate 0 handled=true");
    has(&out, "-popup app_-f-menu");

    t.event("keydown", "key=End");
    t.event("keydown", "key=ArrowLeft mod-ctrl");
    has(
        &t.event("keydown", "key=ContextMenu"),
        "+popup app_-f-menu at=app_-f-t0",
    );
    let out = t.send("!activate 1 app_-f-menu-learn seat=c:s");
    has(&out, ".set learned value=od type=list");
    has_not(&out, "border-dotted");
    t.send("!change 0 learned value=\"\"");
    has(&t.event("keydown", "key=End"), "border-dotted");
    // Names, passwords and what isn't prose
    let out = t.send("?expand 2 app:f kind=text-field purpose=search");
    has_not(&out, "border-dotted");
    let mut t = Test::new("menu=none");
    has(&t.event("pointerdown", "button=2"), "handled=false");
}

#[test]
fn rich_text() {
    let mut t = Test::new(
        "multiline rich events=\"input, format\" value=\"Title\\none two\" spans=\"6-9 bold\" \
         paragraphs=\"0 heading-1\"",
    );
    let out = t.send("?expand 1 app:f kind=text-field multiline rich events=\"input, format\"");
    has(&out, "spans=\"0-3 font-bold\"");
    has(&out, "text-2xl font-bold");
    // ⌘B, and typing goes on like that.
    let out = t.event("keydown", "key=b mod-meta");
    has(&out, "!format 1 app:f paragraph=plain bold seat=c:s");
    has_not(&out, "!input");
    let out = t.event("textinput", "text=x");
    has(
        &out,
        "value=\"Title\\none twox\" seat=c:s spans=\"6-9 bold, 13-14 bold\"",
    );
    has(&out, "paragraphs=\"0 heading-1\"");
    // A list
    t.event("keydown", "key=Enter");
    t.event("textinput", "text=1.");
    let out = t.event("textinput", "text=\" \"");
    has(&out, "+text app_-f-m2-text content=1. class=\"select-none");
    has(&out, "paragraphs=\"0 heading-1, 2 number\"");
    t.event("textinput", "text=a");
    has(&t.event("keydown", "key=Enter"), "content=2.");
    has(&t.event("keydown", "key=Backspace"), "-view app_-f-m3");

    // Others get HTML, or text.
    t.send(".select app:f");
    has(
        &t.event("keydown", "key=c mod-meta"),
        "types=\"text/html,text/plain;charset=utf-8\"",
    );
    let out = t.send("?paste 0 text:copy2 type=text/html");
    has(&out, "type=text/html");
    has(&out, "<h1>Title</h1><p><b>one</b>");
    has(
        &t.send("?paste 0 text:copy2 type=text/plain"),
        "text=\"Title\\none",
    );
    let out = t.event("keydown", "key=v mod-meta mod-shift");
    has(&out, "spans=\"\" paragraphs=\"0 heading-1\"");
    t.send("+clipboard x:c seat=c:s types=\"text/html,text/plain\"");
    t.send(".select app:f");
    has(
        &t.event("keydown", "key=v mod-meta"),
        "type=\"text/html,text/plain;",
    );
    let out = t.send(".paste 0 type=text/html text=\"<i>a</i>b\"");
    has(&out, "value=ab seat=c:s spans=\"0-1 italic\"");
    t.send(".select app:f");
    let out = t.send(".format app:f link=https://byo.org");
    has(
        &out,
        "spans=\"0-1 italic link=https://byo.org, 1-2 link=https://byo.org\"",
    );
    // An ordinary field has none.
    let mut t = Test::new("default-value=a");
    has(&t.event("keydown", "key=b mod-meta"), "handled=false");
}

#[test]
fn search_fields_hang_down_from_toolbars() {
    let mut t = Test::new("purpose=search variant=bubble value=ab");
    let out = t.send("+appearance settings:look direction=vertical");
    has(&out, "-view app_-f-line");
    has(&out, "+view app_-f-pill");
    has(&out, "h-full");
    let out = t.event("focus", "");
    has(&out, "@view app_-f-pill");
    has(&out, "h-[280px] flow-vertical");
    let out = t.event("blur", "");
    has_not(&out, "flow-vertical");
    let out = t.send("@appearance settings:look ~direction");
    has(&out, "-view app_-f-pill");
    has(&out, "+view app_-f-line");
    // Only those for searching
    let mut t = Test::new("variant=bubble");
    has_not(
        &t.send("+appearance settings:look direction=vertical"),
        "-pill",
    );
}

#[test]
fn search_fields_have_a_sign_in_some_themes() {
    let mut t = Test::new("purpose=search variant=bubble");
    let sign = "+icon app_-f-sign ";
    let out = t.send("+appearance settings:look search-sign=right");
    has(&out, sign);
    has(&out, "end-1.5");
    has(&out, "pe-6.5");
    // It is there from the start in others.
    has(
        &t.send("?expand 1 app:g kind=text-field purpose=search"),
        "+icon app_-g-sign ",
    );
    has_not(&t.send("?expand 2 app:h kind=text-field"), "+icon");
    let out = t.send("+appearance settings:look search-sign=none");
    has(&out, "-icon app_-f-sign");
    has_not(&out, "pe-6.5");
}

#[test]
fn screen_readers_hear_what_a_field_is() {
    let mut t = Test::new("placeholder=Name disabled");
    let out = t.send("?expand 1 app:g kind=text-field placeholder=Name disabled");
    has(&out, "role=textbox aria-label=Name aria-disabled=true");
    // Nobody has written that.
    has(&out, "aria-hidden=true");
    let out = t.send("?expand 2 app:g kind=text-field placeholder=Name value=Ana");
    has(&out, "role=textbox aria-label=Name");
    has_not(&out, "aria-hidden");
}

#[test]
fn fields_that_become_passwords_arent_saved() {
    let mut t = Test::new("");
    has(&t.event("textinput", "text=hunter2"), "@state app_-f-state");
    let out = t.send("?expand 1 app:f kind=text-field purpose=password");
    has(&out, "-state app_-f-state");
    has_not(&t.event("textinput", "text=x"), "+state");
}

#[test]
fn rich_fields_only_say_what_has_changed() {
    let mut t = Test::new("multiline rich value=x");
    has_not(&t.event("blur", ""), "!change");
}

#[test]
fn long_texts_with_styles() {
    let lines: Vec<String> = (0..3000).map(|i| format!("item {i}")).collect();
    let mut t = Test::new(&format!(
        "multiline rich value=\"{}\" paragraphs=\"0-3000 bullet\"",
        lines.join("\\n")
    ));
    t.event("textinput", "text=x");
    let start = std::time::Instant::now();
    for _ in 0..10 {
        let out = t.event("keydown", "key=ArrowLeft");
        assert!(out.len() < 1000, "{out}");
    }
    // It was more than two seconds when styles were looked up from the start for each paragraph.
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn the_platform_can_draw_the_frame() {
    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send("+native-widgets c:w types=text-frame");
    let out = t.send("?expand 0 app:f kind=text-field value=ab purpose=search disabled");
    has(
        &out,
        "+native app_-f-frame widget=text-frame class=\"absolute inset-0 pointer-events-none\" disabled search",
    );
    has(&out, "+view app_-f-line");
    has_not(&out, "skin-field ");
    t.send("?expand 1 app:f kind=text-field value=ab");
    has(&t.send("!focus 0 app_-f-root seat=c:s"), "focused");
    has_not(&t.send("!blur 0 app_-f-root seat=c:s"), "focused");
    // A document has none.
    let out = t.send("?expand 2 app:g kind=text-field multiline variant=plain");
    has_not(&out, "text-frame");
    let out = t.send("-native-widgets c:w");
    has(&out, "-native app_-f-frame");
    has(&out, "skin-field");
    has_not(&out, "app_-g-frame");
    // It is behind the text, also if it comes later.
    let out = t.send("+native-widgets c:w types=text-frame");
    let (frame, line) = (
        out.find("+native app_-f-frame"),
        out.find("+view app_-f-line"),
    );
    assert!(frame.is_some() && frame < line, "{out}");
}

#[test]
fn whoever_shows_a_field_can_edit_its_text() {
    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone(), "text".into()), output);
    t.send("+native-widgets c:w types=\"window text-edit\"");
    let out = t.send("?expand 0 app:f kind=text-field value=ab placeholder=Name");
    has(&out, "+text-edit app_-f-edit ");
    has(
        &out,
        "placeholder=Name focusable events=\"focus,blur,input,keydown\" value=ab revision=1",
    );
    has_not(&out, "+text ");
    let mut event =
        |kind: &str, props: &str| t.send(&format!("!{kind} 0 app_-f-edit seat=c:s {props}"));
    event("focus", "");
    // What it says itself isn't sent back.
    let out = event("input", "value=abc");
    has(&out, "!input 0 app:f value=abc seat=c:s");
    has_not(&out, "text-edit");
    let out = event("keydown", "key=Enter");
    has(&out, "!change 0 app:f value=abc seat=c:s entered");
    has(&out, "!ack keydown 0 handled=false");
    // The app wants something else.
    let out = t.send("?expand 1 app:f kind=text-field value=\"\"");
    has(&out, "value=\"\" revision=2");
    has(
        &t.send(".focus app:f seat=c:s"),
        ".focus app_-f-edit seat=c:s",
    );
    has(
        &t.send(".select app:f seat=c:s"),
        ".select app_-f-edit seat=c:s",
    );
    // It is drawn here again, with what was typed.
    t.send("!input 0 app_-f-edit seat=c:s value=new");
    let out = t.send("-native-widgets c:w");
    has(&out, "-text-edit app_-f-edit");
    has(&out, "+view app_-f-line");
    has(&out, "content=new");
    let out = t.send("+native-widgets c:w types=text-edit");
    has(&out, "-view app_-f-line");
    has(&out, "value=new");
}

#[test]
fn arrows_in_vertical_text() {
    let mut t = Test::new("value='one two' multiline");
    let caret = |t: &mut Test| t.0.fields.get_mut("app:f").unwrap().editor.seat("c:s").head;
    t.event("keydown", "key=Home mod-ctrl");
    // ↓ goes along the line, and → or ← to another one.
    t.event("keydown", "key=ArrowDown writing=vertical-lr");
    assert_eq!(caret(&mut t), 1);
    t.event("keydown", "key=ArrowUp writing=vertical-rl");
    assert_eq!(caret(&mut t), 0);
    has(
        &t.event("keydown", "key=ArrowRight writing=vertical-lr"),
        "to=forward",
    );
    has(
        &t.event("keydown", "key=ArrowLeft writing=vertical-rl"),
        "to=forward",
    );
    // Words, the end of a line and what is selected follow as well.
    t.event("keydown", "key=Home mod-ctrl");
    t.event("keydown", "key=ArrowDown mod-ctrl writing=vertical-lr");
    assert_eq!(caret(&mut t), 3);
    let out = t.event(
        "keydown",
        "key=ArrowDown mod-ctrl mod-shift writing=vertical-lr",
    );
    has(&out, "marks=\"3-7 bg-selected");
    t.event("keydown", "key=Delete");
    assert_eq!(caret(&mut t), 3);
}

#[test]
fn left_and_right_are_for_the_eye() {
    // All of it is read from the right.
    let mut t = Test::new("default-value=\"אבג\" events=\"input,selection\"");
    t.event("focus", "");
    t.event("keydown", "key=Home");
    has(&t.event("keydown", "key=ArrowLeft"), "marks=\"1 bg-fg\"");
    has(&t.event("keydown", "key=ArrowRight"), "marks=\"0 bg-fg\"");
    // One can also ask for the order of the text.
    has(
        &t.send(".move app_-f-root to=forward seat=c:s"),
        "marks=\"1 bg-fg\"",
    );
    has(
        &t.send(".move app_-f-root to=right seat=c:s"),
        "marks=\"0 bg-fg\"",
    );

    // Both: only the compositor knows.
    let mut t = Test::new("default-value=\"abc אבג def\" events=\"input,selection\"");
    t.event("focus", "");
    t.event("keydown", "key=Home");
    let out = t.event("keydown", "key=ArrowRight");
    has(&out, "text=text:app_-f-t0 index=0 by=character to=right");
    has_not(&out, "!ack keydown");
    let out = t.send(".text-move 0 target=text:app_-f-t0 index=7 upstream");
    has(&out, "marks=\"7 bg-fg upstream\"");
    has(&out, "!ack keydown");
    let out = t.event("keydown", "key=ArrowRight");
    has(&out, "index=7 by=character to=right upstream");
    t.send(".text-move 1 target=text:app_-f-t0 index=6");
    // It stays at what someone types.
    has(
        &t.event("textinput", "text=ה"),
        "marks=\"7 bg-fg upstream\"",
    );
    has(
        &t.send(".move app_-f-root to=backward seat=c:s"),
        "marks=\"6 bg-fg\"",
    );
    // Words are as in the paragraph, which begins at the left.
    let out = t.event("keydown", "key=ArrowRight mod-ctrl");
    has_not(&out, "?text-move");
}

#[test]
fn a_controller_gets_out_of_a_field() {
    let mut t = Test::new("default-value=ab");
    let mut go = |key: &str| {
        let out = t.event("keydown", &format!("key={key} directional"));
        !out.contains("handled=false")
    };
    assert!(go("ArrowLeft") && go("ArrowLeft"));
    assert!(!go("ArrowLeft"));
    assert!(go("ArrowRight") && go("ArrowRight"));
    assert!(!go("ArrowRight"));
    assert!(!go("ArrowDown") && !go("ArrowUp"));
}

// -- fingers --------------------------------------------------------------------

/// The sequence number of the last request of a kind, such as `?text-hit`
#[track_caller]
fn asked(out: &str, kind: &str) -> u64 {
    let Some((_, rest)) = out.rsplit_once(&format!("?{kind} ")) else {
        panic!("no ?{kind} in {out}");
    };
    rest.split(' ').next().unwrap().parse().unwrap()
}

impl Test {
    /// Something that a finger does in the text
    fn finger(&mut self, kind: &str, pointer: u8, x: f64, y: f64) -> String {
        self.event(
            kind,
            &format!("button=0 pointer-type=touch pointer-id={pointer} client-x={x} client-y={y}"),
        )
    }
    /// It was held, as the compositor says it.
    fn hold(&mut self, pointer: u8, x: f64, y: f64) -> String {
        let props =
            format!("button=2 pointer-type=touch pointer-id={pointer} client-x={x} client-y={y}");
        let out = self.event("pointerdown", &props);
        self.event("pointerup", &props);
        out
    }
    fn grip(&mut self, kind: &str, which: &str, pointer: u8, x: f64, y: f64) -> String {
        self.send(&format!(
            "!{kind} 0 app_-f-grip-{which} seat=c:s button=0 pointer-type=touch pointer-id={pointer} \
             client-x={x} client-y={y}"
        ))
    }
    /// Say what is at the point that was asked for last in `out`.
    fn hit(&mut self, out: &str, index: usize) -> String {
        let seq = asked(out, "text-hit");
        self.send(&format!(
            ".text-hit {seq} target=text:app_-f-t0 index={index} caret=\"{}.0 100.0 0.0 20.0\" \
             text=\"0.0 100.0 300.0 20.0\"",
            index * 10
        ))
    }
    /// A tap, and what is there
    fn tap(&mut self, index: usize) -> String {
        let x = index as f64 * 10.0;
        let down = self.finger("pointerdown", 2, x, 110.0);
        if down.contains("?text-hit") {
            self.hit(&down, index);
            return self.finger("pointerup", 2, x, 110.0);
        }
        let out = self.finger("pointerup", 2, x, 110.0);
        self.hit(&out, index)
    }
    /// Tell where all is that was asked for in `out`, in the order of the questions.
    fn measured(&mut self, out: &str, rects: &[(f64, f64, f64, f64)]) -> String {
        let all = out.split("?measure ").skip(1);
        let mut last = String::new();
        for (ask, (x, y, w, h)) in all.zip(rects) {
            let seq = ask.split(' ').next().unwrap();
            last += &self.send(&format!(".measure {seq} x={x} y={y} width={w} height={h}"));
        }
        last
    }
    fn selected(&self) -> (usize, usize) {
        let seat = &self.0.fields["app:f"].editor.seats["c:s"];
        (seat.anchor, seat.head)
    }
    /// The next tap is for itself.
    fn rest(&mut self) {
        let touch = self.0.fields.get_mut("app:f").unwrap().touch.as_mut();
        touch.unwrap().forget_taps();
    }
}

const SEEN: (f64, f64, f64, f64) = (0.0, 90.0, 300.0, 40.0);

#[test]
fn a_tap_puts_the_caret_there() {
    let mut t = Test::new("default-value=\"one two\"");
    let out = t.finger("pointerdown", 2, 30.0, 110.0);
    // It may still scroll.
    has(&out, "handled=true");
    has_not(&out, "capture");
    has_not(&out, "?text-hit");
    let out = t.finger("pointerup", 2, 30.0, 110.0);
    let out = t.hit(&out, 3);
    assert_eq!(t.selected(), (3, 3));
    has(&out, "+view app_-f-grip-head");
    has(&out, "at-text=app_-f-t0 at-index=3");
    has_not(&out, "grip-anchor");
    has_not(&out, "-bar");
    t.rest();
    // Where it is already, it shows what one can do there.
    let out = t.tap(3);
    has(&out, "+view app_-f-bar");
    has(&out, "opacity-0");
    let out = t.measured(
        &out,
        &[
            SEEN,
            (30.0, 100.0, 0.0, 20.0),
            (30.0, 100.0, 0.0, 20.0),
            (0.0, 0.0, 120.0, 40.0),
        ],
    );
    // Above the caret, in the middle of it
    has(&out, "top=-70.0");
    has(&out, "left=-60.0");
    has(&out, "at-index=3");
    t.rest();
    has(&t.tap(3), "-view app_-f-bar");
    // Typing makes all of it go.
    has(&t.event("textinput", "text=x"), "-view app_-f-grip-head");
    assert_eq!(t.text(), "onex two");
}

#[test]
fn the_first_tap_in_a_field_shows_no_bar() {
    let mut t = Test::new("");
    has_not(&t.tap(0), "-bar");
    t.rest();
    has(&t.tap(0), "-bar");
}

#[test]
fn each_tap_selects_more() {
    let mut t = Test::new("multiline default-value=\"One two. Three four.\nFive\"");
    t.tap(5);
    let mut steps = Vec::new();
    for _ in 0..5 {
        t.tap(5);
        steps.push(t.selected());
    }
    assert_eq!(steps, [(4, 7), (0, 8), (0, 20), (0, 25), (0, 25)]);
    // The bar waits for more of them.
    let out = t.send("!fire 0 text:app_-f-timer-bar");
    has(&out, "+view app_-f-bar");
    // Nothing of a password can be seen.
    let mut t = Test::new("default-value=\"one two\" purpose=password");
    t.tap(5);
    t.tap(5);
    assert_eq!(t.selected(), (0, 7));
}

#[test]
fn a_second_tap_can_go_on_as_a_drag() {
    let mut t = Test::new("default-value=\"one two three four\"");
    t.tap(5);
    let out = t.finger("pointerdown", 2, 50.0, 110.0);
    has(&out, "capture=true");
    let out = t.hit(&out, 5);
    t.measured(&out, &[SEEN]);
    assert_eq!(t.selected(), (4, 7));
    let out = t.finger("pointermove", 2, 100.0, 110.0);
    let out = t.hit(&out, 10);
    assert_eq!(t.selected(), (4, 13));
    has(&out, "+view app_-f-loupe");
    let out = t.finger("pointermove", 2, 10.0, 110.0);
    t.hit(&out, 1);
    assert_eq!(t.selected(), (7, 0));
    let out = t.finger("pointerup", 2, 10.0, 110.0);
    has(&out, "-view app_-f-loupe");
    has(&out, "+view app_-f-bar");
}

#[test]
fn holding_selects_a_word_or_takes_the_caret() {
    let mut t = Test::new("default-value=\"one two \"");
    t.finger("pointerdown", 2, 50.0, 110.0);
    let out = t.hold(2, 50.0, 110.0);
    has(&out, "capture=true");
    let out = t.hit(&out, 5);
    assert_eq!(t.selected(), (4, 7));
    has(&out, "+view app_-f-grip-anchor");
    has(&out, "+view app_-f-grip-head");
    has(&out, "+view app_-f-loupe");
    has_not(&out, "+view app_-f-bar");
    has(&t.finger("pointerup", 2, 50.0, 110.0), "+view app_-f-bar");
    // At the end, there is no word.
    t.finger("pointerdown", 2, 90.0, 110.0);
    let out = t.hold(2, 90.0, 110.0);
    t.hit(&out, 8);
    assert_eq!(t.selected(), (8, 8));
    let out = t.finger("pointermove", 2, 20.0, 110.0);
    t.hit(&out, 2);
    assert_eq!(t.selected(), (2, 2));
    // An app that has a menu of its own shows that.
    let mut t = Test::new("default-value=one menu=none");
    t.finger("pointerdown", 2, 10.0, 110.0);
    has(&t.hold(2, 10.0, 110.0), "handled=false");
}

#[test]
fn a_finger_moves_the_caret_from_afar() {
    let mut t = Test::new("default-value=\"one two three\"");
    t.tap(5);
    t.rest();
    t.finger("pointerdown", 2, 200.0, 110.0);
    let out = t.finger("pointermove", 2, 190.0, 110.0);
    has(&out, ".capture app_-f-root pointer-id=2");
    // The caret stays as far away as it is.
    t.measured(&out, &[SEEN, (50.0, 100.0, 0.0, 20.0)]);
    let out = t.finger("pointermove", 2, 170.0, 112.0);
    has(&out, "client-x=30.0 client-y=112.0");
    t.hit(&out, 3);
    assert_eq!(t.selected(), (3, 3));
    // While it does that, a tap with another one begins to select.
    has(&t.finger("pointerdown", 3, 60.0, 110.0), "capture=true");
    t.finger("pointerup", 3, 60.0, 110.0);
    let out = t.finger("pointermove", 2, 200.0, 110.0);
    t.hit(&out, 6);
    assert_eq!(t.selected(), (3, 6));
    // The next one stops that.
    t.finger("pointerdown", 3, 60.0, 110.0);
    t.finger("pointerup", 3, 60.0, 110.0);
    assert_eq!(t.selected(), (6, 6));
    let out = t.finger("pointermove", 2, 210.0, 110.0);
    t.hit(&out, 7);
    assert_eq!(t.selected(), (7, 7));
    t.finger("pointerdown", 3, 60.0, 110.0);
    // If it is moved, it takes the other end.
    let out = t.finger("pointermove", 3, 40.0, 110.0);
    t.measured(&out, &[SEEN, (70.0, 100.0, 0.0, 20.0)]);
    let out = t.finger("pointermove", 3, 20.0, 110.0);
    has(&out, "client-x=50.0");
    t.hit(&out, 5);
    assert_eq!(t.selected(), (5, 7));
    let out = t.finger("pointermove", 2, 240.0, 110.0);
    t.hit(&out, 10);
    assert_eq!(t.selected(), (5, 10));
}

#[test]
fn both_ends_move_at_once() {
    let mut t = Test::new("default-value=\"one two three\"");
    t.tap(5);
    t.tap(5);
    assert_eq!(t.selected(), (4, 7));
    let out = t.grip("pointerdown", "anchor", 2, 35.0, 130.0);
    has(&out, ".capture app_-f-grip-anchor pointer-id=2");
    t.measured(&out, &[SEEN, (40.0, 100.0, 0.0, 20.0)]);
    let out = t.grip("pointerdown", "head", 3, 75.0, 130.0);
    t.measured(&out, &[SEEN, (70.0, 100.0, 0.0, 20.0)]);
    let out = t.grip("pointermove", "anchor", 2, 31.0, 130.0);
    has(&out, "client-x=40.0 client-y=110.0");
    let out = t.grip("pointermove", "anchor", 2, 11.0, 130.0);
    has_not(&out, "?text-hit");
    // The next question only follows the answer.
    let out = {
        let seq = t.0.next_hit - 1;
        t.send(&format!(".text-hit {seq} target=text:app_-f-t0 index=3"))
    };
    has(&out, "client-x=20.0");
    t.hit(&out, 2);
    let out = t.grip("pointermove", "head", 3, 95.0, 130.0);
    t.hit(&out, 9);
    assert_eq!(t.selected(), (2, 9));
    // They can go past each other, but never meet.
    let out = t.grip("pointermove", "anchor", 2, 90.0, 130.0);
    t.hit(&out, 9);
    assert_eq!(t.selected(), (2, 9));
    let out = t.grip("pointermove", "anchor", 2, 110.0, 130.0);
    t.hit(&out, 11);
    assert_eq!(t.selected(), (11, 9));
    has_not(&t.grip("pointerup", "anchor", 2, 110.0, 130.0), "-bar");
    has(
        &t.grip("pointerup", "head", 3, 95.0, 130.0),
        "+view app_-f-bar",
    );
}

#[test]
fn grips_are_where_the_letters_are_read_to() {
    for (text, writing, start, end) in [
        ("one", "", "left=16.0 top=22.0", "left=16.0 top=10.0"),
        ("שלום", "", "left=16.0 top=22.0", "left=16.0 top=10.0"),
        (
            "one",
            "writing=vertical-rl",
            "left=10.0 top=16.0",
            "left=22.0 top=16.0",
        ),
        (
            "one",
            "writing=vertical-lr",
            "left=22.0 top=16.0",
            "left=10.0 top=16.0",
        ),
    ] {
        let mut t = Test::new(&format!("default-value=\"{text}\""));
        let props = format!("pointer-type=touch pointer-id=2 {writing}");
        t.event("pointerdown", &format!("button=0 {props}"));
        let out = t.event("pointerdown", &format!("button=2 {props}"));
        let out = t.hit(&out, 1);
        for (which, place) in [("anchor", start), ("head", end)] {
            has(
                &out,
                &format!(
                    "grip-{which}-knob class=\"absolute rounded-full skin-text-grip\" {place}"
                ),
            );
        }
        // The one at the start is where the line begins, and both are at a line of the same color.
        assert_eq!(out.matches("at-start").count(), 1, "{out}");
        has(
            &out,
            &format!("0 bg-accent, {} bg-accent upstream", text.chars().count()),
        );
        // A mouse has the usual caret.
        let out = t.event("pointerdown", "button=0");
        has_not(&out, "bg-accent");
        has(&out, "bg-fg");
    }
}

#[test]
fn what_has_no_space_in_the_bar_is_in_the_menu() {
    let mut t = Test::new("default-value=\"one two\"");
    t.send("+screen c:s1 x=0 y=0 width=300 height=600");
    t.tap(5);
    t.tap(5);
    let out = t.send("!fire 0 text:app_-f-timer-bar");
    has(&out, "+view app_-f-bar-all ");
    let rects = |width| {
        [
            SEEN,
            (40.0, 100.0, 0.0, 20.0),
            (70.0, 100.0, 0.0, 20.0),
            (0.0, 0.0, width, 40.0),
        ]
    };
    let out = t.measured(&out, &rects(310.0));
    has(&out, "-view app_-f-bar-all");
    has(&out, "+view app_-f-bar-deselect ");
    has_not(&t.measured(&out, &rects(200.0)), "?measure");
}

#[test]
fn fingers_on_tokens() {
    let mut t = Test::of("token-field", "values=\"a\nb\" default-value=\"one two\"");
    t.event("focus", "");
    let on = |kind: &str, button: u8| {
        format!(
            "!{kind} 0 app_-f-k1 seat=c:s button={button} pointer-type=touch client-x=5 client-y=6"
        )
    };
    t.send(&on("pointerdown", 0));
    let out = t.send(&on("pointerdown", 2));
    has(&out, "+popup app_-f-menu x=5 y=6");
    has(
        &out,
        "+menu-item app_-f-menu-copy label=Copy shortcut=Ctrl+C\n",
    );
    t.send("!activate 0 text:app_-f-menu-deselect seat=c:s");
    t.send("!close 0 text:app_-f-menu");
    // Selecting text is about that from then on.
    t.send(&on("pointerdown", 0));
    let out = t.tap(5);
    has(&out, "aria-label=a aria-selected=false");
    t.rest();
    t.send(&on("pointerdown", 2));
    let out = t.send("!activate 1 text:app_-f-menu-cut seat=c:s");
    has(&out, "+clipboard");
    has(&out, "-view app_-f-k1");
}

#[test]
fn fingers_in_a_mask() {
    let mut t = Test::new("format=br.cpf default-value=39053344705");
    assert_eq!(t.text(), "390.533.447-05");
    t.tap(5);
    let out = t.finger("pointerdown", 2, 50.0, 110.0);
    t.hit(&out, 5);
    t.finger("pointerup", 2, 50.0, 110.0);
    assert_eq!(t.selected(), (0, 11));
    t.tap(5);
    assert_eq!(t.selected(), (0, 14));
    t.send("!fire 0 text:app_-f-timer-bar");
    let out = t.send("!click 0 text:app_-f-bar-cut seat=c:s");
    has(&out, "+clipboard");
    assert_eq!(t.text(), "");
}

#[test]
fn a_finger_at_the_edge_scrolls() {
    let mut t = Test::new("multiline default-value=\"one two\"");
    t.finger("pointerdown", 2, 50.0, 110.0);
    let out = t.hold(2, 50.0, 110.0);
    let out = t.hit(&out, 5);
    t.measured(&out, &[(0.0, 50.0, 300.0, 200.0)]);
    let out = t.finger("pointermove", 2, 60.0, 240.0);
    // It asks for what is below that.
    has(&out, "client-x=60.0 client-y=260.0");
    has(&out, "+timer app_-f-timer-scroll delay=70");
    t.hit(&out, 6);
    let out = t.send("!fire 0 text:app_-f-timer-scroll");
    has(&out, "client-y=260.0");
    has(&out, "+timer app_-f-timer-scroll");
    t.hit(&out, 6);
    has(
        &t.finger("pointerup", 2, 60.0, 240.0),
        "-timer app_-f-timer-scroll",
    );
    has_not(&t.send("!fire 1 text:app_-f-timer-scroll"), "?text-hit");
}

#[test]
fn a_finger_that_scrolls_leaves_the_caret() {
    let mut t = Test::new("multiline default-value=\"one two\"");
    t.finger("pointerdown", 2, 50.0, 110.0);
    t.finger("pointercancel", 2, 50.0, 125.0);
    let out = t.finger("pointerup", 2, 50.0, 140.0);
    has_not(&out, "?text-hit");
    assert_eq!(t.selected(), (7, 7));
}

#[test]
fn a_second_tap_can_be_on_the_grip_of_the_first() {
    let mut t = Test::new("default-value=\"one two\"");
    t.tap(5);
    let out = t.grip("pointerdown", "head", 2, 50.0, 121.0);
    t.hit(&out, 5);
    assert_eq!(t.selected(), (4, 7));
    t.grip("pointerup", "head", 2, 50.0, 121.0);
    t.rest();
    // Later, it is for the grip.
    has(&t.grip("pointerdown", "head", 2, 50.0, 121.0), ".capture");
}

#[test]
fn a_finger_scrolls_nothing_before_it_is_clear() {
    let mut t = Test::new("multiline default-value=\"one two\"");
    t.event("blur", "");
    let out = t.finger("pointerdown", 2, 50.0, 110.0) + &t.event("focus", "");
    has_not(&out, ".reveal");
    let out = t.finger("pointerup", 2, 50.0, 110.0);
    has(&t.hit(&out, 5), ".reveal");
}

#[test]
fn what_the_bar_does() {
    let mut t = Test::new("default-value=\"one two\"");
    t.tap(5);
    t.tap(5);
    let out = t.send("!fire 0 text:app_-f-timer-bar");
    for (name, label) in [("cut", "Cut"), ("copy", "Copy"), ("all", "Select All")] {
        has(&out, &format!("+view app_-f-bar-{name} "));
        has(
            &out,
            &format!(
                "aria-label={}",
                if label.contains(' ') {
                    format!("\"{label}\"")
                } else {
                    label.into()
                }
            ),
        );
    }
    // There is nothing to paste yet.
    has_not(&out, "-bar-paste");
    let out = t.send("!click 0 text:app_-f-bar-copy seat=c:s");
    has(&out, "+clipboard");
    has(&out, "-view app_-f-bar");
    assert_eq!(t.selected(), (4, 7));
    let out = t.send("!click 0 text:app_-f-bar-deselect seat=c:s");
    assert_eq!(t.selected(), (7, 7));
    has(&out, "-view app_-f-grip-anchor");
    t.rest();
    t.tap(5);
    t.tap(5);
    let out = t.send("!click 0 text:app_-f-bar-more seat=c:s client-x=5 client-y=6");
    has(&out, "+popup app_-f-menu x=5.0 y=6.0");
    t.send("!close 0 text:app_-f-menu");
    // A mouse needs none of this.
    let out = t.event("pointerdown", "button=0 client-x=1 client-y=1");
    has(&out, "-view app_-f-grip-anchor");
    has(&out, "-view app_-f-grip-head");
    // What was made for a field goes with it.
    t.tap(1);
    has(&t.send("-text-field app:f"), "-view app_-f-grip-head");
}

#[test]
fn taps_in_a_toolbar_wait_for_a_click() {
    let mut t = Test::new("default-value=\"one two\" variant=bubble");
    t.event("blur", "");
    has(&t.finger("pointerdown", 2, 10.0, 110.0), "handled=false");
    t.finger("pointerup", 2, 10.0, 110.0);
    let out = t.finger("click", 2, 10.0, 110.0);
    has(&out, ".focus app_-f-root seat=c:s");
    t.hit(&out, 1);
    assert_eq!(t.selected(), (1, 1));
}
