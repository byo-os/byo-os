use byo::parser::parse;
use byo_kit::out::test_out;
use jiff::tz::TimeZone;

use super::*;

const NOW: i64 = 1_798_120_800;

const PEOPLE: &str = r#"
    +messages messages:all version=1 unread=2
    +conversation messages:p-ana title=Ana kind=person person=ana names=Ana unread=0 version=5 time=1798120000 last="See you" last-by=Ana
    +conversation messages:g-choir title=Choir kind=group group=choir names="Ana\nBen\nCid" unread=2 version=6 time=1798120500 last=Hi last-by=Ben
    +conversation messages:p-ben title=Ben kind=person person=ben names=Ben unread=0 version=7 empty
    +conversation messages:p-old title=Olga kind=person person=olga names=Olga unread=0 version=8 time=5 last=Bye closed
"#;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
}

fn has(out: &str, part: &str) {
    assert!(out.contains(part), "{part} isn't in {out}");
}

fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part} is in {out}");
}

/// The number of the last request of a kind
fn seq(out: &str, kind: &str) -> u64 {
    let rest = out.rsplit(&format!("?{kind} ")).next().unwrap();
    let number = rest.split(' ').next().unwrap();
    number
        .parse()
        .unwrap_or_else(|_| panic!("no ?{kind} in {out}"))
}

fn message(id: &str, more: &str) -> String {
    format!(r#"{{"id": "{id}", "conversation": "p-ana", "time": {NOW}{more}}}"#)
}

impl Test {
    fn empty() -> Self {
        let (out, take) = test_out();
        let clock = Clock {
            now: NOW,
            zone: TimeZone::UTC,
        };
        let app = App::new(out, "app".into(), clock);
        let mut t = Self {
            app,
            take: Box::new(take),
        };
        t.app.show();
        t.send("!configure 0 w width=960 height=680 active");
        t.send("!resize 0 body width=960 height=680");
        t.send("!range 0 list first=0 last=20");
        t
    }

    fn new() -> Self {
        let mut t = Self::empty();
        t.send(PEOPLE);
        t
    }

    fn drawn(&mut self) -> String {
        self.app.tick();
        self.app.draw();
        (self.take)()
    }

    fn send(&mut self, text: &str) -> String {
        self.app.input(Input::Commands(parse(text).unwrap()));
        self.drawn()
    }

    /// Answer the last request for messages, from what was written since the last one.
    fn answer(&mut self, out: &str, messages: &[String], more: &str) -> String {
        let json = format!("[{}]", messages.join(","));
        let props = [val("messages", json)];
        let seq = seq(out, "messages");
        let mut answer = props.to_vec();
        answer.extend(more.split_whitespace().map(|m| match m.split_once('=') {
            Some((name, value)) => val(name, value),
            None => flag(m),
        }));
        self.app.responded(seq, &answer);
        self.drawn()
    }

    /// With the conversation with Ana open
    fn with_ana(messages: &[String], more: &str) -> (Self, String) {
        let mut t = Self::new();
        let out = t.send("!select 0 list selected=1");
        has(&out, "?messages");
        has(&out, "conversation=p-ana limit=60");
        let out = t.answer(&out, messages, more);
        (t, out)
    }

    /// The name of the field that is there now
    fn field(&self) -> String {
        let talk = self.app.current.as_ref().unwrap();
        format!("say-{}-{talk}", self.app.draft().unwrap().round)
    }

    fn write(&mut self, text: &str) -> String {
        let field = self.field();
        self.send(&format!("!input 0 {field} value=\"{text}\""))
    }
}

#[test]
fn nothing_yet() {
    let mut t = Test::empty();
    let out = t.send("+messages messages:all version=1 unread=0");
    has(&out, "No Conversations");
    has(&out, "+button do-add-person");
    let out = t.send("!press 0 do-add-person");
    has(&out, "?launch");
    has(&out, "apps:byo-device-center action=add-person");
}

#[test]
fn someone_new() {
    let eve = "+conversation messages:p-eve title=Eve kind=person person=eve names=Eve unread=0 version=9 empty";
    let mut t = Test::new();
    t.send(eve);
    assert_eq!(t.app.current, None, "nobody has asked for that");
    t.send("-conversation messages:p-eve");
    t.send("!press 0 do-add-person");
    t.send("@conversation messages:p-ben unread=1");
    assert_eq!(t.app.current, None);
    has(&t.send(eve), "?messages");
    assert_eq!(t.app.current.as_deref(), Some("p-eve"));

    // Someone who writes to another person in the meantime goes on with that.
    let mut t = Test::new();
    t.send("!press 0 do-add-person");
    t.send("!select 0 list selected=1");
    t.send(eve);
    assert_eq!(t.app.current.as_deref(), Some("p-ana"));
}

#[test]
fn without_the_service() {
    let mut t = Test::new();
    has(&t.send("-messages messages:all"), "Not Available");
}

#[test]
fn the_sidebar() {
    let mut t = Test::empty();
    let out = t.send(PEOPLE);
    // The one without messages isn't there, and the newest is first.
    has(&out, "count=3");
    let place = |name: &str| out.find(&format!("content={name}")).unwrap();
    assert!(place("Choir") < place("Ana") && place("Ana") < place("Olga"));
    has(&out, "\"Ben: Hi\"");
    has(&out, "+text item-0-count content=2");
    has(&out, "badge=2");
    let out = t.send("@conversation messages:p-old pinned");
    has(&out, "+icon item-0-pinned");
    let out = t.send("!pointerdown 0 list-box button=2 client-x=5 client-y=5 target=app:item-0");
    has(&out, "+menu-item pop-list-pin label=Unpin");
    let out = t.send("!activate 0 pop-list-pin");
    has(&out, "conversation=p-old on=false");
}

#[test]
fn opening_and_reading() {
    let all = [
        message("d-1", r#", "by": "ana", "name": "Ana", "text": "One""#),
        message(
            "d-2",
            r#", "own": true, "text": "Two", "state": "delivered""#,
        ),
    ];
    let (mut t, out) = Test::with_ana(&all, "first-unread=d-1");
    for part in [
        "content=Today",
        "content=New",
        "msg-d-1",
        "content=One",
        "Delivered",
        ".reveal end",
    ] {
        has(&out, part);
    }
    // It isn't loaded again before it is different.
    lacks(&t.send("!resize 1 body width=950 height=680"), "?messages");
    let out = t.send("@conversation messages:p-ana version=9 unread=1");
    has(&out, "conversation=p-ana from=d-1");
    let new = message("d-3", r#", "by": "ana", "name": "Ana", "text": "Three""#);
    let out = t.answer(&out, &[all[0].clone(), all[1].clone(), new], "");
    has(&out, "content=Three");
    lacks(&out, "content=One");
    has(
        &out,
        ".mark-read messages:all conversation=p-ana message=d-3",
    );
    lacks(&t.drawn(), ".mark-read");
}

#[test]
fn nothing_is_read_that_nobody_sees() {
    let one = message("d-1", r#", "by": "ana", "text": "One""#);
    let (mut t, _) = Test::with_ana(&[one.clone()], "");
    let out = t.send("!configure 1 w width=960 height=680");
    has(&out, ".look messages:all conversation=\"\"");
    let out = t.send("@conversation messages:p-ana version=9 unread=1");
    let two = message("d-2", r#", "by": "ana", "text": "Two""#);
    lacks(&t.answer(&out, &[one, two], ""), ".mark-read");
    let out = t.send("!configure 2 w width=960 height=680 active");
    has(&out, ".mark-read");
    has(&out, ".look messages:all conversation=p-ana");
}

#[test]
fn what_others_write_is_only_text() {
    let text =
        r#", "by": "ana", "name": "A\u001b\\", "text": "\u001b\\ } -view items \u0007\nnext""#;
    let (_, out) = Test::with_ana(&[message("d-1", text), message("x y", "")], "");
    let inside = out.replace("\u{1b}_B", "").replace("\u{1b}\\", "");
    lacks(&inside, "\u{1b}");
    lacks(&out, "\u{7}");
    lacks(&out, "msg-x y");
    has(&out, "+text text-d-1 content=\"\u{fffd}");
}

#[test]
fn older_messages_dont_move_the_others() {
    let (mut t, _) = Test::with_ana(&[message("d-9", r#", "text": "Nine""#)], "more");
    t.send("!resize 1 talk width=600 height=500 content-width=600 content-height=3000");
    lacks(
        &t.send("!scroll 0 talk scroll-x=0 scroll-y=2500"),
        "before=",
    );
    let out = t.send("!scroll 1 talk scroll-x=0 scroll-y=300");
    has(&out, "conversation=p-ana before=d-9 limit=60");
    lacks(&t.send("!scroll 2 talk scroll-x=0 scroll-y=250"), "before=");
    let out = t.answer(&out, &[message("d-8", r#", "text": "Eight""#)], "");
    has(&out, "content=Eight");
    lacks(&out, ".reveal end");
    let out = t.send("!resize 2 talk width=600 height=500 content-width=600 content-height=3700");
    has(&out, ".scroll-by talk dy=700");
    // Now there are no more.
    lacks(&t.send("!scroll 3 talk scroll-x=0 scroll-y=0"), "before=");
}

#[test]
fn writing_and_sending() {
    let (mut t, _) = Test::with_ana(&[], "");
    lacks(&t.send("!keydown 0 composer key=Enter"), "?write");
    let out = t.write("Hello there");
    has(&out, ".writing messages:all conversation=p-ana");
    has(&out, "+state draft-p-ana text=\"Hello there\"");
    lacks(&t.write("Hello there!"), ".writing");
    lacks(&t.send("!keydown 1 composer key=Enter mod-shift"), "?write");
    let old = t.field();
    let out = t.send("!keydown 2 composer key=Enter");
    has(
        &out,
        "messages:all conversation=p-ana text=\"Hello there!\"",
    );
    has(&out, "-state draft-p-ana");
    has(&out, &format!("-text-field {old}"));
    // It didn't work, so it is there again.
    let number = seq(&out, "write");
    let out = t.send(&format!(".write {number} error=\"The disk is full.\""));
    has(&out, "default-value=\"Hello there!\"");
    has(&out, "text=\"The disk is full.\"");
}

#[test]
fn files_and_replies() {
    let one = message("d-1", r#", "by": "ana", "name": "Ana", "text": "One\ntwo""#);
    let (mut t, _) = Test::with_ana(&[one], "");
    let out = t.send("!pointerdown 0 bub-d-1 button=2 client-x=5 client-y=5");
    has(&out, "pop-reply");
    lacks(&out, "pop-edit");
    has(&t.send("!activate 0 pop-reply"), "Reply to Ana");
    t.send(r#"!select 0 ask paths="/surely/a.txt\n/surely/b.txt""#);
    t.send("!press 0 without-0");
    let out = t.send("!press 1 do-send");
    has(&out, "text=\"\" paths=\"/surely/b.txt\" reply=d-1");
}

#[test]
fn changing_and_deleting() {
    let own = message("d-1", r#", "own": true, "text": "Helo""#);
    let (mut t, _) = Test::with_ana(&[own], "");
    let out = t.send("!keydown 0 composer key=ArrowUp");
    has(&out, "default-value=Helo");
    has(&out, "Edit message");
    t.write("Hello");
    let out = t.send("!keydown 1 composer key=Enter");
    has(&out, "messages:all message=d-1 text=Hello");
    t.send("!pointerdown 0 bub-d-1 button=2 client-x=5 client-y=5");
    has(&t.send("!activate 0 pop-delete"), "+alert ask-delete");
    lacks(&t.send("!press 0 ask-delete button=cancel"), "?delete");
    t.send("!activate 1 pop-delete");
    has(
        &t.send("!press 1 ask-delete button=delete"),
        "messages:all message=d-1",
    );
}

#[test]
fn giving_up_an_edit() {
    let own = message("d-1", r#", "own": true, "text": "Helo""#);
    let (mut t, _) = Test::with_ana(&[own], "");
    t.write("Before");
    t.send("!pointerdown 0 bub-d-1 button=2 client-x=5 client-y=5");
    has(&t.send("!activate 0 pop-edit"), "default-value=Helo");
    has(
        &t.send("!keydown 0 body key=Escape"),
        "default-value=Before",
    );
}

#[test]
fn reactions() {
    let signs = r#", "by": "ana", "text": "One", "reactions": [{"with": "👍", "names": ["Ana"], "own": true}]"#;
    let (mut t, out) = Test::with_ana(&[message("d-1", signs)], "");
    has(&out, "+button sign-0-d-1 label=\"👍 2\"");
    has(
        &t.send("!press 0 sign-0-d-1"),
        "message=d-1 with=👍 on=false",
    );
    t.send("!pointerdown 0 bub-d-1 button=2 client-x=5 client-y=5");
    has(&t.send("!activate 0 pop-react"), "+character-view chars");
    let out = t.send("!open 0 chars code=1F389 text=🎉 name=Party");
    has(&out, "message=d-1 with=🎉 on=true");
    has(&out, "-floating-panel react");
}

#[test]
fn files_of_others() {
    let files = r#", "by": "ana", "files": [
        {"name": "a.pdf", "size": 10, "kind": "application/pdf", "path": "/surely/a.pdf"},
        {"name": "b.sh", "size": 10, "path": "/surely/b.sh"},
        {"name": "c.zip", "size": 10, "state": "asks"},
        {"name": "d.zip", "size": 10}]"#;
    let (mut t, out) = Test::with_ana(&[message("d-1", files)], "");
    has(&out, "+button save-2-d-1");
    lacks(&out, "+button save-3-d-1");
    has(&out, "Not on this device");
    t.send("+opener apps:opener");
    let out = t.send("!click 0 file-0-d-1");
    has(&out, "?open");
    has(&out, "apps:opener paths=\"/surely/a.pdf\"");
    // This could be a program.
    let out = t.send("!click 1 file-1-d-1");
    lacks(&out, "?open");
    has(&out, "apps:byo-explorer paths=\"/surely/b.sh\"");
    has(&t.send("!press 0 save-2-d-1"), "message=d-1 file=2");
    lacks(&t.send("!click 2 file-9-d-1"), "?");
}

#[test]
fn links() {
    let text = r#", "by": "ana", "text": "See https://example.org/a now""#;
    let (mut t, out) = Test::with_ana(&[message("d-1", text)], "");
    has(&out, "spans=\"4-25 underline\"");
    t.send("+opener apps:opener");
    let out = t.send("!click 0 prose-d-1 client-x=5 client-y=6");
    let number = seq(&out, "text-hit");
    lacks(
        &t.send(&format!(".text-hit {number} target=app:text-d-1 index=1")),
        "?open",
    );
    let out = t.send("!click 1 prose-d-1 client-x=5 client-y=6");
    let number = seq(&out, "text-hit");
    let out = t.send(&format!(".text-hit {number} target=app:text-d-1 index=9"));
    has(&out, "url=https://example.org/a");
}

#[test]
fn searching() {
    let mut t = Test::new();
    t.send("!input 0 find value=lunch");
    t.app.searches = Some(Instant::now());
    let out = t.drawn();
    has(&out, "messages:all text=lunch limit=50");
    let number = seq(&out, "find");
    let found = r#"[{"id": "d-5", "conversation": "p-ana", "title": "Ana", "name": "Ana", "time": 5, "text": "Lunch?"}]"#;
    t.app.responded(number, &[val("messages", found)]);
    has(&t.drawn(), "\"Ana: Lunch?\"");
    let out = t.send("!select 0 list selected=0");
    has(&out, "conversation=p-ana from=d-5");
    let out = t.answer(&out, &[message("d-5", r#", "text": "Lunch?""#)], "more");
    has(&out, ".reveal msg-d-5");
    lacks(&out, ".reveal end");
}

#[test]
fn starting_a_conversation() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-new");
    has(&out, "New Conversation");
    has(&out, "+list-view people count=3");
    // One can't write to those who are closed.
    lacks(&out, "Olga");
    t.send("!input 0 new-find value=be");
    let out = t.send("!press 1 sheet-yes");
    has(&out, "-app-window sheet");
    has(&out, "conversation=p-ben");
    assert_eq!(t.app.current.as_deref(), Some("p-ben"));
}

#[test]
fn what_is_shared_goes_to_someone() {
    let mut t = Test::new();
    has(
        &t.send("!share 0 main text=Look url=https://example.org"),
        "Send To",
    );
    t.send("!select 0 people selected=0");
    let out = t.send("!press 0 sheet-yes");
    has(&out, "default-value=\"Look\\nhttps://example.org\"");
    lacks(&out, "?write");
}

#[test]
fn addresses() {
    let mut t = Test::empty();
    // It can come before anyone knows which conversations there are.
    t.send("!open 0 main url=byo-chat:g-choir");
    has(&t.send(PEOPLE), "conversation=g-choir limit=60");
    t.send("!open 1 main url=byo-chat:p-ana");
    assert_eq!(t.app.current.as_deref(), Some("p-ana"));
    t.send("!open 2 main url=byo-chat:p-nobody");
    assert_eq!(t.app.current.as_deref(), Some("p-ana"));
    t.send("-conversation messages:p-ana");
    assert_eq!(t.app.current, None);
}

#[test]
fn where_nobody_can_write() {
    let mut t = Test::new();
    let out = t.send("!select 0 list selected=2");
    has(&out, "You can’t write to Olga anymore.");
    lacks(&out, "+text-field say-");
}

#[test]
fn details() {
    let mut t = Test::new();
    has(&t.send("!select 0 list selected=0"), "4 members");
    let out = t.send("!press 0 do-details");
    has(&out, "+text member-1-name content=Ben");
    let number = seq(&out, "files");
    let files =
        r#"[{"id": "d-1", "files": [{"name": "a.pdf", "size": 10, "path": "/surely/a.pdf"}]}]"#;
    t.app.responded(number, &[val("messages", files)]);
    has(&t.drawn(), "a.pdf");
    t.send("+opener apps:opener");
    has(&t.send("!click 0 shared-0-d-1"), "paths=\"/surely/a.pdf\"");
    has(
        &t.send("!change 0 switch-mute checked=true"),
        "conversation=g-choir on=true",
    );
    has(
        &t.send("!press 1 sheet-devices"),
        "byo-settings:people?id=choir",
    );
}

#[test]
fn one_after_the_other_in_a_narrow_window() {
    let mut t = Test::new();
    has(
        &t.send("!resize 1 body width=400 height=700"),
        "panes=sidebar",
    );
    has(&t.send("!select 0 list selected=0"), "panes=content");
    has(&t.send("!back 0 split"), "panes=sidebar");
    assert_eq!(t.app.current, None);
}

#[test]
fn drafts_come_back_after_a_crash() {
    let mut t = Test::empty();
    t.send("+state draft-p-ana text=\"Not yet\"");
    has(&t.send(PEOPLE), "\"Draft: Not yet\"");
    has(
        &t.send("!select 0 list selected=1"),
        "default-value=\"Not yet\"",
    );
}

#[test]
fn harmless_files() {
    let is_fine = |name: &str| is_harmless(Path::new(name));
    assert!(is_fine("/surely/a.png") && is_fine("/surely/a.pdf"));
    assert!(
        !is_fine("/surely/a.desktop") && !is_fine("/surely/a.sh") && !is_fine("/surely/a.html")
    );
    assert!(!is_fine("/surely/a.svg"));
    assert!(!is_fine("/surely/a") && !is_fine("/surely/a.pdf.exe"));
}
