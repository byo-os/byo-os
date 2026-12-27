use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(Keyring, Box<dyn Fn() -> String>);

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut keyring = Keyring::new(out, "app-byo-keyring".into());
        keyring.open();
        Self(keyring, Box::new(take))
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()));
        (self.1)()
    }

    /// Send something, and answer the request of that kind that comes then.
    fn answer(&mut self, text: &str, kind: &str, answer: &str) -> (String, String) {
        let asked = self.send(text);
        let start = format!("?{kind} ");
        let seq = asked.split(&start).nth(1).expect(&asked);
        let seq = seq.split(' ').next().unwrap().to_owned();
        let out = self.send(&format!(".{kind} {seq} {answer}"));
        (asked, out)
    }
}

const ENTRIES: &str = "count=2 ids=\"a1\\nb2\" titles=\"Bank\\nMail\" usernames=\"ana\\nbo\" \
                       urls=\"\\nhttps://x.org\" entry-groups=\"Money\\n\" codes=\"yes\\n\" \
                       issues=\"\\nweak\" groups=\"Money\\nMoney/Home\"";
const BANK: &str = "id=a1 title=Bank username=ana group=Money code password \
                    modified=\"2026-12-24T18:00\" fields=\"PIN\\nBranch=No%20%3D%201\"";

fn unlocked() -> Test {
    let mut t = Test::new();
    // It asks for the password once by itself.
    let out = t.send("+vaults p:all version=0 +vault p:v-a label=Mine order=0 locked");
    assert!(
        out.contains("?unlock 1 p:all vault=v-a parent=app-byo-keyring:w"),
        "{out}"
    );
    assert!(out.contains("“Mine” is locked"), "{out}");
    let out = t.send(".unlock 1 error=cancelled @vaults p:all version=1");
    assert!(
        !out.contains("?unlock") && !out.contains("notification"),
        "{out}"
    );
    assert!(t.send("!press 0 do-unlock").contains("?unlock"));
    let change = "+vault p:v-a label=Mine order=0 @vaults p:all version=2";
    let (_, out) = t.answer(change, "entries", ENTRIES);
    assert!(
        out.contains("count=2") && out.contains("Money › Home"),
        "{out}"
    );
    let out = t.send("!range 0 list first=0 last=20");
    assert!(
        out.contains("content=Bank") && out.contains("content=bo"),
        "{out}"
    );
    t
}

#[test]
fn seeing_and_copying() {
    let mut t = unlocked();
    let (_, out) = t.answer("!select 0 list selected=0", "entry", BANK);
    assert!(
        out.contains("content=PIN") && out.contains("content=\"No = 1\""),
        "{out}"
    );
    assert!(out.contains("••••") && out.contains("?code"), "{out}");
    let seq = t.0.next;
    let out = t.send(&format!(".code {seq} text=123456 left=12 period=30"));
    assert!(
        out.contains("content=\"123 456\"") && out.contains("content=\"12 s\""),
        "{out}"
    );
    assert!(t.0.tick(Instant::now()));
    let press = "!press 1 show-password";
    let (asked, out) = t.answer(press, "secret", "text=\"ab1!\"");
    assert!(asked.contains("vault=v-a id=a1 field=password"), "{asked}");
    let look = "content=\"ab1!\" class=\"text-sm text-fg w-full break-words\" spans=\"2-3 text-accent, 3-4";
    assert!(out.contains(look), "{out}");
    assert!(t.send(press).contains("••••"));
    let (asked, out) = t.answer("!press 2 copy-0 seat=c:s", "copy", "seconds=30");
    assert!(asked.contains("field=PIN seat=c:s"), "{asked}");
    assert!(out.contains("label=Copied"), "{out}");
    t.0.tick(Instant::now() + COPIED);
    assert!(!(t.1)().contains("Copied"));

    // Nothing stays when it is locked.
    let out = t.send("@vault p:v-a locked @vaults p:all version=3");
    assert!(
        out.contains("is locked") && !out.contains("?unlock"),
        "{out}"
    );
    assert!(t.0.entries.is_empty() && t.0.details.is_none() && t.0.code.is_none());
}

#[test]
fn changing() {
    let mut t = unlocked();
    t.answer("!select 0 list selected=0", "entry", BANK);
    let out = t.send("!press 0 do-edit");
    assert_eq!(out.matches("?secret").count(), 3, "{out}");
    // Nothing can be saved until all is there.
    assert!(!t.send("!press 1 do-save").contains("?put"));
    let last = t.0.next;
    let (password, otp, pin) = (last - 2, last - 1, last);
    t.send(&format!(
        ".secret {password} text=old .secret {otp} text=GEZDGNBV .secret {pin} text=12"
    ));
    let (_, out) = t.answer("!press 2 do-generate", "generate", "text=new");
    assert!(out.contains("value=new"), "{out}");
    let out = t.send("!input 0 in-title value=Bänk !input 1 xname-0 value=Code !press 3 do-field");
    // What someone types doesn't come back.
    assert!(
        !out.contains("Bänk") && out.contains(".focus xname-2"),
        "{out}"
    );
    // It isn't lost if someone chooses something else.
    let out = t.send("!select 1 list selected=1 !press 9 do-new");
    assert!(
        out.contains(".select list selected=0") && out.contains("isn’t saved"),
        "{out}"
    );
    assert!(t.0.form.is_some());
    t.send("!input 2 xname-2 value=\"a=b\" !input 3 xval-2 value=c !press 4 xdel-1");
    let (asked, _) = t.answer("!press 5 do-save", "put", "id=a1");
    for part in [
        "vault=v-a",
        "title=Bänk",
        "password=new",
        "otp=GEZDGNBV",
        "id=a1",
        "fields=\"a%3Db=c\"",
        "secrets=\"Code=12\"",
        "without=\"PIN\\nBranch\"",
    ] {
        assert!(asked.contains(part), "{part} isn't in {asked}");
    }
    assert!(t.0.form.is_none());
}

#[test]
fn what_is_shown() {
    let mut t = unlocked();
    let out = t.send("!change 0 filter value=codes");
    assert!(out.contains("count=1") && out.contains("?entries"), "{out}");
    let out = t.send("!change 1 filter value=\"in Money\"");
    assert!(out.contains("group=Money"), "{out}");
    assert!(t.send("!input 0 find value=ba").contains("text=ba"));
    // Only websites are opened.
    let mail = "id=b2 title=Mail url=\"file:///etc\" fields=\"\"";
    t.send("!change 2 filter value=all +opener a:o");
    t.answer("!select 1 list selected=1", "entry", mail);
    assert!(!t.send("!press 0 do-open").contains("?open"));
    let mail = "id=b2 title=Mail url=x.org fields=\"\"";
    t.answer("@vaults p:all version=9", "entry", mail);
    assert!(t.send("!press 1 do-open").contains("a:o url=https://x.org"));
}

#[test]
fn without_a_file() {
    let mut t = Test::new();
    let out = t.send("+vaults p:all version=0");
    assert!(out.contains("One password for all the others"), "{out}");
    let (asked, _) = t.answer("!press 0 do-vault", "create", "vault=v-Passwords");
    assert!(
        asked.contains("label=Passwords parent=app-byo-keyring:w"),
        "{asked}"
    );
    let out = t.send("+vault p:v-Passwords label=Passwords order=0 @vaults p:all version=1");
    assert!(
        out.contains("Nothing here yet") && !out.contains("?unlock"),
        "{out}"
    );
    let out = t.send("!select 0 ask paths=\"/a/b.csv\"");
    assert!(!out.contains("?import"), "{out}");
    t.send("!press 1 do-import");
    let out = t.send("!select 1 ask paths=\"/a/b.csv\"");
    assert!(
        out.contains("?import") && out.contains("path=\"/a/b.csv\""),
        "{out}"
    );
}

#[test]
fn settings() {
    let mut t = unlocked();
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    t.send("!change 0 preference-in-length value=32 !change 1 preference-in-readable checked=true");
    t.send("!close 0 preferences !activate 1 menu-new");
    let out = t.send("!press 1 do-generate");
    assert!(out.contains("length=32 symbols=true readable"), "{out}");
}

#[test]
fn what_was_deleted_comes_back() {
    let mut t = unlocked();
    assert!(t.send("!activate 0 menu-undo").contains("handled=false"));
    t.answer("!select 0 list selected=0", "entry", BANK);
    let (asked, out) = t.answer("!press 0 do-delete", "remove", "");
    assert!(asked.contains("vault=v-a id=a1"), "{asked}");
    assert!(out.contains("label=\"Undo deletion\""), "{out}");
    t.answer("!select 1 list selected=1", "entry", "id=b2 title=Mail");
    t.answer("!press 1 do-delete", "remove", "");
    assert_eq!(t.0.undo, ["a1", "b2"]);
    // It is about the text in a field.
    let key = "body key=z mod-ctrl";
    let out = t.send(&format!("!keydown 0 {key} target=find"));
    assert!(!out.contains("?restore"), "{out}");
    let undo = format!("!keydown 1 {key} target=list");
    let (asked, _) = t.answer(&undo, "restore", "");
    assert!(asked.contains("id=b2"), "{asked}");
    assert_eq!(t.0.chosen.as_deref(), Some("b2"));
    let (asked, _) = t.answer("!activate 1 menu-undo", "restore", "");
    assert!(asked.contains("id=a1"), "{asked}");
    let (asked, _) = t.answer("!activate 2 menu-redo", "remove", "");
    assert!(asked.contains("id=a1"), "{asked}");
    assert_eq!((t.0.undo.len(), t.0.redo.len()), (1, 1));
    // Nothing of it stays when it is locked.
    t.send("@vault p:v-a locked @vaults p:all version=3");
    assert!(t.0.undo.is_empty() && t.0.redo.is_empty());
}

#[test]
fn for_good_only_after_a_question() {
    let mut t = unlocked();
    t.answer(
        "!select 0 list selected=0",
        "entry",
        &format!("{BANK} removed"),
    );
    let out = t.send("!press 0 do-delete");
    assert!(
        out.contains("+alert sure") && !out.contains("?remove"),
        "{out}"
    );
    let out = t.send("!press 1 sure button=cancel");
    assert!(
        out.contains("-alert sure") && !out.contains("?remove"),
        "{out}"
    );
    t.send("!press 2 do-delete");
    t.answer("!press 3 sure button=delete", "remove", "final");
    assert!(t.0.undo.is_empty());
}

#[test]
fn only_websites_are_shared() {
    let mut t = unlocked();
    t.answer("!select 0 list selected=0", "entry", BANK);
    assert!(!t.send("!press 0 do-share").contains("+share"));
    t.send("!select 1 list selected=1");
    let out = t.send("!pointerdown 0 list-box button=2 target=item-1 client-x=1 client-y=2");
    assert!(out.contains("+menu-item pop-share"), "{out}");
    let out = t.send("!activate 0 pop-share seat=c:s !close 0 popup");
    let share = "+share share parent=w url=https://x.org seat=c:s";
    assert!(out.contains(share), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    assert_eq!(without_user("https://a:b@x.org/@c"), "https://x.org/@c");
    assert_eq!(without_user("http://x.org?a"), "http://x.org?a");
}
