use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(Mail, Box<dyn Fn() -> String>);

const SERVICE: &str = "+mail m:all version=1 unread=1 \
     +mail-account m:a1 label=Work address=ana@example.org order=0 state=ok \
     +mail-folder m:a1-f1 account=a1 label=Inbox role=inbox order=0 depth=0 total=3 unread=1 \
     +mail-folder m:a1-f2 account=a1 label=Trash role=trash order=1 depth=0 total=2 unread=0 \
     +mail-folder m:a1-f3 account=a1 label=Projects order=2 depth=0 total=0 unread=0 \
     +opener o:opener +contacts c:all version=1";

const LINES: &str = "ids=\"a1-1\\na1-2\\na1-3\" froms=\"Bo Lund\\nShop\\nEve\" \
     addresses=\"bo@example.org\\nshop@example.net\\neve@example.net\" tos=\"Ana\\nAna\\nAna\" \
     subjects=\"Tea\\nWinter sale\\nHello\" snippets=\"At five?\\nCheap\\nHi\" dates=\"1781078400\\n0\\n0\" \
     marks=\"unread\\n\\nflagged\" files=\"\\n\\nyes\" folders=\"a1-f1\\na1-f1\\na1-f1\" \
     roles=\"inbox\\ninbox\\ninbox\"";

const TEA: &str = "id=a1-1 subject=Tea from=\"Bo Lund <bo@example.org>\" from-name=\"Bo Lund\" \
     from-address=bo@example.org to=ana@example.org date=1781078400 marks=unread folder=a1-f1 role=inbox \
     text=\"At five? See https://example.org/tea\" warnings=\"\" files=\"cake.jpg\\nrun.sh\" \
     kinds=\"image/jpeg\\napplication/x-sh\" sizes=\"81920\\n12\" inline=\"\\n\" risky=\"\\nyes\"";

impl Test {
    fn closed() -> Self {
        let (out, take) = test_out();
        let now = "2026-06-10T18:00[UTC]".parse().unwrap();
        Self(Mail::new(out, "mailbox".into(), now), Box::new(take))
    }

    fn new() -> Self {
        let mut t = Self::closed();
        t.0.show();
        t.send(
            "!resize 0 body width=1120 height=720 !range 0 places first=0 last=20 \
             !range 0 rows first=0 last=20",
        );
        let out = t.send(SERVICE);
        assert!(
            out.contains("?drafts") && out.contains("view=inbox threads"),
            "{out}"
        );
        t.reply("drafts", "count=0 ids=\"\"");
        t.reply(
            "list",
            "count=3 ids=\"a1-1\\na1-2\\na1-3\" counts=\"2\\n1\\n1\" unread=\"yes\\n\\n\"",
        );
        let out = t.reply("summaries", LINES);
        for part in ["Bo Lund", "Winter sale", "At five?", "08:00"] {
            assert!(out.contains(part), "{part}: {out}");
        }
        t
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()), "{text}");
        let out = (self.1)();
        out + &self.settle()
    }

    /// Say how high the next sheet is, if that is what it waits for.
    fn settle(&mut self) -> String {
        let Some(number) = self.0.fitting.as_ref().map(|f| f.number) else {
            return String::new();
        };
        let resize = format!("!resize 0 ghost{number} width=460 height=200.4");
        assert!(self.0.commands(parse(&resize).unwrap()));
        (self.1)()
    }

    /// Answer the last request of this kind.
    fn reply(&mut self, kind: &str, props: &str) -> String {
        let is_it = |asked: &Asked| match kind {
            "drafts" => matches!(asked, Asked::Drafts),
            "list" => matches!(asked, Asked::List),
            "summaries" => matches!(asked, Asked::Summaries),
            "message" => matches!(asked, Asked::Message(_)),
            "thread" => matches!(asked, Asked::Thread(_)),
            "begin" => matches!(asked, Asked::Begin(_)),
            "draft" => matches!(asked, Asked::Draft(_)),
            "put-draft" => matches!(asked, Asked::PutDraft(_)),
            "send" => matches!(asked, Asked::Sent(_)),
            "unsend" => matches!(asked, Asked::Unsent),
            "complete" => matches!(asked, Asked::Complete(..)),
            "attach" => matches!(asked, Asked::Attach(_)),
            "attachment" => matches!(asked, Asked::File | Asked::Saved),
            "paste" => matches!(asked, Asked::Dropped(..)),
            "search" => matches!(asked, Asked::Search(_)),
            "write" => matches!(asked, Asked::Summary),
            "move" | "delete" => matches!(asked, Asked::Change(_)),
            _ => matches!(asked, Asked::Setup(..)),
        };
        let all = self.0.asked.iter().filter(|(_, asked)| is_it(asked));
        let seq = *all.map(|(seq, _)| seq).max().expect(kind);
        self.send(&format!(".{kind} {seq} {props}"))
    }

    fn tea(&mut self) -> String {
        let out = self.send("!select 0 rows selected=0");
        assert!(out.contains("?message") && out.contains("id=a1-1"), "{out}");
        self.reply("message", TEA)
    }

    /// A window for a new mail
    fn writing(&mut self) -> (u64, String) {
        let out = self.send("!press 0 do-new");
        assert!(out.contains("?begin"), "{out}");
        let out = self.reply(
            "begin",
            "id=d1 account=a1 to=\"\" cc=\"\" bcc=\"\" subject=\"\" text=\"\" state=draft",
        );
        (*self.0.composers.keys().next().unwrap(), out)
    }

    /// Let time go by.
    fn later(&mut self, seconds: u64) -> String {
        self.0.tick(Instant::now() + Duration::from_secs(seconds));
        (self.1)()
    }
}

#[test]
fn a_summary() {
    let mut t = Test::new();
    t.tea();
    // Nobody has turned the writing tools on.
    t.send("+writing-tools a:writing");
    let out = t.send("!activate 0 menu-summarize");
    assert!(!out.contains("?write"), "{out}");
    t.send("+writing-tools a:writing available");
    let out = t.send("!activate 1 menu-summarize");
    assert!(
        out.contains("?write") && out.contains("action=summarize") && out.contains("At five?"),
        "{out}"
    );
    let out = t.reply("write", "error=cancelled");
    assert!(!out.contains("summarized"), "{out}");
    t.send("!activate 2 menu-summarize");
    let out = t.reply("write", "error=too-long");
    assert!(out.contains("couldn’t be summarized"), "{out}");
}

#[test]
fn a_mail() {
    let mut t = Test::new();
    let out = t.tea();
    for part in [
        "bo@example.org",
        "Wednesday, 10 June 2026 at 08:00",
        "cake.jpg",
        "can run as a program",
        "link=https://example.org/tea",
        "?mark",
        "quiet",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    assert!(
        !out.contains("+web-view") && !out.contains("do-open-1"),
        "{out}"
    );
    // One that could start a program is only saved.
    let out = t.send("!press 0 do-open-0");
    assert!(
        out.contains("?attachment") && out.contains("file=0"),
        "{out}"
    );
    let out = t.reply(
        "attachment",
        "path=/tmp/cake.jpg name=cake.jpg type=image/jpeg",
    );
    assert!(
        out.contains("?open") && out.contains("paths=\"/tmp/cake.jpg\""),
        "{out}"
    );
    let out = t.send("!press 1 do-open-1");
    assert!(
        out.contains("+file-dialog save") && out.contains("name=run.sh"),
        "{out}"
    );
    let out = t.send("!select 1 save paths=/home/ana/run.sh");
    assert!(
        out.contains("file=1") && out.contains("path=\"/home/ana/run.sh\""),
        "{out}"
    );
    let out = t.reply(
        "attachment",
        "path=/home/ana/run.sh name=run.sh type=application/x-sh",
    );
    assert!(!out.contains("?open"), "{out}");
}

#[test]
fn pages_of_others() {
    let mut t = Test::new();
    t.tea();
    let out = t.reply_page();
    assert!(
        out.contains("untrusted") && !out.contains("remote-content"),
        "{out}"
    );
    let page = format!("page-{}", t.0.open.as_ref().unwrap().number);
    let out = t.send(&format!("!blocked 0 {page} pictures=3"));
    assert!(out.contains("3 remote images"), "{out}");
    let out = t.send("!press 0 do-pictures");
    assert!(out.contains("remote-content"), "{out}");
    // A link is shown before it is opened.
    let out = t.send(&format!(
        "!link 0 {page} url=\"https://bank.example.org@evil.example.net/\" reason=document"
    ));
    assert!(
        out.contains("sheet-host content=evil.example.net") && !out.contains("?open"),
        "{out}"
    );
    let out = t.send("!press 1 sheet-yes");
    assert!(
        out.contains("?open") && out.contains("-app-window sheet"),
        "{out}"
    );
    let out = t.send(&format!(
        "!link 1 {page} url=\"file:///etc/passwd\" reason=document"
    ));
    assert!(
        out.contains("can’t be opened") && !out.contains("+app-window"),
        "{out}"
    );
    // Without the engine, there is still the text.
    let out = t.send(&format!("!state 0 {page} error=no-engine"));
    assert!(
        out.contains("+text-field plain-") && out.contains("-web-view"),
        "{out}"
    );
}

impl Test {
    fn reply_page(&mut self) -> String {
        let out = self.send("!select 0 rows selected=1");
        assert!(out.contains("id=a1-2"), "{out}");
        self.reply(
            "message",
            "id=a1-2 subject=\"Winter sale\" from=shop@example.net from-address=shop@example.net \
             text=Cheap html=\"<b>Cheap</b>\" marks=\"\" warnings=other-reply",
        )
    }
}

#[test]
fn clicks_on_addresses_in_a_text() {
    let mut t = Test::new();
    t.tea();
    let field = format!("plain-{}", t.0.open.as_ref().unwrap().number);
    let out = t.send(&format!("!selection 0 {field} from=2 to=2 caret=2"));
    assert!(!out.contains("+app-window"), "{out}");
    let out = t.send(&format!("!selection 1 {field} from=20 to=20 caret=20"));
    assert!(
        out.contains("+app-window sheet") && out.contains("content=example.org"),
        "{out}"
    );
}

#[test]
fn putting_away() {
    let mut t = Test::new();
    t.tea();
    let out = t.send("!press 0 do-archive");
    assert!(
        out.contains("?move") && out.contains("ids=a1-1 threads role=archive"),
        "{out}"
    );
    // The next one is shown.
    assert!(out.contains("?message") && out.contains("id=a1-2"), "{out}");
    let out = t.reply("move", "count=2");
    assert!(out.contains("Archived 2 messages"), "{out}");
    let out = t.send("!press 1 do-undo");
    assert!(out.contains("?undo"), "{out}");
    let out = t.send("!select 1 rows selected=\"0 2\" !keydown 0 body key=Delete target=rows");
    assert!(
        out.contains("?delete") && out.contains("a1-1\\na1-3"),
        "{out}"
    );
    // The menu has the folders of the account.
    t.send("!select 2 rows selected=1");
    let out = t.send("!pointerdown 0 row-1-in button=2 client-x=1 client-y=2");
    assert!(out.contains("pop-to-2 label=Projects"), "{out}");
    let out = t.send("!activate 0 pop-to-2");
    assert!(out.contains("to=a1-f3"), "{out}");
}

#[test]
fn for_good() {
    let mut t = Test::new();
    let trash = Side::Place(Place::Folder("a1-f2".into()));
    let at = t.0.sides().iter().position(|s| *s == trash).unwrap();
    let out = t.send(&format!("!select 0 places selected={at}"));
    assert!(out.contains("folder=a1-f2"), "{out}");
    t.reply("list", "count=1 ids=a1-3 counts=1 unread=\"\"");
    t.send("!select 1 rows selected=0");
    let out = t.send("!press 0 do-delete");
    assert!(
        out.contains("+alert forever") && !out.contains("?delete"),
        "{out}"
    );
    let out = t.send("!press 1 forever button=yes");
    assert!(out.contains("?delete") && out.contains("forever"), "{out}");
    let out = t.send("!activate 0 menu-empty");
    assert!(
        out.contains("all 2 messages") && !out.contains("?empty"),
        "{out}"
    );
    let out = t.send("!press 2 forever button=cancel");
    assert!(!out.contains("?empty"), "{out}");
}

#[test]
fn dragging_to_a_folder() {
    let mut t = Test::new();
    let out = t.send("!dragstart 0 rows index=0 seat=k:seat");
    assert!(
        out.contains("+drag drag") && out.contains("types=application/x-byo-mail"),
        "{out}"
    );
    let drag = format!("mailbox:{}", t.0.drag.as_ref().unwrap().id);
    let projects = Side::Place(Place::Folder("a1-f3".into()));
    let at = t.0.sides().iter().position(|s| *s == projects).unwrap();
    let out = t.send(&format!("!dragover 0 place-{at}-in drag={drag}"));
    assert!(out.contains("action=move"), "{out}");
    let out = t.send(&format!("!dragover 1 place-0-in drag={drag}"));
    assert!(out.contains("handled=false"), "{out}");
    let out = t.send(&format!("!drop 0 place-{at}-in drag={drag}"));
    assert!(out.contains("to=a1-f3") && out.contains("-drag "), "{out}");
}

#[test]
fn searching() {
    let mut t = Test::new();
    let out = t.send("!input 0 find-0 value=\"tea\"");
    assert!(out.contains("?list") && out.contains("text=tea"), "{out}");
    let out = t.reply("list", "count=0 ids=\"\" counts=\"\" unread=\"\"");
    assert!(out.contains("No Results"), "{out}");
    let out = t.send("!press 0 do-server");
    assert!(out.contains("?search") && out.contains("text=tea"), "{out}");
    let out = t.reply("search", "count=1 ids=a1-3");
    assert!(out.contains("Results on server"), "{out}");
    assert_eq!(t.0.ids, ["a1-3"]);
    t.send("!keydown 0 body key=Escape target=find-0");
    assert!(t.0.text.is_empty());
}

#[test]
fn writing() {
    let mut t = Test::new();
    let (n, out) = t.writing();
    assert!(
        out.contains(&format!("+app-window c{n}"))
            && out.contains(&format!("+state s{n} draft=d1")),
        "{out}"
    );
    // Addresses are completed.
    let out = t.send(&format!("!input 0 c{n}-to value=\"bo\""));
    assert!(
        out.contains("?complete") && out.contains("text=bo"),
        "{out}"
    );
    let out = t.reply(
        "complete",
        "names=\"Bo Lund\\nBob\" values=\"bo@example.org\\nbob@example.org\"",
    );
    assert!(
        out.contains("options=\"bo@example.org=Bo Lund\\nbob@example.org=Bob\"")
            && out.contains("details=\"bo@example.org\\nbob@example.org\""),
        "{out}"
    );
    // The field has made one of them a token. What is typed after it counts as well, even without a comma.
    let out = t.send(&format!(
        "!input 1 c{n}-to value=\"\" !change 0 c{n}-to values=\"bob@example.org=Bob\""
    ));
    assert!(out.contains("values=\"bob@example.org=Bob\""), "{out}");
    t.send(&format!("!input 2 c{n}-to value=ana@example.org"));
    let out = t.send(&format!(
        "!input 1 c{n}-text-0 value=\"Hello\" !input 2 c{n}-subject value=Tea"
    ));
    assert!(!out.contains("?put-draft"), "{out}");
    // It is saved by itself.
    let out = t.later(1);
    assert!(
        out.contains("?put-draft") && out.contains("text=Hello") && out.contains("subject=Tea"),
        "{out}"
    );
    assert!(
        out.contains("to=\"Bob <bob@example.org>, ana@example.org\""),
        "{out}"
    );
    let out = t.send(&format!("!press 0 c{n}-do-send"));
    assert!(
        out.contains("?send") && !out.contains("?put-draft"),
        "{out}"
    );
    let out = t.reply("send", "at=1 delay=10");
    assert!(
        out.contains(&format!("-app-window c{n}")) && out.contains("Undo Send"),
        "{out}"
    );
    let out = t.send("!press 1 do-undo");
    assert!(out.contains("?unsend") && out.contains("id=d1"), "{out}");
    let out = t.reply("unsend", "id=d1");
    assert!(out.contains("?draft"), "{out}");
    let out = t.reply(
        "draft",
        "id=d1 account=a1 to=bob@example.org subject=Tea text=Hello state=draft",
    );
    assert!(out.contains("value=Hello"), "{out}");
}

#[test]
fn nobody_and_nothing() {
    let mut t = Test::new();
    let (n, _) = t.writing();
    let out = t.send(&format!("!press 0 c{n}-do-send"));
    assert!(
        out.contains("Enter at least one recipient") && !out.contains("?send"),
        "{out}"
    );
    // Nothing was written, so nothing is left of it.
    let out = t.send(&format!("!close 0 c{n}"));
    assert!(
        out.contains("?remove-draft") && out.contains("-app-window"),
        "{out}"
    );
}

#[test]
fn a_draft_that_cant_be_saved() {
    let mut t = Test::new();
    let (n, _) = t.writing();
    t.send(&format!("!input 0 c{n}-text-0 value=\"Long letter\""));
    t.later(1);
    let out = t.reply("put-draft", "error=unhandled");
    assert!(
        out.contains(&format!("+state s{n} draft=d1")) && out.contains("text=\"Long letter\""),
        "{out}"
    );
    // Its window stays, as nobody else has it.
    let out = t.send(&format!("!close 0 c{n}"));
    assert!(
        !out.contains("-app-window") && out.contains("?put-draft"),
        "{out}"
    );
    let out = t.reply("put-draft", "id=d1");
    assert!(
        out.contains(&format!("+state s{n} draft=d1")) && !out.contains("Long letter"),
        "{out}"
    );
}

#[test]
fn after_a_crash() {
    let mut t = Test::closed();
    t.send(
        "+state s7 draft=d1 to=bo@example.org text=\"Long letter\" rich=true spans=\"0-4 bold\"",
    );
    let out = t.send(SERVICE);
    assert!(out.contains("?draft") && out.contains("id=d1"), "{out}");
    let out = t.reply(
        "draft",
        "id=d1 account=a1 to=\"\" text=\"Long\" state=draft",
    );
    assert!(
        out.contains("value=\"Long letter\"") && out.contains("0-4 bold"),
        "{out}"
    );
    assert!(t.0.kept.is_empty());
    let out = t.later(1);
    assert!(
        out.contains("?put-draft") && out.contains("Long letter"),
        "{out}"
    );
}

#[test]
fn files_in_a_mail() {
    let mut t = Test::new();
    let (n, _) = t.writing();
    let out = t.send(&format!(
        "!dragover 0 c{n}-body types=\"text/uri-list,text/plain\""
    ));
    assert!(out.contains("action=copy"), "{out}");
    let out = t.send(&format!("!drop 0 c{n}-body drag=files:drag1"));
    assert!(
        out.contains("?paste") && out.contains("type=text/uri-list"),
        "{out}"
    );
    let out = t.reply("paste", "text=\"file:///home/ana/a%20b.txt\\r\\n\"");
    assert!(out.contains(".dropped files:drag1 action=copy"), "{out}");
    assert!(out.contains("paths=\"/home/ana/a b.txt\""), "{out}");
    let out = t.reply(
        "attach",
        "files=\"a b.txt\" numbers=1 kinds=text/plain sizes=2000",
    );
    assert!(out.contains("a b.txt") && out.contains("2.0 KB"), "{out}");
    let out = t.send(&format!("!press 0 c{n}-do-detach-1"));
    assert!(out.contains("?detach") && out.contains("file=1"), "{out}");
}

#[test]
fn styles() {
    let mut t = Test::new();
    let (n, _) = t.writing();
    let out = t.send(&format!("!press 0 c{n}-do-rich"));
    assert!(
        out.contains(&format!("+text-field c{n}-text-1")) && out.contains("rich"),
        "{out}"
    );
    let out = t.send(&format!("!press 1 c{n}-do-bold"));
    assert!(
        out.contains(&format!(".format c{n}-text-1 style=bold")),
        "{out}"
    );
    let out = t.send(&format!(
        "!press 2 c{n}-do-link !input 0 c{n}-link value=example.org"
    ));
    assert!(out.contains(&format!("c{n}-link-card")), "{out}");
    let out = t.send(&format!("!press 3 c{n}-do-linkset"));
    assert!(out.contains("link=https://example.org"), "{out}");
}

#[test]
fn addresses_on_websites() {
    let mut t = Test::closed();
    let out = t.send("!open 0 main url=\"mailto:bo@example.org?subject=Hi&attach=/etc/passwd\"");
    assert!(!out.contains("?begin"), "{out}");
    let out = t.send(SERVICE);
    assert!(
        out.contains("?begin") && out.contains("to=bo@example.org") && out.contains("subject=Hi"),
        "{out}"
    );
    assert!(!out.contains("passwd"), "{out}");
    // It doesn't need the other window.
    assert!(!t.0.is_open);
    let out = t.send("!open 1 main url=byo-mail:message/a1-1");
    assert!(
        out.contains("+app-window w") && out.contains("?message"),
        "{out}"
    );
}

#[test]
fn sharing() {
    let mut t = Test::closed();
    let out = t.send(
        "!share 0 main text=\"Look at this\" url=https://example.org title=Example to=bo@example.org \
         paths=\"/home/ana/a.png\\nb.png\"",
    );
    assert!(
        out.contains("handled=true") && !out.contains("?begin"),
        "{out}"
    );
    let out = t.send(SERVICE);
    assert!(
        out.contains("?begin") && out.contains("subject=Example"),
        "{out}"
    );
    assert!(
        out.contains("Look at this\\n\\nhttps://example.org"),
        "{out}"
    );
    // It is only a draft.
    let out = t.reply(
        "begin",
        "id=d1 account=a1 to=bo@example.org subject=Example text=x state=draft",
    );
    assert!(
        out.contains("?attach") && out.contains("paths=\"/home/ana/a.png\""),
        "{out}"
    );
    assert!(!out.contains("?send"), "{out}");
    let mut t = Test::new();
    t.tea();
    let out = t.send("!activate 0 menu-share");
    assert!(out.contains("+share share parent=w title=Tea"), "{out}");
    let out = t.send("!done 0 share");
    assert!(out.contains("-share share"), "{out}");
    assert!(t.send("!press 0 do-share").contains("+share share"));
}

#[test]
fn a_new_account() {
    let mut t = Test::closed();
    t.0.show();
    let out = t.send("+mail m:all version=1 unread=0");
    assert!(
        out.contains("+app-window setup") && out.contains("purpose=password"),
        "{out}"
    );
    let out = t.send(
        "!input 0 setup-address value=ana@example.org !input 1 setup-password value=secret \
         !press 0 setup-next",
    );
    let asked = &out[out.find("?find-settings").expect(&out)..];
    assert!(
        asked.contains("address=ana@example.org") && !asked.contains("secret"),
        "{out}"
    );
    let out = t.reply(
        "find-settings",
        "imap-host=imap.example.org imap-port=993 imap-security=tls smtp-host=imap.example.org \
         smtp-port=465 smtp-security=tls login=ana@example.org source=guess",
    );
    // People see where it goes first.
    assert!(
        out.contains("imap.example.org") && out.contains("are a guess"),
        "{out}"
    );
    assert!(!out.contains("?add-account"), "{out}");
    // What is shown has to be what is used.
    for value in ["none", "tls"] {
        let out = t.send(&format!("!change 0 setup-imap-security value={value}"));
        let mut lines = out.split("+select setup-imap-security ");
        let shown = lines.nth(1).expect(&out);
        assert!(shown.starts_with("options="), "{out}");
        let shown = shown.split(" value=").nth(1).expect(&out);
        assert!(shown.starts_with(value), "{out}");
        assert_eq!(out.contains("+text setup-open"), value == "none", "{out}");
    }
    let out = t.send("!press 1 setup-next");
    assert!(
        out.contains("?add-account") && out.contains("password=secret"),
        "{out}"
    );
    assert!(out.contains("parent=mailbox:w"), "{out}");
    let out = t.reply(
        "add-account",
        "error=\"Not signed\" kind=certificate at=imap host=imap.example.org print=a27f536c",
    );
    assert!(
        out.contains("a27f 536c") && out.contains("Trust Anyway"),
        "{out}"
    );
    let out = t.send("!press 2 setup-next");
    assert!(
        out.contains("imap-pin=a27f536c") && out.contains("smtp-pin=a27f536c"),
        "{out}"
    );
    let out = t.reply("add-account", "id=a1");
    assert!(out.contains("-app-window setup"), "{out}");
}

#[test]
fn sheets_change_once() {
    let mut t = Test::new();
    let start = |t: &mut Test, text: &str| {
        t.0.commands(parse(text).unwrap());
        (t.1)()
    };
    // It is measured before it is there.
    let out = start(&mut t, "!activate 0 menu-addaccount");
    assert!(
        out.contains("+view ghost") && !out.contains("+app-window"),
        "{out}"
    );
    assert!(!out.contains("setup-"), "{out}");
    let out = t.settle();
    assert!(
        out.contains("+app-window setup") && out.contains("height=241"),
        "{out}"
    );
    assert!(
        out.contains("-view ghost") && out.contains(".focus setup-name"),
        "{out}"
    );
    t.send("!input 0 setup-address value=x@y.org !input 1 setup-password value=secret");
    t.send("!press 0 setup-next");
    let seq = t.0.next;
    let found = "error=\"Nobody knows\"";
    let out = start(&mut t, &format!(".find-settings {seq} {found}"));
    assert!(
        out.contains("+view ghost") && !out.contains("@app-window setup"),
        "{out}"
    );
    // Nobody has seen the servers yet, so a second click on the button doesn't count.
    t.0.setup_event("change", "setup-imap-host", &[val("value", "a.org")]);
    t.0.setup_event("change", "setup-smtp-host", &[val("value", "a.org")]);
    let out = start(&mut t, "!press 1 setup-next");
    assert!(!out.contains("?add-account"), "{out}");
    let out = t.settle();
    assert!(
        out.contains("@app-window setup height=241") && out.contains("Check the servers"),
        "{out}"
    );
    // Without an answer, it doesn't wait for long.
    start(&mut t, "!press 2 setup-back");
    let out = t.later(1);
    assert!(out.contains("@app-window setup height=270"), "{out}");
}

#[test]
fn a_password_that_is_wrong() {
    let mut t = Test::new();
    let out = t.send("@mail-account m:a1 state=login error=\"Wrong password\"");
    assert!(
        out.contains("Work: sign-in required") && out.contains("do-fix-a1"),
        "{out}"
    );
    let out = t.send("!press 0 do-fix-a1");
    assert!(
        out.contains("?account") && out.contains(".focus setup-password"),
        "{out}"
    );
    t.reply(
        "account",
        "id=a1 label=Work address=ana@example.org name=Ana login=ana imap-host=x smtp-host=y",
    );
    let out = t.send("!input 0 setup-password value=better !press 1 setup-next");
    // The focus isn't given to it again and again.
    assert!(!out.contains(".focus"), "{out}");
    assert!(
        out.contains("?set-password") && out.contains("password=better"),
        "{out}"
    );
}

#[test]
fn a_mail_without_a_password() {
    let mut t = Test::new();
    t.send("@mail-account m:a1 state=password");
    t.send("!select 0 rows selected=0");
    let out = t.reply(
        "message",
        "error=\"There is no password for this account.\"",
    );
    assert!(
        out.contains("do-here-fix-a1") && !out.contains("Try Again"),
        "{out}"
    );
    let out = t.send("!press 0 do-here-fix-a1");
    assert!(out.contains("+app-window setup"), "{out}");
    // It is read by itself once there is one.
    let out = t.send("@mail-account m:a1 state=ok");
    assert!(out.contains("?message") && out.contains("id=a1-1"), "{out}");
}

#[test]
fn a_mail_that_is_empty_again() {
    let mut t = Test::new();
    let (n, _) = t.writing();
    t.send(&format!("!input 0 c{n}-subject value=Tea"));
    t.later(1);
    t.send(&format!("!input 1 c{n}-subject value=\"\""));
    let out = t.send(&format!("!close 0 c{n}"));
    assert!(
        out.contains("?remove-draft") && out.contains("-app-window"),
        "{out}"
    );
}

#[test]
fn a_narrow_window() {
    let mut t = Test::new();
    let out = t.send("!resize 1 body width=400 height=700");
    assert!(out.contains("showing=sidebar"), "{out}");
    let out = t.send("!select 0 rows selected=0");
    assert!(out.contains("showing=content"), "{out}");
    let out = t.send("!back 0 nav");
    assert!(out.contains("showing=sidebar"), "{out}");
    // The toolbar has the title and the way back to the folders, and the field to search in is above the list.
    let out = t.send("!back 1 split");
    assert!(
        out.contains("@navigation-view split panes=sidebar"),
        "{out}"
    );
}

#[test]
fn swiping_a_message() {
    let mut t = Test::new();
    t.tea();
    let out = t.send("!press 0 rows action=archive index=1");
    assert!(
        out.contains("?move") && out.contains("ids=a1-2") && out.contains("role=archive"),
        "{out}"
    );
    // Neither is it opened, nor does the one that is open go away.
    assert!(!out.contains("?message"), "{out}");
    assert_eq!(t.0.open.as_ref().unwrap().id, "a1-1");
    let out = t.send("!press 1 rows action=read index=0");
    assert!(
        out.contains("?mark") && out.contains("flag=seen value=true"),
        "{out}"
    );
    let out = t.send("!press 2 rows action=delete index=0");
    assert!(out.contains("?delete") && out.contains("ids=a1-1"), "{out}");
    assert!(t.0.open.is_none());
    assert!(t.send("!refresh 0 rows").contains("?sync"));
}

#[test]
fn it_ends() {
    let mut t = Test::new();
    assert!(!t.0.commands(parse("!close 0 w").unwrap()));
}

#[test]
fn settings() {
    let mut t = Test::new();
    let out = t.send("!activate 0 menu-settings seat=c:s");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(!out.contains("parent="), "{out}");
    let out = t.send("!change 0 preference-in-pictures value=always");
    assert!(
        out.contains(".set preference-pictures value=always"),
        "{out}"
    );
    let out = t.reply_page();
    assert!(out.contains("remote-content"), "{out}");

    // Those of junk aren't loaded by themselves.
    t.send("!select 1 rows selected=0");
    let out = t.reply(
        "message",
        "id=a1-1 subject=Win from=x@example.net from-address=x@example.net role=junk \
         text=Win html=\"<b>Win</b>\" marks=\"\" warnings=\"\"",
    );
    assert!(
        out.contains("+web-view") && !out.contains("remote-content"),
        "{out}"
    );
    let page = format!("page-{}", t.0.open.as_ref().unwrap().number);
    t.send("!change 1 preference-pictures value=never");
    let out = t.send(&format!("!blocked 0 {page} pictures=3"));
    assert!(!out.contains("3 remote images"), "{out}");

    let out = t.send("!change 2 preference-conversations value=false");
    assert!(
        out.contains("?list") && !out.contains("view=inbox threads"),
        "{out}"
    );
    let out = t.send("!activate 1 menu-threads");
    assert!(
        out.contains(".set preference-conversations value=true"),
        "{out}"
    );
}

#[test]
fn settings_without_a_window() {
    let mut t = Test::closed();
    t.0.act("settings", "");
    assert!((t.1)().contains("+app-window preferences"));
    assert!(!t.0.is_over());
    t.0.commands(parse("!close 0 preferences").unwrap());
    assert!(t.0.is_over());
}

#[test]
fn folders_have_an_address() {
    let mut t = Test::new();
    for place in ["/flagged", "/drafts", "/outbox", "/inbox"] {
        assert!(t.0.go_to(place), "{place}");
        assert_eq!(t.0.route(), place);
    }
    assert!(!t.0.go_to("/folders/nothing"));
    assert!(!t.0.go_to("flagged"));
    assert_eq!(t.0.route(), "/inbox");
}
