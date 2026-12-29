use byo_kit::out::test_out;

use super::*;

const NOW: i64 = 1_800_000_000;
const WORDS: &str = "abandon ability able about above absent absorb abstract absurd abuse access accident \
                     account accuse achieve acid acoustic acquire across act action actor actress actual";

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    events: u64,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        // Each test has its own.
        let test = std::thread::current()
            .name()
            .unwrap_or("main")
            .replace("::", "-");
        let folder = format!("byo-devices-{}-{test}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let mut test = Self {
            app: App::new(out, folder),
            take: Box::new(take),
            events: 0,
        };
        test.app.now = NOW;
        test.app.show();
        test
    }

    /// With an account, some devices and people
    fn ready() -> Self {
        let mut test = Self::new();
        test.send(
            "+opener apps:opener +contacts contacts:all version=1
             +link-account devices:account state=ready name=Ana recovery=devices
             +linked-device devices:here name=Laptop kind=laptop own this state=online
             +linked-device devices:phone name=Phone kind=phone own state=online way=local rtt=4 services=\"send ring\"
             +linked-device devices:nas name=Attic kind=server own state=offline seen=1799999700 services=\"send shell\"
             +linked-device devices:bobs name=\"Bob’s Tablet\" kind=tablet person=devices:bob state=online services=\"send screen\"
             +linked-group devices:choir name=Choir kind=list
             +linked-person devices:bob name=Bob groups=friends state=accepted
             +linked-person devices:eve name=Eve state=asks",
        );
        test
    }

    /// In a family as an organizer, with an adult and a child
    fn family() -> Self {
        let mut test = Self::ready();
        test.send(
            "+linked-group devices:lee name=Lee kind=family shared role=organizer state=member
             +linked-person devices:ben name=Ben state=accepted
             +group-member devices:m0 group=devices:lee person=devices:me name=Ana own role=organizer state=member
             +group-member devices:m1 group=devices:lee person=devices:ben name=Ben role=child state=member
             +group-member devices:m2 group=devices:lee person=devices:bob name=Bob role=adult state=member by=devices:ben",
        );
        test
    }

    fn send(&mut self, payload: &str) -> bool {
        self.app.commands(byo::parser::parse(payload).unwrap())
    }

    /// An event for something with this ID
    fn event(&mut self, kind: &str, rest: &str) {
        self.events += 1;
        let event = format!("!{kind} {} {rest}", self.events);
        assert!(self.send(&event), "it has ended after {event}");
    }

    fn press(&mut self, id: &str) {
        self.event("press", id);
    }

    #[track_caller]
    fn has(&self, all: &[&str]) -> String {
        let out = (self.take)();
        for one in all {
            assert!(out.contains(one), "no {one} in {out}");
        }
        out
    }

    /// The number of the last request of a kind
    #[track_caller]
    fn seq(out: &str, kind: &str) -> u64 {
        let start = format!("?{kind} ");
        let (_, rest) = out.rsplit_once(&start).expect("a request");
        rest.split(' ').next().unwrap().parse().unwrap()
    }

    /// Answer the last request of a kind, which has to have these in it.
    #[track_caller]
    fn answer(&mut self, kind: &str, has: &[&str], props: &str) {
        let seq = Self::seq(&self.has(has), kind);
        self.send(&format!(".{kind} {seq} {props}"));
    }

    fn go(&mut self, place: Place) {
        let at = (0..50).find(|at| draw::place_at(&self.app, *at).as_ref() == Some(&place));
        let at = at.expect("it is in the sidebar");
        self.event("select", &format!("places selected={at}"));
        assert_eq!(self.app.place, place);
    }
}

#[test]
fn nothing_yet() {
    let mut test = Test::new();
    test.has(&["isn’t running", "+app-window w "]);
    test.send("+link-account devices:account state=none");
    test.has(&[
        "Connect Your Devices",
        "Connect a Device…",
        "Connect with a Person…",
    ]);
    assert!(!test.app.act("delete-account", ""));
    test.send("@link-account devices:account state=removed");
    test.has(&["This Device Was Removed"]);
}

#[test]
fn a_new_account() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-setup");
    test.has(&[
        "+app-window sheet ",
        "+text-field in-name",
        ".focus in-name",
    ]);
    // Without a name, there is nothing to do.
    test.press("sheet-next");
    assert!(!(test.take)().contains("?create-account"));
    test.event("input", "in-name value=Ana");
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "error=busy");
    test.has(&["The other device is busy"]);
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "");
    let out = test.has(&["This Device Is Ready", "Add Device…"]);
    // That is all. Nobody has to write anything down.
    let sheet = out.rsplit("+text sheet-title").next().unwrap();
    assert!(
        !sheet.contains("ecovery") && !sheet.contains("lose"),
        "{sheet}"
    );
    test.press("sheet-add");
    test.has(&["?invite ", "purpose=device"]);
}

#[test]
fn a_recovery_kit() {
    let mut test = Test::ready();
    test.go(Place::BackIn);
    test.has(&["Your other devices can add a new one", "Nobody chosen"]);
    let kit = format!("text=byo1:kit words=\"{WORDS}\"");
    test.press("go-print-kit");
    test.answer("recovery-kit", &["?recovery-kit "], &kit);
    let out = test.has(&["+print-dialog print path="]);
    // It is only on the page.
    assert!(!out.contains("abandon"), "{out}");
    let page = test.app.folder.join("recovery-kit.pdf");
    assert!(page.exists());
    test.event("print", "print");
    test.has(&["-print-dialog print"]);
    assert!(!page.exists());

    test.press("go-save-kit");
    test.answer("recovery-kit", &[], &kit);
    test.has(&["+file-dialog save mode=save"]);
    let saved = test.app.folder.join("saved.pdf");
    test.event("select", &format!("save paths=\"{}\"", saved.display()));
    test.has(&["-file-dialog save"]);

    // With that, one gets back in on a new device.
    let mut new = Test::new();
    new.send("+link-account devices:account state=none");
    new.press("go-recover");
    new.has(&[
        "With Another Device",
        "With a Trusted Person",
        "With a Recovery Kit",
    ]);
    new.press("sheet-back-kit");
    new.press("sheet-open");
    new.has(&["+file-dialog kit mode=open"]);
    new.event("select", &format!("kit paths=\"{}\"", saved.display()));
    new.answer(
        "recover",
        &["-file-dialog kit", &format!("words=\"{WORDS}\"")],
        "error=offline",
    );
    new.has(&["can’t be reached"]);
    new.event(
        "input",
        &format!("in-kit value=\"{}\"", WORDS.to_uppercase()),
    );
    new.press("sheet-next");
    new.answer("recover", &["words=\"abandon ability"], "");
    new.has(&["-app-window sheet"]);
    std::fs::remove_file(&saved).unwrap();
    let _ = std::fs::remove_dir(&test.app.folder);
}

#[test]
fn a_kit_that_makes_no_sense() {
    let mut test = Test::ready();
    test.app.act("save-kit", "");
    test.answer("recovery-kit", &[], "words=\"one two\"");
    test.has(&["Can’t make a recovery kit"]);
    assert!(test.app.paper.is_none());
    // Whoever canceled it knows.
    test.app.act("save-kit", "");
    test.answer("recovery-kit", &[], "error=cancelled");
    assert!(!(test.take)().contains("+alert"));
}

#[test]
fn trusted_people() {
    let mut test = Test::ready();
    test.send("@link-account devices:account recovery=none -linked-device devices:phone -linked-device devices:nas");
    test.has(&[
        "If you lose this device, you can’t get back in",
        "Choose a Person…",
    ]);
    test.press("go-trust");
    // Those who only ask to be connected aren't there.
    let out = test.has(&["could take over your account", "+button trust-0"]);
    assert!(!out.contains("+button trust-1"), "{out}");
    test.press("trust-0");
    test.has(&["?trust ", "person=bob", "-app-window sheet"]);
    test.send("@linked-person devices:bob trusted @link-account devices:account recovery=people");
    let out = test.has(&["Bob can help you."]);
    assert!(!out.contains("+form-group risk"), "{out}");
    test.go(Place::BackIn);
    test.has(&["You only have this device", "one person isn’t enough"]);
    test.press("distrust-0");
    test.has(&[".distrust devices:link person=bob"]);
}

#[test]
fn back_in_with_a_trusted_person() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-recover");
    test.press("sheet-back-person");
    test.answer("recover", &["?recover "], "digits=482915");
    test.has(&["482 915", "it can take 3 days"]);
    test.send("@link-account devices:account state=ready");
    test.has(&["-app-window sheet"]);
}

#[test]
fn helping_someone() {
    let mut test = Test::ready();
    test.send("@linked-person devices:bob recovering");
    test.has(&["Needs help"]);
    test.go(Place::Person("bob".into()));
    test.press("go-help");
    test.has(&["Is This “Bob”?", "Call them on a number that you know"]);
    test.event("input", "in-digits value=\"482 91\"");
    test.press("sheet-next");
    assert!(!(test.take)().contains("?help-recover"));
    test.event("input", "in-digits value=\"482 915\"");
    test.press("sheet-next");
    test.answer("help-recover", &["person=bob digits=482915"], "error=wrong");
    test.has(&["This code is incorrect"]);
    test.press("sheet-next");
    test.answer("help-recover", &[], "");
    test.has(&["-app-window sheet", "You’ve helped “Bob”"]);
}

#[test]
fn someone_else_wants_in() {
    let mut test = Test::ready();
    assert!(!test.app.act("refuse", ""));
    test.send("@link-account devices:account recovering");
    test.has(&["A new device wants to get in to your account"]);
    test.press("go-refuse");
    test.event("press", "ask button=yes");
    test.has(&["?refuse-recover "]);
}

#[test]
fn signing_in() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-recover");
    test.has(&["With Email and Password", "Sign In…"]);
    test.press("sheet-back-password");
    test.has(&[
        "+text-field in-password",
        "purpose=password",
        ".focus in-address",
    ]);
    test.event("input", "in-address value=ana@example.org");
    test.press("sheet-next");
    assert!(!(test.take)().contains("?sign-in"));
    test.event("input", "in-password value=\"correct horse\"");
    // Nothing of ours ever has it in a log.
    let sheet = format!("{:?}", test.app.sheet);
    assert!(
        sheet.contains("Secret") && !sheet.contains("horse"),
        "{sheet}"
    );
    test.press("sheet-next");
    let has = ["address=ana@example.org password=\"correct horse\""];
    test.answer("sign-in", &has, "error=wrong-password");
    test.has(&["The address or password is incorrect"]);
    test.press("sheet-next");
    test.answer("sign-in", &[], "digits=482915");
    test.has(&[
        "Approve This on Another Device",
        "482 915",
        "I Don’t Have My Other Devices",
    ]);

    test.press("sheet-no-devices");
    test.answer("recover", &["way=password"], "");
    test.has(&["Check Your Email", ".focus in-mail-code"]);
    test.event("input", "in-mail-code value=\"123 456\"");
    test.press("sheet-next");
    test.answer("sign-in-code", &["code=123456"], "error=expired");
    test.has(&["The code has expired. Sign in again."]);
    test.press("sheet-next");
    let wait = NOW + 86_400;
    test.answer("sign-in-code", &[], &format!("wait={wait}"));
    test.has(&["Almost There", "so this takes a day"]);
    test.press("sheet-cancel");
    test.send(&format!("@link-account devices:account wait={wait}"));
    test.has(&["You Can Use Your Account From", "Use Another Way…"]);
}

#[test]
fn another_device_approves() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.app.act("recover", "");
    test.press("sheet-back-password");
    test.event("input", "in-address value=ana@example.org");
    test.event("input", "in-password value=x");
    test.press("sheet-next");
    test.answer("sign-in", &[], "digits=482915");
    test.send("@link-account devices:account state=ready");
    test.has(&["-app-window sheet"]);
}

#[test]
fn numbers_after_signing_in() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.app.act("recover", "");
    test.press("sheet-back-password");
    test.event("input", "in-address value=ana@example.org");
    test.event("input", "in-password value=x");
    test.press("sheet-next");
    test.answer("sign-in", &[], "waiting invite=i1");
    let out = test.has(&[
        "choose this one below Requests",
        "Waiting for the other device…",
    ]);
    assert!(!out.contains("Numbers Match"), "{out}");
    test.send(
        "+link-invite devices:i1 purpose=device way=near state=compare digits=482915 name=Ana",
    );
    test.has(&["482 915", "Numbers Match"]);
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i1", "Confirm on the other device."]);
    test.send("@link-invite devices:i1 state=failed error=expired");
    test.has(&["Nobody has approved this in time."]);
    test.press("sheet-cancel");
    test.has(&["-app-window sheet"]);
}

#[test]
fn an_answer_for_a_sheet_that_is_gone() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.app.act("recover", "");
    test.press("sheet-back-password");
    test.event("input", "in-address value=ana@example.org");
    test.event("input", "in-password value=x");
    test.press("sheet-next");
    let out = (test.take)();
    let seq = Test::seq(&out, "sign-in");
    test.press("sheet-cancel");
    test.app.act("setup", "");
    (test.take)();
    test.send(&format!(".sign-in {seq} digits=482915"));
    let out = (test.take)();
    assert!(!out.contains("482"), "{out}");
    assert!(matches!(test.app.sheet, Some(Sheet::Name { .. })));
}

#[test]
fn a_password_for_getting_back_in() {
    let mut test = Test::ready();
    test.go(Place::BackIn);
    // Only if the server can do it
    assert!(!(test.take)().contains("+button go-password"));
    test.send("@link-account devices:account passwords");
    test.has(&["+button go-password", "could try to guess the password"]);
    test.press("go-password");
    test.event("input", "in-email value=ana@example.org");
    test.event("input", "in-password value=longenough");
    test.event("input", "in-again value=longenouhg");
    test.has(&["The passwords are different."]);
    test.press("sheet-next");
    assert!(!(test.take)().contains("?set-password"));
    test.event("input", "in-again value=longenough");
    test.press("sheet-next");
    let has = ["email=ana@example.org password=longenough"];
    test.answer("set-password", &has, "error=weak");
    test.has(&["This password is too easy to guess"]);
    test.press("sheet-next");
    test.answer("set-password", &[], "");
    test.has(&["-app-window sheet"]);
    let account =
        "@link-account devices:account email=ana@example.org recovery=\"devices password\"";
    test.send(account);
    test.has(&["label=ana@example.org"]);
    test.press("go-forget-password");
    test.event("press", "ask button=yes");
    test.has(&[".forget-password devices:link"]);
}

#[test]
fn a_passphrase_for_remote_access() {
    let mut test = Test::ready();
    test.go(Place::Remote);
    let out = test.has(&["Passphrase for remote access", "label=Set…"]);
    assert!(!out.contains("+select passphrase-when"), "{out}");
    test.press("go-passphrase");
    // The service asks for it.
    let out = test.has(&["?set-passphrase "]);
    assert!(!out.contains("+text-field"), "{out}");
    test.send("@link-account devices:account passphrase passphrase-when=month");
    test.has(&["+select passphrase-when", "value=month"]);
    test.event("change", "passphrase-when value=always");
    test.has(&["?remote-access ", "ask=always"]);
    test.event("change", "passphrase-when value=never");
    assert!(!(test.take)().contains("?remote-access"));
    test.event("change", "lock-backups checked=true");
    let out = test.has(&["nobody can open your backups any more"]);
    assert!(!out.contains("?remote-access"), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?remote-access ", "backups=true"]);
    test.press("go-forget-passphrase");
    test.event("press", "ask button=yes");
    test.has(&[".forget-passphrase devices:link"]);
}

#[test]
fn a_device_that_nobody_has_confirmed() {
    let mut test = Test::ready();
    test.send(
        "+linked-device devices:new name=\"New Laptop\" own state=online unconfirmed joined=password services=\"send\"",
    );
    test.has(&[
        "Not confirmed",
        "“New Laptop” got in with email and password",
    ]);
    test.press("go-review");
    assert_eq!(test.app.place, Place::Device("new".into()));
    let out = test.has(&[
        "Confirm This Device…",
        "Remove This Device…",
        "variant=danger",
    ]);
    assert!(
        !out.contains("?grants") && !out.contains("+view actions"),
        "{out}"
    );
    assert!(!draw::can(&test.app, "send"));
    test.press("go-confirm-device");
    test.has(&["?confirm-device ", "device=new"]);
    test.send("@linked-device devices:new ~unconfirmed");
    test.has(&["?grants ", "to=device:new"]);
    // On the new one, others are missing.
    test.send("@linked-device devices:nas not-rejoined");
    test.go(Place::This);
    test.has(&["“Attic” hasn’t rejoined", "Confirm it there."]);
}

#[test]
fn someone_whose_account_was_recovered() {
    let mut test = Test::ready();
    test.send("@linked-person devices:bob recovered");
    test.has(&["detail=Recovered"]);
    test.go(Place::Person("bob".into()));
    test.has(&[
        "The account of “Bob” was recovered",
        "Compare the numbers with “Bob” again",
    ]);
    test.press("go-compare");
    test.has(&["?invite ", "way=compare"]);
    // Until that was done
    test.send("@linked-person devices:bob verified");
    assert!(!(test.take)().contains("+form-group was-recovered"));
}

#[test]
fn a_new_family() {
    let mut test = Test::ready();
    test.go(Place::NoFamily);
    test.press("go-family");
    test.event("input", "in-name value=Lee");
    test.press("sheet-next");
    test.answer(
        "create-group",
        &["kind=family name=Lee"],
        "group=devices:lee",
    );
    test.has(&[
        "Invite to Family",
        "+button pick-0",
        "Set Up a Child’s Device…",
    ]);
    test.send("+linked-group devices:lee name=Lee kind=family shared role=organizer state=member");
    test.press("pick-0");
    test.has(&["Invite “Bob” as:", "sheet-as-organizer", "sheet-as-child"]);
    test.press("sheet-as-adult");
    test.answer("invite-member", &["group=lee person=bob role=adult"], "");
    test.has(&["-app-window sheet"]);
    assert!(!draw::can(&test.app, "family"));
}

#[test]
fn members_and_roles() {
    let mut test = Test::family();
    test.go(Place::Group("lee".into()));
    test.has(&[
        "Everyone sees the same members",
        "Verified by Ben",
        "Make another adult an organizer",
        "To leave, make someone else an organizer first.",
    ]);
    // Ben is the first one, and has to agree to some things.
    test.event("change", "role-0 value=adult");
    test.has(&["?role ", "group=lee person=ben role=adult"]);
    test.event("change", "role-1 value=organizer");
    let out = test.has(&["Make “Bob” an organizer of the family?"]);
    assert!(!out.contains("?role "), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?role ", "person=bob role=organizer"]);
    test.press("expel-1");
    test.event("press", "ask button=yes");
    test.has(&["?remove-member ", "group=lee person=bob"]);
    assert!(!test.app.act("leave-group", ""));
    test.send("@group-member devices:m2 role=organizer");
    test.press("go-leave-group");
    test.event("press", "ask button=yes");
    test.has(&["?leave-group ", "group=lee"]);
    // Others can't change anything.
    test.send("@linked-group devices:lee role=adult");
    (test.take)();
    test.event("change", "role-0 value=adult");
    test.press("expel-0");
    let out = (test.take)();
    assert!(!out.contains("?role") && !out.contains("+alert"), "{out}");
}

#[test]
fn an_invitation() {
    let mut test = Test::ready();
    test.send(
        "+linked-group devices:lee name=Lee kind=family shared role=child state=invited by=devices:bob
         +group-member devices:m1 group=devices:lee person=devices:bob name=Bob role=organizer state=member",
    );
    test.has(&["label=Requests", "detail=Invitation"]);
    test.go(Place::Group("lee".into()));
    let out = test.has(&[
        "Bob invites you to the family “Lee” as a child",
        "Everyone sees the same members",
        "you need one of them to leave",
        "label=Decline",
    ]);
    assert!(!out.contains("?grants"), "{out}");
    test.press("go-join-group");
    test.has(&["?join-group ", "group=lee"]);
    test.send("@linked-group devices:lee state=member");
    test.has(&["to=group:lee"]);
    test.go(Place::Rules);
    test.has(&["Adults who decide", "Ask an adult"]);
}

#[test]
fn different_for_children() {
    let mut test = Test::family();
    test.go(Place::Group("lee".into()));
    let out = (test.take)();
    let last = Test::seq(&out, "grants");
    assert!(out.contains("to=group:lee/child"), "{out}");
    let print = r#"grants='[{"feature":"print","answer":"ask","from":"group:lee"}]'"#;
    test.send(&format!(
        ".grants {} {print} .grants {last} grants='[]'",
        last - 1
    ));
    test.has(&[
        "What members can do on my devices",
        "Different for Children…",
    ]);
    test.press("go-children");
    test.has(&["+segmented who", "value=children"]);
    test.event("change", "grant-print value=never");
    test.has(&["?grant ", "to=group:lee/child feature=print answer=never"]);
    test.event("change", "who value=members");
    test.event("change", "grant-print value=never");
    test.has(&["?grant ", "to=group:lee feature=print answer=never"]);
}

#[test]
fn deciding_for_a_child() {
    let mut test = Test::family();
    test.send("+group-question devices:q1 group=devices:lee child=devices:ben what=people about=\"Mia Chen\"");
    test.has(&["detail=\"Asks you\""]);
    test.event("open", "main url=byo-devices:q1");
    test.has(&["“Ben” wants to add “Mia Chen”"]);
    test.press("go-allow");
    test.has(&["?answer-child ", "question=q1 allow=true"]);
    test.send("@group-question devices:q1 what=fly");
    assert!(!test.app.act("allow", ""));
    test.press("go-deny");
    test.has(&["question=q1 allow=false"]);

    test.go(Place::Person("ben".into()));
    test.send(&format!(
        "+child-limit devices:l1 child=devices:ben what=people answer=always
         +child-decision devices:d1 child=devices:ben what=people about=Mia allow by=devices:bob time={}",
        NOW - 7200
    ));
    test.has(&["What “Ben” can do", "Allowed by Bob, 2 hours ago."]);
    test.event("change", "limit-people value=never");
    test.has(&["?limit ", "child=ben what=people answer=never"]);
    test.event("change", "limit-fly value=always");
    test.go(Place::Person("bob".into()));
    test.event("change", "limit-people value=never");
    assert!(!(test.take)().contains("?limit"));
}

#[test]
fn the_device_of_a_child() {
    let mut test = Test::family();
    test.go(Place::Group("lee".into()));
    test.press("go-child-device");
    test.event("input", "in-name value=Eli");
    test.press("sheet-next");
    test.answer(
        "invite",
        &["purpose=child", "group=lee name=Eli"],
        "invite=c1",
    );
    test.send("+link-invite devices:c1 purpose=child state=asks name=Tablet");
    test.has(&["Set up “Tablet” for “Eli”?", "can get around these rules"]);

    let mut new = Test::new();
    new.send("+link-account devices:account state=none");
    new.press("go-join-child");
    new.event("input", "in-code value=7421-guitar-orbit");
    new.press("sheet-next");
    new.answer("join", &["purpose=child"], "invite=c1");
    new.send("+link-invite devices:c1 purpose=child state=asks name=Laptop");
    new.has(&[
        "Set up this device for a child?",
        "is an adult in your family",
    ]);
    new.press("sheet-yes");
    let out = new.has(&["?confirm ", "An adult has to confirm this on their device."]);
    assert!(!out.contains("manage="), "{out}");
}

#[test]
fn getting_help() {
    let mut test = Test::ready();
    test.app.act("get-help", "");
    test.has(&[
        "+segmented help-kind",
        "+button helper-0",
        "Show Short Code",
    ]);
    test.event("change", "help-kind value=control");
    test.press("helper-0");
    test.answer("get-help", &["person=bob control=true"], "error=offline");
    test.has(&["can’t be reached"]);
    test.press("sheet-help-code");
    let until = NOW + 300;
    let answer = format!("code=7421-guitar-orbit until={until}");
    test.answer("get-help", &["way=code control=true"], &answer);
    test.has(&["7421-guitar-orbit", "Expires in 5:00"]);
    test.press("sheet-cancel");
    test.send("+help-session devices:h1 name=Sam state=active control");
    test.has(&["Sees and controls this device"]);
    test.send("@help-session devices:h1 elevated");
    test.has(&["Can make administrator changes"]);
    test.press("stop-help-0");
    test.has(&["?end-help ", "session=h1"]);

    test.app.act("help-someone", "");
    test.event("input", "in-help-code value=\"7421 Guitar orbit\"");
    test.press("sheet-next");
    test.answer("give-help", &["code=7421-guitar-orbit"], "");
    test.has(&["-app-window sheet"]);
}

#[test]
fn who_manages_this_device() {
    let mut test = Test::ready();
    test.go(Place::Management);
    let log = r#"log='[{"who":"Sam","time":1799992800,"did":["Restarted"]}]'"#;
    test.answer("management-log", &["Nobody", "only-people=here"], log);
    test.has(&["label=Sam", "note=Restarted", "2 hours ago"]);
    test.press("go-allow-management");
    // Own devices are first: Attic, then Phone. Eve isn't connected yet.
    let out = test.has(&["+button manager-2", "only-people=here"]);
    assert!(!out.contains("+button manager-3"), "{out}");
    test.press("manager-2");
    test.answer("allow-management", &["to=person:bob"], "");
    test.has(&["-app-window sheet"]);
    test.send("+link-manager devices:m1 to=person:bob name=Bob");
    test.has(&["?management-log ", "+button forbid-0"]);
    test.press("forbid-0");
    test.has(&["to manage this device any more?", "only-people=here"]);
    test.event("press", "ask button=yes");
    test.has(&["?forbid-management ", "to=person:bob"]);
    test.press("go-setup-code");
    test.event("input", "in-setup-code value=abc-def");
    test.press("sheet-next");
    test.has(&["?allow-management ", "code=abc-def"]);
    test.go(Place::This);
    test.has(&["Others can manage this device"]);
    // It isn't one of the ordinary things that one allows.
    assert!(features::find("manage").is_none());
}

#[test]
fn managing_other_devices() {
    let mut test = Test::ready();
    test.send(
        "+linked-group devices:office name=Office kind=team shared role=administrator state=member
         +group-member devices:g1 group=devices:office person=devices:bob name=Bob role=member state=member
         @linked-device devices:bobs manage=\"status restart\"
         +linked-device devices:desk name=Desk person=devices:bob state=online manage=\"status restart install\"",
    );
    test.go(Place::Group("office".into()));
    // Bob’s Tablet is before it.
    test.press("show-1");
    assert_eq!(test.app.place, Place::Device("desk".into()));
    let out = test.has(&["You can manage this device", "+button go-task-restart"]);
    assert!(!out.contains("go-task-lock"), "{out}");
    assert!(!test.app.act("task-lock", ""));
    test.press("go-task-status");
    test.answer(
        "manage",
        &["device=desk task=status"],
        "text=\"Up 3 days\\nNo updates\"",
    );
    test.has(&["Up 3 days"]);
    test.press("sheet-cancel");
    test.press("go-task-install");
    test.event("press", "ask button=yes value=\"\" text=inkscape");
    test.has(&["?manage "]);

    test.go(Place::Group("office".into()));
    test.has(&["Devices that you manage", "Create Setup Code…"]);
    assert!(!draw::can(&test.app, "task-restart"));
    test.event("change", "managed-0 checked=true");
    test.event("change", "managed-1 checked=true");
    // Only one of them can do that.
    assert!(!draw::can(&test.app, "task-install"));
    (test.take)();
    test.press("go-task-restart");
    let out = test.has(&["Restart 2 devices?"]);
    assert!(!out.contains("?manage "), "{out}");
    test.event("press", "ask button=yes");
    test.answer(
        "manage",
        &["device=bobs task=restart", "device=desk task=restart"],
        "error=not-managed",
    );
    test.has(&["doesn’t allow you to manage it"]);
    test.press("sheet-cancel");
    test.press("go-team-code");
    test.answer("setup-code", &["group=office"], "code=abc-def");
    test.has(&["abc-def"]);
}

#[test]
fn two_devices_without_an_account() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.has(&["Connect a Device…"]);
    test.press("go-join");
    let sheet = test.has(&["?invite ", "purpose=device"]);
    assert!(!sheet.contains("account"), "{sheet}");
    test.event("close", "sheet");

    // It was made without asking for a name, which a person has to see.
    test.send("+link-account devices:account state=ready");
    test.app.act("add-person", "");
    test.event("input", "in-name value=Ana");
    test.press("sheet-next");
    test.answer("rename-account", &["name=Ana"], "");
    test.has(&["?invite ", "purpose=person"]);
}

#[test]
fn two_new_devices() {
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-join");
    test.answer("invite", &["purpose=device"], "invite=i1");
    test.send("+link-invite devices:i1 purpose=device way=text text=byo1:x state=waiting");
    test.send("@link-invite devices:i1 state=name found name=Desk");
    test.has(&[
        "Your Name",
        "+text-field in-name",
        ".focus in-name",
        "This is your first device.",
    ]);
    test.press("sheet-next");
    assert!(!(test.take)().contains("?create-account"));
    test.event("input", "in-name value=Ana");
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "error=name");
    test.has(&["This name can’t be used"]);
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "");
    test.send("@link-account devices:account state=ready name=Ana @link-invite devices:i1 state=asks ~found");
    let out = test.has(&["Add “Desk” to your devices?"]);
    // It is still the same sheet and the same code.
    assert!(
        !out.contains("?invite ") && !out.contains("?cancel "),
        "{out}"
    );
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i1", "Confirm on the other device."]);

    // On the other one
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-join");
    test.event("change", "pair-way value=enter");
    test.event("input", "in-code value=7421-guitar-orbit");
    test.press("sheet-next");
    test.answer("join", &["purpose=device"], "invite=i4");
    test.send("+link-invite devices:i4 purpose=device way=code state=name name=Laptop");
    test.has(&["Enter your name on the other device."]);
    test.send("@link-invite devices:i4 state=asks name=\"Ana Silva\"");
    test.has(&[
        "Add this device to the devices of “Ana Silva”?",
        "Only continue if that is you.",
        "label=Join",
    ]);
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i4", "Confirm on the other device."]);
    test.send("@link-account devices:account state=ready @link-invite devices:i4 state=done");
    test.has(&["This device is now one of the devices of “Ana Silva”."]);
}

/// While two devices are being connected, there is something to press on each side, or it says what has to be done on the other one.
#[test]
fn nobody_waits_for_nothing() {
    let begin = |is_new: bool, purpose: &str| {
        let mut test = if is_new { Test::new() } else { Test::family() };
        if is_new {
            test.send("+link-account devices:account state=none");
        }
        let kind = match (is_new, purpose) {
            (false, "child") => {
                test.go(Place::Group("lee".into()));
                test.press("go-child-device");
                test.event("input", "in-name value=Eli");
                test.press("sheet-next");
                "invite"
            }
            (true, "child") => {
                test.press("go-join-child");
                test.event("input", "in-code value=7421-guitar-orbit");
                test.press("sheet-next");
                "join"
            }
            (true, _) => {
                test.press("go-join");
                "invite"
            }
            (false, "person") => {
                test.app.act("add-person", "");
                "invite"
            }
            (false, _) => {
                test.app.act("add-device", "");
                "invite"
            }
        };
        test.answer(kind, &[&format!("purpose={purpose}")], "invite=i1");
        (test.take)();
        test
    };
    // For each side: what it asks, with and without numbers, and what it says once someone has agreed
    let all = [
        (
            false,
            "device",
            "Add “X” to your devices?",
            "is then added to your devices",
            "Confirm on the other device.",
        ),
        (
            true,
            "device",
            "Add this device to the devices of “X”?",
            "added to the devices of “X”",
            "Confirm on the other device.",
        ),
        (
            false,
            "person",
            "Connect with “X”?",
            "in a call, not in a message",
            "“X” has to confirm this, too.",
        ),
        (
            false,
            "child",
            "Set up “X” for “Eli”?",
            "“X” is then set up for a child.",
            "Confirm on the child’s device.",
        ),
        (
            true,
            "child",
            "Set up this device for a child?",
            "is then set up for a child",
            "An adult has to confirm this",
        ),
    ];
    for (is_new, purpose, question, numbers, then) in all {
        for (state, wanted) in [("asks", question), ("compare digits=482915", numbers)] {
            let mut test = begin(is_new, purpose);
            test.send(&format!(
                "+link-invite devices:i1 purpose={purpose} name=X state={state}"
            ));
            test.has(&[wanted, "+button sheet-yes"]);
            test.press("sheet-yes");
            test.answer("confirm", &["invite=i1", then], "error=offline");
            // It can be tried again.
            test.has(&["can’t be reached", "+button sheet-yes"]);
            // Whoever asks in another window is the one who gets the answer.
            test.send("@link-invite devices:i1 asked");
            test.has(&["Answer the question that this device shows"]);
        }
        let mut test = begin(is_new, purpose);
        test.send(&format!(
            "+link-invite devices:i1 purpose={purpose} name=X state=name"
        ));
        test.has(&["Enter your name on the other device."]);
        test.send("@link-invite devices:i1 state=failed error=frobnicated");
        let out = test.has(&["Something went wrong. Try again.", "+button sheet-again"]);
        assert!(!out.contains("frobnicated"), "{out}");
        let mut test = begin(is_new, purpose);
        test.send(&format!(
            "+link-invite devices:i1 purpose={purpose} name=X state=done"
        ));
        test.has(&["+button sheet-done"]);
    }
}

#[test]
fn a_guest_with_a_pass() {
    // Also without an account
    let mut test = Test::new();
    test.send("+link-account devices:account state=none");
    test.press("go-join");
    test.event("change", "pair-way value=enter");
    test.event("input", "in-code value=byo-guest1:AbC");
    test.press("sheet-next");
    test.answer(
        "join",
        &["purpose=guest", "text=byo-guest1:AbC"],
        "invite=i1",
    );
    test.send("+link-invite devices:i1 purpose=guest way=text state=waiting");
    test.send("@link-invite devices:i1 state=done name=TV");
    test.has(&["You can use “TV” as a guest now."]);
    test.send(&format!(
        "+linked-device devices:tv name=TV kind=tv state=online guest may=\"play print\" services=player until={}",
        NOW + 9000
    ));
    test.press("sheet-done");
    test.has(&["title=\"Guest passes\"", "Play, Print", "Until "]);

    // Opened or scanned. Nothing happens by itself, nor with Enter.
    let mut test = Test::ready();
    test.event("open", "main url=BYO-GUEST1:ABC");
    test.has(&["Use this guest pass?", "+button sheet-yes"]);
    test.event("keydown", "sheet-body key=Enter");
    assert!(!(test.take)().contains("?join"));
    test.press("sheet-yes");
    test.answer(
        "join",
        &["purpose=guest", "text=BYO-GUEST1:ABC"],
        "error=known",
    );
    test.has(&["You’re already connected with this device."]);
    test.press("sheet-yes");
    test.answer("join", &["purpose=guest"], "invite=i2");
    test.send("+link-invite devices:i2 purpose=guest way=text state=failed error=expired");
    let out = test.has(&["This guest pass has ended."]);
    // That isn't one that this device has given out.
    assert!(!out.contains("pass-0"), "{out}");
    test.press("sheet-cancel");

    test.send(
        "+linked-device devices:tv name=TV kind=tv state=online guest may=play until=1800009000",
    );
    test.go(Place::Device("tv".into()));
    let out = test.has(&["You’re a guest here: Play"]);
    assert!(!out.contains("?grants "), "{out}");
}

#[test]
fn confirmed_here() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.answer("invite", &[], "invite=i1");
    test.send("+link-invite devices:i1 purpose=device state=asks name=X asked");
    test.has(&["Answer the question"]);
    test.send("@link-invite devices:i1 ~asked confirmed");
    let out = test.has(&["Confirm on the other device."]);
    assert!(!out.contains("sheet-yes"), "{out}");
}

#[test]
fn found_nearby_for_as_long_as_it_takes() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.event("change", "pair-way value=nearby");
    test.answer("invite", &["way=near"], "invite=n1");
    test.send("+link-invite devices:n1 purpose=device way=near state=waiting");
    (test.take)();
    // If it fails at once, the next one has to wait.
    test.send("@link-invite devices:n1 state=failed error=cancelled");
    let out = (test.take)();
    assert!(
        !out.contains("?invite ") && !out.contains("sheet-again"),
        "{out}"
    );
    test.app.tick(NOW + 5);
    test.answer("invite", &["way=near"], "invite=n2");
    test.send("+link-invite devices:n2 purpose=device way=near state=waiting");
    test.app.tick(NOW + 700);
    assert!(!(test.take)().contains("?invite "));
    test.send("-link-invite devices:n2");
    test.answer("invite", &["way=near"], "invite=n3");
    // One that someone has answered says what went wrong.
    test.send("+link-invite devices:n3 purpose=device way=near state=compare digits=482915 name=X");
    test.app.tick(NOW + 800);
    (test.take)();
    test.send("@link-invite devices:n3 state=failed error=mismatch");
    let out = test.has(&["The numbers didn’t match"]);
    assert!(!out.contains("?invite "), "{out}");
}

#[test]
fn the_service_ends_while_pairing() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.answer("invite", &[], "invite=i1");
    test.send("+link-invite devices:i1 purpose=device state=done name=X");
    (test.take)();
    test.send("-link-invite devices:i1 -link-account devices:account");
    let out = test.has(&["-app-window sheet", "isn’t running"]);
    assert!(!out.contains("?cancel "), "{out}");
}

#[test]
fn moving_to_another_account() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.answer("invite", &[], "invite=i1");
    test.send("+link-invite devices:i1 purpose=device state=asks name=Desk move account=Kim");
    test.has(&["Move this device to Kim’s account?", "come along"]);
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i1"]);
}

#[test]
fn replacing_and_losing_devices() {
    let mut test = Test::ready();
    test.app.act("replace", "");
    test.press("old-0");
    let out = test.has(&["Replace “Attic” with this device?"]);
    assert!(!out.contains("?replace-device"), "{out}");
    test.event("press", "ask button=yes");
    // Whoever doesn't enter the password knows that.
    test.answer("replace-device", &["old=nas"], "error=cancelled");
    assert!(!test.has(&[]).contains("anceled on the other"));
    test.press("sheet-cancel");

    test.go(Place::Device("nas".into()));
    test.press("go-lost");
    let out = test.has(&["Lost “Attic”", "It isn’t online"]);
    assert!(!out.contains("Erase…"), "{out}");
    test.event("input", "in-message value=\"Call Ana\"");
    test.press("sheet-lost-lock");
    test.answer("lost", &["device=nas do=lock message=\"Call Ana\""], "");
    test.has(&["as soon as the device is online"]);
    test.press("sheet-lost-sign-out");
    let out = test.has(&["Sign out “Attic”?"]);
    assert!(!out.contains("do=sign-out"), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["do=sign-out"]);
    test.send("@linked-device devices:nas lost=locked");
    test.has(&["Locked, because it’s lost"]);
    test.press("sheet-cancel");
    test.press("go-found");
    test.has(&["?lost ", "do=found"]);
}

#[test]
fn guests() {
    let mut test = Test::ready();
    test.press("go-receive");
    test.has(&["?receive-nearby ", "seconds=600"]);
    test.send(&format!(
        "@link-account devices:account receiving={}",
        NOW + 540
    ));
    test.has(&["9 minutes remaining"]);
    test.app.act("guest", "");
    (test.take)();
    test.press("sheet-next");
    assert!(!(test.take)().contains("?invite"));
    test.event("change", "guest-print checked=true");
    test.event("change", "guest-play checked=true");
    test.event("change", "guest-shell checked=true");
    test.press("sheet-next");
    test.answer(
        "invite",
        &["purpose=guest", "features=\"print play\""],
        "invite=g1",
    );
    test.send(&format!(
        "+link-invite devices:g1 purpose=guest features=\"play print\" text=byo-guest1:abc state=waiting until={}",
        NOW + 9000
    ));
    let out = test.has(&["+view pair-picture", "Valid until", "Play, Print"]);
    assert!(!out.contains("Show Short Code"), "{out}");
    test.press("sheet-copy");
    test.has(&["+clipboard ", "secret"]);
    test.press("sheet-cancel");
    test.press("end-pass-0");
    test.has(&["?cancel ", "invite=g1"]);

    // It is never longer than until the end of tomorrow.
    let (today, tomorrow) = (
        end_of_day(NOW, false).unwrap(),
        end_of_day(NOW, true).unwrap(),
    );
    assert!(today >= NOW && today < tomorrow && tomorrow - NOW < 50 * 3600);
}

#[test]
fn what_was_refused_and_changed() {
    let mut test = Test::ready();
    test.send(&format!(
        "+link-refusal devices:r1 device=devices:bobs feature=send time={}
         +link-refusal devices:r2 device=devices:bobs feature=future time={}
         +link-change devices:c1 what=password device=devices:phone until={}",
        NOW - 60,
        NOW - 90,
        NOW + 80_000
    ));
    test.has(&[
        "Not allowed",
        "Changed on “Phone”",
        "+button refuse-change-0",
    ]);
    test.press("refused-0");
    test.has(&["Always Allow"]);
    test.event("press", "ask button=yes");
    test.has(&[
        "?grant ",
        "to=device:bobs feature=send answer=always",
        "?forget-refusal ",
        "refusal=r1",
    ]);
    // Nobody can allow for good what this version doesn't know.
    test.press("refused-1");
    let out = test.has(&["Ask Me Again"]);
    assert!(!out.contains("Always Allow"), "{out}");
    test.event("press", "ask button=again");
    test.has(&["?forget-refusal ", "refusal=r2"]);
    test.press("refuse-change-0");
    test.event("press", "ask button=yes");
    test.has(&["?refuse-change ", "change=c1"]);
    test.app.act("delete-account", "");
    let out = test.has(&["Delete your account?"]);
    assert!(!out.contains("?delete-account"), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?delete-account "]);
}

#[test]
fn what_a_group_knows() {
    let mut test = Test::ready();
    test.send(
        "+linked-group devices:flat name=Flat kind=household shared role=adult state=member devices=phone
         @linked-device devices:here computer=pc @linked-device devices:bobs computer=pc",
    );
    test.has(&["also used by Bob"]);
    test.go(Place::Group("flat".into()));
    test.has(&["Devices that this group knows", "+switch known-2"]);
    // The first is this one, then Attic and Phone.
    test.event("change", "known-0 checked=true");
    test.has(&["?group-devices ", "group=flat devices=\"here phone\""]);
    test.event("change", "known-2 checked=false");
    test.has(&["devices=\"\""]);
}

#[test]
fn no_words_that_nobody_knows() {
    for source in [
        include_str!("sheets.rs"),
        include_str!("draw.rs"),
        include_str!("words.rs"),
        include_str!("../HELP.md"),
    ] {
        let source = source.to_lowercase();
        for word in ["shamir", "seed", "mnemonic"] {
            assert!(!source.contains(word), "{word}");
        }
    }
}

#[test]
fn adding_a_device_with_a_picture() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.has(&["Creating a code…"]);
    let _ = test.app.act("add-device", "");
    let out = test.has(&["purpose=device", "way=text"]);
    // The first one is not needed any more, and its answer comes late.
    let last = Test::seq(&out, "invite");
    test.send(&format!(".invite {} invite=old", last - 1));
    test.has(&["?cancel ", "invite=old"]);
    test.send(&format!(
        "+link-invite devices:i1 purpose=device way=text text=\"byo1:abc\" state=waiting until={} .invite {last} invite=devices:i1",
        NOW + 272
    ));
    let out = test.has(&["+view pair-picture", "background-image=", "Expires in 4:32"]);
    assert!(out.contains("bg-white"), "it has to be light: {out}");
    test.press("sheet-copy");
    test.has(&["+clipboard copy1", "@clipboard copy1 secret"]);
    test.app.tick(NOW + 2);
    test.has(&["Expires in 4:30"]);

    test.send("@link-invite devices:i1 state=compare digits=482915 name=\"Old PC\"");
    test.has(&["482 915", "Numbers Match", "“Old PC”"]);
    test.press("sheet-yes");
    test.answer(
        "confirm",
        &["invite=i1", "Confirm on the other device."],
        "",
    );
    // It isn't up to this one alone.
    assert!(!(test.take)().contains("+button sheet-yes"));
    test.send("@link-invite devices:i1 state=asks");
    test.has(&["Add “Old PC” to your devices?", "Don’t Add"]);
    test.press("sheet-yes");
    test.has(&["?confirm "]);
    test.send("@link-invite devices:i1 state=done +linked-device devices:pc name=\"Old PC\" own state=online");
    test.has(&["are connected."]);
    // It is gone before someone has read that.
    test.send("-link-invite devices:i1");
    let out = test.has(&["The connection was set up."]);
    assert!(!out.contains("expired"), "{out}");
    test.press("sheet-done");
    let out = test.has(&["-app-window sheet"]);
    assert!(!out.contains("?cancel"), "{out}");
    assert_eq!(test.app.place, Place::Device("pc".into()));
}

#[test]
fn the_other_numbers() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.answer("invite", &[], "invite=devices:i1");
    test.send("+link-invite devices:i1 purpose=device state=compare digits=482915 name=X");
    test.press("sheet-no");
    test.has(&["?cancel ", "invite=i1", "-app-window sheet"]);
}

#[test]
fn a_code_that_has_expired() {
    let mut test = Test::ready();
    test.app.act("add-person", "");
    test.answer("invite", &["purpose=person"], "invite=i1");
    // The answer can come before the object.
    let out = (test.take)();
    assert!(!out.contains("expired"), "{out}");
    test.send("+link-invite devices:i1 purpose=person text=byo1:x state=waiting");
    test.send("@link-invite devices:i1 state=failed error=mismatch");
    test.has(&["The numbers didn’t match"]);
    test.press("sheet-again");
    test.answer("invite", &["purpose=person"], "invite=i2");
    test.send("+link-invite devices:i2 purpose=person text=byo1:y state=waiting");
    test.send("-link-invite devices:i2");
    test.has(&["The code has expired."]);
}

#[test]
fn entering_a_code() {
    let mut test = Test::ready();
    test.app.act("add-person", "");
    test.event("change", "pair-way value=enter");
    test.has(&["+text-field in-code", ".focus in-code"]);
    for (typed, wanted) in [
        ("7421 Guitar orbit", "code=7421-guitar-orbit"),
        ("byo1:AbC", "text=byo1:AbC"),
        ("bob@example.org", "address=bob@example.org"),
    ] {
        test.event("input", &format!("in-code value=\"{typed}\""));
        test.press("sheet-next");
        test.answer("join", &[wanted, "purpose=person"], "error=wrong-purpose");
        test.has(&["This code is for something else"]);
    }
    test.event("change", "pair-way value=nearby");
    // The other one has to be able to find this one, too.
    test.answer("invite", &["way=near", "purpose=person"], "invite=n");
    test.send("+link-invite devices:n purpose=person way=near state=waiting");
    test.send("+nearby-device devices:n1 name=Tablet kind=tablet");
    test.has(&["label=Tablet"]);
    test.event("change", "pair-way value=enter");
    test.event("change", "pair-way value=nearby");
    test.answer("invite", &["way=near", ".focus near-0"], "invite=m");
    test.press("near-0");
    test.has(&["?cancel ", "invite=m", "?join ", "device=n1", "Connecting…"]);
    // Only once
    test.press("near-0");
    assert!(!(test.take)().contains("?join"));
    // It isn't there.
    test.press("near-7");
}

#[test]
fn others_never_open_a_sheet() {
    let mut test = Test::ready();
    test.send("+link-invite devices:i9 purpose=device state=compare digits=123456 name=TV");
    let out = test.has(&["label=Requests", "label=TV"]);
    assert!(!out.contains("+app-window sheet"), "{out}");
    test.go(Place::Invite("i9".into()));
    test.press("go-open-invite");
    test.has(&["+app-window sheet", "123 456"]);
    test.event("keydown", "sheet-body key=Enter");
    assert!(!(test.take)().contains("?confirm"));
    test.event("keydown", "sheet-body key=Escape");
    test.has(&["?cancel ", "invite=i9"]);
}

#[test]
fn what_a_device_can_do() {
    let mut test = Test::ready();
    test.go(Place::Device("phone".into()));
    let out = test.has(&["On the same network, 4 ms", "Send Files…", "label=Ring"]);
    let page = out.rsplit("+view actions").next().unwrap();
    assert!(!page.contains("go-files"), "{page}");
    test.press("go-ring");
    test.answer("ring", &[" devices:link device=phone"], "error=offline");
    test.has(&["Can’t ring this device", "can’t be reached"]);
    test.press("go-send");
    test.has(&["+file-dialog files mode=open"]);
    test.event("select", "files paths=\"/home/ana/a b\\n/c\"");
    test.has(&[
        "?send ",
        " transfer:all device=phone paths=\"/home/ana/a b\\n/c\"",
    ]);

    test.go(Place::Device("nas".into()));
    test.has(&["Last seen 5 minutes ago"]);
    // It isn't there, but files can wait for it.
    assert!(!draw::can(&test.app, "files") && draw::can(&test.app, "send"));
    test.send("@linked-device devices:nas state=online");
    test.press("go-files");
    test.has(&[
        "?open ",
        " apps:opener paths=remote://nas/ type=inode/directory",
    ]);
}

#[test]
fn removing() {
    let mut test = Test::ready();
    test.go(Place::Device("phone".into()));
    test.app.act("remove", "");
    test.has(&["Remove “Phone” from your devices?", "only-people"]);
    test.event("press", "ask button=cancel");
    assert!(!(test.take)().contains("?remove"));
    test.app.act("remove", "");
    test.event("press", "ask button=yes");
    test.has(&["?remove ", "device=phone"]);
    test.send("-linked-device devices:phone");
    assert_eq!(test.app.place, Place::This);
}

#[test]
fn allowing_things() {
    let mut test = Test::ready();
    test.go(Place::Person("bob".into()));
    test.answer(
        "grants",
        &["to=person:bob"],
        r#"grants='[{"feature":"print","answer":"never","from":"person:bob"}]'"#,
    );
    let out = test.has(&["+select grant-print", "value=never", "Ask (default)"]);
    // Never for friends, so nobody has to think about it.
    assert!(!out.contains("grant-clipboard"), "{out}");
    test.event("change", "grant-print value=always");
    test.has(&["?grant ", "to=person:bob feature=print answer=always"]);
    test.event("change", "lasts value=1");
    test.event("change", "grant-print value=always");
    test.has(&["?grant ", "2027-01-15T09:00:00Z"]);
    test.event("change", "lasts value=168");
    test.event("change", "grant-print value=always");
    test.has(&["?grant ", "2027-01-22T08:00:00Z"]);
    test.event("change", "grant-print value=default");
    let out = test.has(&["answer=default"]);
    assert!(!out.contains("until="), "{out}");
    // That would be the whole computer.
    test.event("change", "grant-control value=always");
    let out = test.has(&["Always allow “Bob” to do this?"]);
    assert!(!out.contains("?grant "), "{out}");
    test.event("press", "ask button=yes");
    test.answer("grant", &["feature=control"], "error=denied");
    test.has(&["Can’t change what is allowed", "?grants "]);
    test.event("change", "grant-print value=maybe");
    test.event("change", "grant-nothing value=always");
    assert!(!(test.take)().contains("?grant "));
}

#[test]
fn an_answer_that_makes_no_sense() {
    let mut test = Test::ready();
    test.go(Place::Group("choir".into()));
    test.has(&["Only you can see this list"]);
    test.go(Place::This);
    test.go(Place::Group("choir".into()));
    test.answer("grants", &["to=group:choir"], "grants=nonsense");
    test.has(&["Can’t find out what is allowed"]);
}

#[test]
fn people() {
    let mut test = Test::ready();
    test.go(Place::Person("eve".into()));
    test.has(&["Wants to connect with you"]);
    test.press("go-accept");
    test.has(&["?confirm ", "person=eve"]);
    test.go(Place::Person("bob".into()));
    test.has(&["Not verified", "Bob’s Tablet"]);
    // Friends is the first list.
    test.event("change", "in-group-1 checked=true");
    test.has(&["?put ", "person=bob groups=\"friends choir\""]);
    test.press("go-compare");
    test.answer("invite", &["way=compare", "person=bob"], "invite=c1");
    test.send("+link-invite devices:c1 purpose=person state=compare digits=111222 name=Bob");
    test.has(&["111 222", "in a call, not in a message"]);
    test.event("close", "sheet");
    test.press("show-0");
    assert_eq!(test.app.place, Place::Device("bobs".into()));
    test.go(Place::Person("bob".into()));
    test.app.act("block", "");
    test.event("press", "ask button=yes");
    test.has(&["?block ", "person=bob"]);
}

#[test]
fn a_contact_for_someone() {
    let mut test = Test::ready();
    test.go(Place::Person("bob".into()));
    test.press("go-contact");
    (test.take)();
    test.event("input", "in-find value=bo");
    test.answer(
        "complete",
        &["text=bo kind=email", "kind=phone"],
        "names=\"Bob Lee\" values=\"555\" ids=c7",
    );
    test.has(&["label=\"Bob Lee\""]);
    test.press("choose-0");
    test.has(&["?put ", "person=bob contact=c7 name=\"Bob Lee\""]);
    test.send("@linked-person devices:bob contact=c7");
    test.answer("photo", &["id=c7"], "error=not-found");
    test.send("@linked-person devices:bob name=Robert");
    // Nobody has a picture, and that doesn't change by asking again.
    assert!(!(test.take)().contains("?photo"));
}

#[test]
fn this_device() {
    let mut test = Test::ready();
    test.event("change", "pause checked=true");
    test.has(&["?pause ", "on=true"]);
    test.app.act("visible", "");
    test.has(&["?visible ", "seconds=600"]);
    test.send(&format!(
        "@link-account devices:account visible={} paused",
        NOW + 540
    ));
    test.has(&["9 minutes remaining", "label=Stop", "selected"]);
    test.press("go-visible");
    test.has(&["seconds=0"]);

    test.press("go-server");
    test.has(&["No server", "Use a Server…"]);
    assert!(!test.app.act("remove-server", ""));
    test.press("go-change-server");
    test.event("change", "server-kind value=server");
    test.has(&["It can’t read what they send"]);
    test.event("input", "in-server value=\"not a server\"");
    test.press("sheet-next");
    let out = test.has(&["Enter an address such as"]);
    assert!(!out.contains("?server"), "{out}");
    test.event("input", "in-server value=devices.example.org");
    test.press("sheet-next");
    test.answer("server", &["address=devices.example.org"], "");
    test.has(&["-app-window sheet"]);

    test.send("@link-account devices:account server=devices.example.org server-state=online");
    test.has(&["It can’t read what they send, or add a device to your account."]);
    test.press("go-remove-server");
    test.event("press", "ask button=yes");
    test.has(&["?server ", "address="]);
    test.go(Place::This);

    let used = NOW - 3600;
    test.send(&format!(
        "+link-use devices:u1 device=devices:bobs feature=screen time={used}"
    ));
    test.has(&["Used recently", "Saw your screen", "1 hour ago"]);
}

#[test]
fn hostile_names() {
    let mut test = Test::ready();
    let long = "x".repeat(5000);
    test.send(&format!(
        "+linked-device devices:odd name=\"a\\nb\u{202e}{long}\" own services=\"{long}\" seen=99999999999999999 rtt=nan"
    ));
    let device = test.app.model.device("odd").unwrap();
    assert!(device.name.starts_with("abx") && device.name.len() <= 80);
    test.go(Place::Device("odd".into()));
}

#[test]
fn only_our_addresses() {
    let mut test = Test::ready();
    test.event("open", "main url=byo-devices:phone");
    assert_eq!(test.app.place, Place::Device("phone".into()));
    test.event("open", "main url=byo-devices:byo1:abc");
    let out = (test.take)();
    assert!(
        !out.contains("?join") && !out.contains("+app-window sheet"),
        "{out}"
    );
    assert_eq!(test.app.place, Place::Device("phone".into()));
}

#[test]
fn menus_and_the_table_agree() {
    let items: Vec<_> = draw::MENUS
        .iter()
        .flat_map(|(_, items)| items.iter())
        .collect();
    for action in &actions::ACTIONS {
        let item = items.iter().find(|i| i.0 == action.name);
        assert_eq!(item.map(|i| i.1), Some(action.label));
    }
}

#[test]
fn closing() {
    let mut test = Test::ready();
    test.app.act("add-device", "");
    test.answer("invite", &[], "invite=i1");
    assert!(!test.send("!close 0 w"));
    test.has(&["?cancel ", "invite=i1", "-app-window w"]);
}
