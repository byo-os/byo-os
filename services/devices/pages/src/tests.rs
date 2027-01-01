use byo_kit::out::test_out;
use byo_kit::page::Parts;

use super::*;
use sheets::Pair;

const NOW: i64 = 1_800_000_000;
const WORDS: &str = "abandon ability able about above absent absorb abstract absurd abuse access accident \
                     account accuse achieve acid acoustic acquire across act action actor actress actual";

/// An app that has nothing but our pages
struct Test {
    pages: Pages,
    drawn: Parts,
    out: SharedOut,
    take: Box<dyn Fn() -> String>,
    events: u64,
    /// A file that only this test has
    file: std::path::PathBuf,
}

impl Test {
    fn new(home: Home) -> Self {
        let (out, take) = test_out();
        // Each test has its own.
        let test = std::thread::current()
            .name()
            .unwrap_or("main")
            .replace("::", "-");
        let folder = format!("byo-devices-pages-{}-{test}.pdf", std::process::id());
        let mut pages = Pages::new(out.clone(), "w", home);
        pages.now = NOW;
        let mut test = Self {
            pages,
            drawn: Parts::default(),
            out,
            take: Box::new(take),
            events: 0,
            file: std::env::temp_dir().join(folder),
        };
        test.show(home.start());
        test
    }

    /// Without an account
    fn empty(home: Home) -> Self {
        let mut test = Self::new(home);
        test.send("+opener apps:opener +link-account devices:account state=none");
        test
    }

    /// With an account, some devices and people
    fn ready(home: Home) -> Self {
        let mut test = Self::new(home);
        test.send(
            "+opener apps:opener +contacts contacts:all version=1
             +link-account devices:account state=ready name=Ana recovery=devices recovery-wait=3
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
        let mut test = Self::ready(Home::Settings);
        test.send(
            "+linked-group devices:lee name=Lee kind=family shared role=organizer state=member
             +linked-person devices:ben name=Ben state=accepted
             +group-member devices:m0 group=devices:lee person=devices:me name=Ana own role=organizer state=member
             +group-member devices:m1 group=devices:lee person=devices:ben name=Ben role=child state=member
             +group-member devices:m2 group=devices:lee person=devices:bob name=Bob role=adult state=member by=devices:ben",
        );
        test
    }

    /// As the main loop of an app does it
    fn draw(&mut self) {
        if self.pages.has_changed() {
            let parts = self.pages.parts();
            let drawn = &mut self.drawn;
            self.out.page(|page| drawn.update("all", parts, page));
        }
    }

    fn send(&mut self, payload: &str) {
        for command in byo::parser::parse(payload).unwrap() {
            self.pages.hear(&command);
        }
        self.draw();
    }

    fn show(&mut self, place: Place) {
        self.pages.show(place);
        self.draw();
    }

    /// Show this, and forget what was drawn before.
    fn go(&mut self, place: Place) {
        (self.take)();
        self.drawn = Parts::default();
        self.show(place);
    }

    fn act(&mut self, name: &str) -> bool {
        let did = self.pages.act(name, "");
        self.draw();
        did
    }

    fn tick(&mut self, now: i64) {
        self.pages.now = now;
        self.pages.tick();
        self.draw();
    }

    /// An event for something of ours, without the start of the ID
    fn event(&mut self, kind: &str, rest: &str) {
        self.events += 1;
        self.send(&format!("!{kind} {} dp-{rest}", self.events));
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

    #[track_caller]
    fn has_no(&self, all: &[&str]) {
        let out = (self.take)();
        for one in all {
            assert!(!out.contains(one), "{one} in {out}");
        }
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

    /// The service has made a code (`i1`), and has opened the window for others nearby (`n1`).
    #[track_caller]
    fn codes(&mut self, purpose: &str) {
        let out = self.has(&[&format!("purpose={purpose} way=code"), "way=near"]);
        self.codes_for(&out, purpose);
    }

    #[track_caller]
    fn codes_for(&mut self, out: &str, purpose: &str) {
        let near = Self::seq(out, "invite");
        self.send(&format!(
            "+link-invite devices:i1 purpose={purpose} way=code code=7421-guitar-orbit state=waiting
             +link-invite devices:n1 purpose={purpose} way=near state=waiting
             .invite {} invite=i1 .invite {near} invite=n1",
            near - 1
        ));
    }

    /// The sheet for the code of another device, on one without an account
    fn enter_code(&mut self) {
        self.press("go-sign-in");
        self.press("sheet-back-device");
    }

    fn pair(&self) -> &Pair {
        match &self.pages.sheet {
            Some(Sheet::Pair(pair)) => pair,
            _ => panic!("no pairing"),
        }
    }
}

// -- Without an account ------------------------------------------------------------------------

#[test]
fn nothing_yet() {
    let mut test = Test::new(Home::Settings);
    test.has(&["isn’t running", "#observe "]);
    test.send("+link-account devices:account state=none");
    let out = test.has(&[
        "Use Your Devices Together",
        "Cloud Account",
        "Local Account",
        "Sign In…",
        "Set Up for a Child…",
    ]);
    // Nobody can add anything to what isn’t there.
    assert!(
        !out.contains("Add Device") && !out.contains("app-window"),
        "{out}"
    );
    assert!(!test.act("delete-account") && !test.act("sign-out"));
    test.send("@link-account devices:account state=removed");
    test.has(&["This Device Was Removed"]);
}

/// Settings opens without all of this.
#[test]
fn nothing_is_observed_before_it_is_needed() {
    let (out, take) = test_out();
    let mut pages = Pages::new(out, "w", Home::Settings);
    pages.hear(&byo::parser::parse("+link-account devices:account state=ready").unwrap()[0]);
    assert!(pages.model().account.is_none(), "it hasn't looked yet");
    assert!(pages.has_changed() && pages.model().is_ready());
    assert_eq!(take(), "");
    pages.show(Place::Family);
    let seen = take();
    assert!(
        seen.contains("#observe ") && seen.contains("linked-person"),
        "{seen}"
    );
    assert!(!seen.contains("link-account"), "{seen}");
    pages.show(Place::People);
    assert!(!take().contains("#observe "), "only once");
}

#[test]
fn two_new_devices() {
    let mut test = Test::empty(Home::Settings);
    test.enter_code();
    test.has(&["title=\"Sign In\"", "+text-field dp-in-code"]);
    test.press("sheet-show");
    let out = test.has(&["purpose=device way=code"]);
    assert!(!out.contains("create-account"), "{out}");
    let seq = Test::seq(&out, "invite");
    test.send(&format!(
        "+link-invite devices:i1 purpose=device way=code code=7421-guitar-orbit state=waiting .invite {} invite=i1",
        seq - 1
    ));
    test.has(&["7421-guitar-orbit"]);
    test.send("@link-invite devices:i1 state=name found name=Desk");
    test.has(&["Your Name", "+text-field dp-in-name", ".focus dp-in-name"]);
    test.press("sheet-next");
    test.has_no(&["?create-account"]);
    test.event("input", "in-name value=Ana");
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "error=name");
    test.has(&["This name can’t be used"]);
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "");
    test.send("@link-account devices:account state=ready name=Ana @link-invite devices:i1 state=asks ~found");
    let out = test.has(&["Add “Desk” to your devices?", "Without asking, “Desk” can:"]);
    // It is still the same sheet and the same code.
    assert!(
        !out.contains("?invite ") && !out.contains("invite=i1"),
        "{out}"
    );
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i1", "Confirm on the other device."]);

    // On the other one
    let mut test = Test::empty(Home::Settings);
    test.enter_code();
    test.has(&["purpose=device way=near"]);
    test.event("input", "in-code value=\"7421 Guitar orbit\"");
    test.press("sheet-next");
    test.answer(
        "join",
        &["purpose=device", "code=7421-guitar-orbit"],
        "invite=i4",
    );
    test.send("+link-invite devices:i4 purpose=device way=code state=name name=Laptop");
    test.has(&["Enter your name on the other device."]);
    test.send("@link-invite devices:i4 state=asks name=\"Ana Silva\"");
    test.has(&[
        "Add this device to “Ana Silva”?",
        "Only continue if that is you.",
        "Without asking, the other device can:",
        "label=Join",
    ]);
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i4", "Confirm on the other device."]);
    test.send("@link-account devices:account state=ready @link-invite devices:i4 state=done");
    test.has(&["You’re Signed In"]);
}

/// Adding someone before there is an account sets one up first.
#[test]
fn a_local_account() {
    let mut test = Test::empty(Home::Settings);
    test.act("add-person");
    test.has(&["title=\"Create Account\"", "Step 1 of 4"]);
    test.press("sheet-cancel");
    test.press("go-local-account");
    test.has(&[
        "Step 1 of 3",
        "Your name",
        ".focus dp-in-name",
        "value=none",
        "label=\"Create Account\"",
    ]);
    // Without a name, there is nothing to do.
    test.press("sheet-next");
    test.has_no(&["?create-account"]);
    test.event("input", "in-name value=Ana");
    test.press("sheet-next");
    test.answer("create-account", &["name=Ana"], "error=busy");
    test.has(&["The other device is busy"]);
    test.press("sheet-next");
    let seq = Test::seq(&test.has(&["name=Ana"]), "create-account");
    // The account can be there before the answer.
    test.send("@link-account devices:account state=ready name=Ana");
    test.send(&format!(".create-account {seq}"));
    // Nothing is said about recovery, as nobody could help with that.
    test.has(&["Step 2 of 3", "your account is lost", "label=Skip"]);
    // What is added has a sheet of its own, and one gets back after it.
    test.press("sheet-begin-add-device");
    test.codes("device");
    test.has(&["7421-guitar-orbit"]);
    test.press("sheet-cancel");
    test.has(&["Step 2 of 3"]);
    test.send("+linked-device devices:phone name=Phone kind=phone own state=online");
    test.has(&["Phone", "label=Continue"]);
    test.press("sheet-next");
    let out = test.has(&["Step 3 of 3", "label=\"Set Up Family\"", "label=Skip"]);
    assert!(!out.contains("An adult"), "{out}");
    test.press("sheet-next");
    test.has(&["An adult", "A child", "Adults approve"]);
    test.press("sheet-begin-child");
    test.has(&["Child’s Name", ".focus dp-in-name"]);
    test.press("sheet-cancel");
    // It doesn’t ask again.
    test.has(&["Step 3 of 3", "An adult"]);
    test.press("sheet-next");
    test.has(&["-app-window dp-sheet"]);
}

#[test]
fn a_cloud_account() {
    let mut test = Test::empty(Home::Settings);
    test.press("go-cloud-account");
    let out = test.has(&["Step 1 of 4", "Test Server", "Other…", "Local Account"]);
    // There is no address yet.
    assert!(!out.contains("dp-begin-address"), "{out}");
    test.event("input", "in-name value=\"Ana Silva\"");
    test.has(&["ana@localhost"]);
    test.press("sheet-next");
    test.answer("server-info", &["address=localhost"], "error=no-server");
    test.has(&["+text dp-sheet-error"]);
    test.event("change", "provider value=other");
    test.has(&[
        "+text-field dp-in-provider",
        ".focus dp-in-provider",
        "-text dp-begin-address",
    ]);
    test.event("input", "in-provider value=\"not one\"");
    test.press("sheet-next");
    test.has_no(&["?server-info"]);
    test.event("input", "in-provider value=devices.example.org");
    test.has(&["ana@devices.example.org"]);
    test.press("sheet-next");
    let found = "host=devices.example.org invitation";
    test.answer("server-info", &["address=devices.example.org"], found);
    test.has(&["Invitation", ".focus dp-in-invitation"]);
    test.press("sheet-next");
    test.has_no(&["?create-account"]);
    test.event("input", "in-invitation value=abc");
    test.press("sheet-next");
    let seq = Test::seq(&(test.take)(), "create-account");
    test.send("@link-account devices:account state=ready name=\"Ana Silva\"");
    test.send(&format!(".create-account {seq}"));
    let wanted = ["address=devices.example.org", "name=ana", "invitation=abc"];
    test.answer("server", &wanted, "error=invitation");
    test.has(&["+text dp-sheet-error"]);
    // Only what has failed is tried again.
    test.event("input", "in-user value=ana.silva");
    test.press("sheet-next");
    let out = test.has(&["?server ", "name=ana.silva"]);
    assert!(!out.contains("?create-account"), "{out}");
    let seq = Test::seq(&out, "server");
    test.send(
        "@link-account devices:account server=devices.example.org server-state=online passwords",
    );
    test.send(&format!(".server {seq}"));
    let out = test.has(&[
        "Step 2 of 4",
        "Recovery Kit",
        "Email and password",
        "label=Skip",
    ]);
    assert!(!out.contains("Trusted person"), "{out}");
    test.press("sheet-begin-password");
    test.has(&["+text-field dp-in-email"]);
    test.press("sheet-cancel");
    test.send("@link-account devices:account recovery=password");
    test.has(&["Done", "label=Continue"]);
    test.press("sheet-next");
    test.has(&["Step 3 of 4"]);
    test.press("sheet-next");
    test.has(&["Step 4 of 4", "label=\"Set Up Family\""]);
    test.press("sheet-begin-skip");
    test.has(&["-app-window dp-sheet"]);
}

/// Nobody has to type a name that the computer knows, but they can.
#[test]
fn the_name_of_the_user() {
    let mut test = Test::empty(Home::Settings);
    test.send(
        "+user-account hardware:user-1001 name=Ben login=ben
         +user-account hardware:user-1000 name=\"Ana Silva\" login=ana own",
    );
    test.press("go-cloud-account");
    test.has(&[
        "default-value=\"Ana Silva\"",
        "placeholder=\"e.g. Ana Silva\"",
        "ana@localhost",
    ]);
    test.press("sheet-cancel");
    test.press("go-local-account");
    test.press("sheet-next");
    test.has(&["?create-account", "name=\"Ana Silva\""]);
    test.press("sheet-cancel");
    // An empty field is not the same as the name.
    test.press("go-local-account");
    test.event("input", "in-name value=\"\"");
    test.press("sheet-next");
    test.has_no(&["?create-account"]);
}

/// What the account has already is shown, and nobody has to go through it again.
#[test]
fn signing_in_while_setting_up() {
    let mut test = Test::empty(Home::Settings);
    test.press("go-sign-in");
    test.has(&[
        "title=\"Sign In\"",
        "Another Device",
        "lost all of your devices",
        "dp-provider",
    ]);
    // Whoever changes their mind is back on the page.
    test.press("sheet-cancel");
    test.has(&["-app-window dp-sheet"]);
    test.press("go-sign-in");
    test.press("sheet-back-device");
    test.event("input", "in-code value=7421-guitar-orbit");
    test.press("sheet-next");
    test.answer(
        "join",
        &["code=7421-guitar-orbit", "server=localhost"],
        "invite=i4",
    );
    test.send("+link-invite devices:i4 purpose=device way=code state=asks name=Ana");
    test.press("sheet-yes");
    test.send(
        "@link-account devices:account state=ready name=Ana server=localhost recovery=\"password kit\"
         +linked-device devices:phone name=Phone kind=phone own state=online
         @link-invite devices:i4 state=done",
    );
    test.has(&["You’re Signed In", "note=Phone", "label=Done"]);
    test.press("sheet-begin-family");
    test.has(&["-app-window dp-sheet"]);
}

// -- Adding a device ---------------------------------------------------------------------------

#[test]
fn one_sheet_for_all_ways() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.has(&["Creating a code…", "Enter Code…"]);
    test.act("add-device");
    test.codes("device");
    let out = test.has(&["content=7421-guitar-orbit"]);
    for one in ["segmented", "Expires", "Nearby devices", "dp-sheet-scan"] {
        assert!(!out.contains(one), "{one} in {out}");
    }
    test.send("+nearby-device devices:t1 name=Tablet kind=tablet");
    test.has(&["Nearby devices", "label=Tablet", "+button dp-near-0"]);
    test.press("near-0");
    let out = test.has(&[
        "invite=i1",
        "invite=n1",
        "?join ",
        "device=t1",
        "Connecting…",
    ]);
    assert_eq!(out.matches("?cancel ").count(), 2, "{out}");
    // Only once
    test.press("near-0");
    test.has_no(&["?join"]);
    // It isn't there.
    test.press("near-7");
}

#[test]
fn a_code_without_a_server() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.has(&["7421-guitar-orbit"]);
    test.event("input", "in-code value=1234-one-two");
    test.press("sheet-next");
    let out = test.has(&["?join ", "code=1234-one-two"]);
    let seq = Test::seq(&out, "join");
    test.send(&format!(
        "+link-invite devices:i9 purpose=device way=code state=waiting searching .join {seq} invite=i9"
    ));
    test.has(&["Looking for the other device…"]);
    test.send("@link-invite devices:i9 ~searching");
    let out = test.has(&["Connecting…"]);
    assert!(!out.contains("Looking for"), "{out}");
}

#[test]
fn sheets_are_as_high_as_what_is_in_them() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    let out = test.has(&["+app-window dp-sheet ", "+scroll-view dp-sheet-all-scroll"]);
    let window = out.lines().find(|l| l.contains("+app-window dp-sheet "));
    assert!(window.is_some_and(|l| l.contains(" fit-height")), "{out}");
    // The window daemon does the rest.
    test.event("configure", "sheet max-width=800 max-height=350");
    test.has_no(&["@app-window dp-sheet"]);
    test.event(
        "configure",
        "sheet max-width=800 max-height=350 width=460 height=350",
    );
    test.has(&["@app-window dp-sheet width=460 height=350"]);
}

#[test]
fn numbers_and_checkboxes_are_one_question() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    // Someone has chosen this device on the other one.
    test.send("@link-invite devices:n1 state=compare digits=482915 name=\"Old PC\"");
    let out = test.has(&[
        "?cancel ",
        "invite=i1",
        "Add “Old PC” to your devices?",
        "482 915",
        "Numbers Don’t Match",
        "Numbers Match",
        "+checkbox dp-may-shell",
        "+checkbox dp-may-screen",
        "+checkbox dp-may-control",
        "You can change this later in Settings.",
    ]);
    assert!(
        !out.contains("checked"),
        "nothing is chosen at first: {out}"
    );
    let at = |what: &str| out.rfind(what).unwrap();
    assert!(at("482 915") < at("dp-may-shell"), "the numbers come first");
    // Enter isn't enough.
    test.event("keydown", "sheet-body key=Enter");
    test.has_no(&["?confirm"]);
    test.press("sheet-yes");
    let out = test.has(&["?confirm ", "invite=n1", "Confirm on the other device."]);
    assert!(!out.contains("allow="), "{out}");
    let seq = Test::seq(&out, "confirm");
    test.send(&format!(".confirm {seq}"));
    // It isn't up to this one alone.
    test.has_no(&["+button dp-sheet-yes"]);

    test.send("@link-invite devices:n1 state=done +linked-device devices:pc name=\"Old PC\" own state=online");
    let out = test.has(&["-app-window dp-sheet"]);
    assert!(!out.contains("?cancel"), "{out}");
    assert_eq!(*test.pages.place(), Place::Device("pc".into()));
    assert_eq!(test.pages.take_move(), Some(Place::Device("pc".into())));
}

#[test]
fn allowed_from_the_beginning() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.send("@link-invite devices:i1 state=asks name=Desk");
    test.event("change", "may-screen checked=true");
    test.event("change", "may-shell checked=true");
    test.event("change", "may-control checked=true");
    test.event("change", "may-screen checked=false");
    test.event("change", "may-agents checked=true");
    test.has(&["checked"]);
    test.press("sheet-yes");
    test.answer(
        "confirm",
        &["invite=i1", "allow=\"shell,control\""],
        "error=not-allowed",
    );
    test.has(&[
        "Can’t allow these things without asking.",
        "+button dp-sheet-yes",
    ]);
    test.event("change", "may-shell checked=false");
    test.event("change", "may-control checked=false");
    test.press("sheet-yes");
    let out = test.has(&["?confirm "]);
    assert!(!out.contains("allow="), "{out}");
}

#[test]
fn only_own_devices_have_the_checkboxes() {
    let mut test = Test::ready(Home::Settings);
    test.act("add-person");
    test.codes("person");
    test.send("@link-invite devices:i1 state=asks name=Kim");
    let out = test.has(&["Connect with “Kim”?"]);
    assert!(!out.contains("dp-may"), "{out}");
    test.event("change", "may-shell checked=true");
    test.press("sheet-yes");
    let out = test.has(&["?confirm "]);
    assert!(!out.contains("allow="), "{out}");
}

#[test]
fn confirmed_later() {
    let mut test = Test::ready(Home::Devices);
    test.send(
        "+linked-device devices:new name=\"New Laptop\" own state=online unconfirmed joined=password services=\"send\"",
    );
    test.has(&["“New Laptop” was added with email and password"]);
    test.press("go-review");
    assert_eq!(*test.pages.place(), Place::Device("new".into()));
    let out = test.has(&["Confirm…", "label=Remove…", "variant=danger"]);
    assert!(
        !out.contains("?grants") && !out.contains("dp-actions"),
        "{out}"
    );
    assert!(!test.pages.can("send"));
    test.press("go-confirm-device");
    let out = test.has(&[
        "Confirm “New Laptop”?",
        "+checkbox dp-may-shell",
        "only-people=here",
    ]);
    assert!(
        !out.contains("checked") && !out.contains("?confirm-device"),
        "{out}"
    );
    test.event("change", "may-screen checked=true");
    test.press("sheet-next");
    test.answer(
        "confirm-device",
        &["device=new allow=screen"],
        "error=wrong",
    );
    test.has(&["Can’t allow these things without asking."]);
    test.event("change", "may-screen checked=false");
    test.press("sheet-next");
    test.answer("confirm-device", &["device=new"], "");
    test.has(&["-app-window dp-sheet"]);
    test.send("@linked-device devices:new ~unconfirmed");
    test.has(&["?grants ", "to=device:new"]);
}

#[test]
fn codes_that_end() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.has(&["7421-guitar-orbit"]);
    // Someone has tried it in vain. There is a new one, but not at once.
    test.send("@link-invite devices:i1 state=failed error=void");
    let out = test.has(&["entered incorrectly too many times"]);
    assert!(!out.contains("?invite "), "{out}");
    test.tick(NOW + 5);
    let out = test.has(&["?invite ", "way=code"]);
    assert!(!out.contains("dp-sheet-again"), "{out}");
    assert!(test.pair().error.contains("too many times"));
    test.send("-link-invite devices:i1 -link-invite devices:n1");
    test.codes_for(&out, "device");
    // Only the window for others nearby has ended.
    (test.take)();
    test.send("-link-invite devices:n1");
    test.tick(NOW + 700);
    let out = test.has(&["way=near"]);
    assert!(!out.contains("way=code"), "{out}");
}

#[test]
fn a_pairing_that_fails() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.send("@link-invite devices:i1 state=compare digits=482915 name=X");
    test.send("@link-invite devices:i1 state=failed error=mismatch");
    test.has(&["The numbers didn’t match", "+button dp-sheet-again"]);
    test.tick(NOW + 60);
    test.has_no(&["?invite "]);
    test.press("sheet-again");
    test.has(&["?invite ", "way=code"]);
    test.press("sheet-cancel");
    test.has(&["-app-window dp-sheet"]);
}

#[test]
fn without_short_codes() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    let seq = Test::seq(&(test.take)(), "invite");
    test.send(&format!(".invite {} error=no-server", seq - 1));
    let out = test.has(&["way=text"]);
    let seq = Test::seq(&out, "invite");
    test.send(&format!(
        "+link-invite devices:i2 purpose=device way=text text=byo1:abc state=waiting .invite {} invite=devices:i2",
        seq - 1
    ));
    let out = test.has(&["+view dp-pair-picture", "Copy as Text"]);
    assert!(out.contains("bg-white"), "it has to be light: {out}");
    test.press("sheet-copy");
    test.has(&["+clipboard ", "secret"]);
}

#[test]
fn scanning_a_code() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.press("sheet-enter");
    test.press("sheet-scan");
    // What is in a code that nobody wanted to have scanned doesn't count.
    test.press("sheet-type");
    test.event("found", "scan text=byo1:abc");
    test.has_no(&["?join", "dp-sheet-scan"]);
    test.pages.has_camera.store(true, Ordering::Relaxed);
    test.tick(NOW + 1);
    test.has(&["label=\"Scan Code…\""]);
    test.press("sheet-scan");
    test.has(&["+code-scanner dp-scan kinds=qr"]);
    test.event("found", "scan text=https://example.org");
    let out = test.has(&["This code is for something else."]);
    assert!(!out.contains("?join"), "{out}");
    test.event("found", "scan text=7421-guitar-orbit");
    let has = [
        "-code-scanner dp-scan",
        "code=7421-guitar-orbit origin=scanned",
    ];
    test.answer("join", &has, "error=offline");
    test.has(&["can’t be reached", "+button dp-sheet-scan"]);
    // A pass is asked about first.
    test.press("sheet-scan");
    test.event("found", "scan text=BYO-GUEST1:abc");
    let out = test.has(&["Use this guest pass?"]);
    assert!(!out.contains("?join"), "{out}");
}

#[test]
fn an_answer_that_comes_late() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    let seq = Test::seq(&(test.take)(), "invite");
    test.press("sheet-cancel");
    (test.take)();
    test.send(&format!(
        ".invite {} invite=old .invite {seq} invite=late",
        seq - 1
    ));
    test.has(&["?cancel ", "invite=old", "invite=late"]);
}

#[test]
fn numbers_that_are_different() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.send("@link-invite devices:i1 state=compare digits=482915 name=X");
    test.press("sheet-no");
    test.has(&["?cancel ", "invite=i1", "-app-window dp-sheet"]);
}

#[test]
fn the_service_asks_itself() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.send("@link-invite devices:i1 state=asks name=X asked");
    test.has(&["Answer the question"]);
    test.send("@link-invite devices:i1 ~asked confirmed");
    let out = test.has(&["Confirm on the other device."]);
    assert!(!out.contains("dp-sheet-yes"), "{out}");
}

#[test]
fn the_service_ends_while_pairing() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    (test.take)();
    test.send("-link-invite devices:i1 -link-invite devices:n1 -link-account devices:account");
    let out = test.has(&["-app-window dp-sheet", "isn’t running"]);
    assert!(!out.contains("?cancel "), "{out}");
}

#[test]
fn moving_to_another_account() {
    let mut test = Test::ready(Home::Devices);
    test.act("add-device");
    test.codes("device");
    test.send("@link-invite devices:i1 state=asks name=Desk move account=Kim");
    test.has(&["Move this device to Kim’s account?", "come along"]);
    test.press("sheet-yes");
    test.has(&["?confirm ", "invite=i1"]);
}

#[test]
fn what_is_entered() {
    let mut test = Test::ready(Home::Settings);
    test.act("add-person");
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
}

#[test]
fn others_never_open_a_sheet() {
    let mut test = Test::ready(Home::Devices);
    test.send("+link-invite devices:i9 purpose=device state=compare digits=123456 name=TV");
    test.has_no(&["+app-window dp-sheet"]);
    test.go(Place::Invite("i9".into()));
    test.has(&["This device wants to be added"]);
    test.press("go-open-invite");
    test.has(&["+app-window dp-sheet", "123 456"]);
    test.event("keydown", "sheet-body key=Enter");
    test.has_no(&["?confirm"]);
    test.event("keydown", "sheet-body key=Escape");
    test.has(&["?cancel ", "invite=i9"]);
}

// -- Recovery ----------------------------------------------------------------------------------

#[test]
fn a_recovery_kit() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Recovery);
    // Nobody could say what belongs to the account then.
    let out = test.has(&["Not available without a server"]);
    assert!(!out.contains("Recovery Kit"), "{out}");
    test.act("save-kit");
    test.has_no(&["?recovery-kit"]);
    test.send("@link-account devices:account server=devices.example.org server-state=ready");
    test.has(&["Trusted people", "Recovery Kit", "note=Off"]);
    let kit = format!("text=byo1:kit server=devices.example.org words=\"{WORDS}\"");
    test.press("go-print-kit");
    test.answer("recovery-kit", &["?recovery-kit "], &kit);
    let out = test.has(&["+print-dialog dp-print path="]);
    // It is only on the page.
    assert!(!out.contains("abandon"), "{out}");
    let kept = test.pages.paper.as_ref().and_then(|p| p._kept.as_ref());
    let page = kept.unwrap().path().to_owned();
    assert!(page.exists());
    test.event("print", "print");
    test.has(&["-print-dialog dp-print"]);
    assert!(!page.exists());

    test.press("go-save-kit");
    test.answer("recovery-kit", &[], &kit);
    test.has(&["+file-dialog dp-save mode=save"]);
    let saved = test.file.clone();
    test.event("select", &format!("save paths=\"{}\"", saved.display()));
    test.has(&["-file-dialog dp-save"]);

    // With that, one has the account again on a new device.
    let mut new = Test::empty(Home::Settings);
    new.press("go-recover");
    new.has(&[
        "Another Device",
        "Trusted Person",
        "Password",
        "Recovery Kit",
    ]);
    new.press("sheet-back-kit");
    new.press("sheet-open");
    new.has(&["+file-dialog dp-kit mode=open"]);
    new.event("select", &format!("kit paths=\"{}\"", saved.display()));
    let words = format!("words=\"{WORDS}\" server=devices.example.org");
    new.answer("recover", &["-file-dialog dp-kit", &words], "error=offline");
    new.has(&["can’t be reached"]);
    let typed = WORDS.to_uppercase();
    new.event("input", &format!("in-kit value=\"{typed}\""));
    new.event("input", "in-server value=\"\"");
    new.press("sheet-next");
    new.has_no(&["?recover "]);
    new.event("input", "in-server value=devices.example.org");
    new.press("sheet-next");
    new.answer("recover", &["words=\"abandon ability"], "");
    new.has(&["-app-window dp-sheet"]);
    std::fs::remove_file(&saved).unwrap();
}

#[test]
fn a_kit_that_makes_no_sense() {
    let mut test = Test::ready(Home::Settings);
    test.send("@link-account devices:account server=devices.example.org server-state=ready");
    test.act("save-kit");
    test.answer("recovery-kit", &[], "words=\"one two\"");
    test.has(&["Can’t make a recovery kit"]);
    assert!(test.pages.paper.is_none());
    // Whoever canceled it knows.
    test.act("save-kit");
    test.answer("recovery-kit", &[], "error=cancelled");
    test.has_no(&["+alert"]);
}

#[test]
fn trusted_people() {
    let mut test = Test::ready(Home::Settings);
    test.send("@link-account devices:account server=devices.example.org recovery=none -linked-device devices:phone -linked-device devices:nas");
    // The first page says nothing about it.
    test.has_no(&["This is your only device"]);
    test.go(Place::Recovery);
    test.has(&["This is your only device."]);
    test.press("go-trust");
    // Those who only ask to be connected aren't there.
    let out = test.has(&["can recover your account", "+button dp-trust-0"]);
    assert!(!out.contains("+button dp-trust-1"), "{out}");
    test.press("trust-0");
    test.has(&["?trust ", "person=bob", "-app-window dp-sheet"]);
    test.send("@linked-person devices:bob trusted @link-account devices:account recovery=people");
    test.has(&["note=Bob", "-text dp-risk"]);
    test.press("distrust-0");
    test.has(&[".distrust devices:link person=bob"]);
}

#[test]
fn how_long_a_recovery_waits() {
    let mut test = Test::ready(Home::Settings);
    // Only a server can wait.
    test.go(Place::Recovery);
    test.has_no(&["Waiting time"]);
    test.send("@link-account devices:account server=devices.example.org server-state=online");
    test.has(&[
        "Waiting time",
        "+select dp-recovery-wait",
        "0=No waiting",
        "14=2 weeks",
        "value=3",
    ]);
    test.event("change", "recovery-wait value=7");
    test.answer("recovery-wait", &["days=7"], "error=cancelled");
    test.has_no(&["+alert"]);
    for wrong in ["2", "", "-1", "400"] {
        test.event("change", &format!("recovery-wait value=\"{wrong}\""));
    }
    test.has_no(&["?recovery-wait"]);
    // A shorter one only counts later, and can be taken back until then.
    let from = NOW + 200_000;
    test.send(&format!(
        "@link-account devices:account recovery-wait-next=1 recovery-wait-from={from}"
    ));
    test.has(&["“1 day” from ", "Cancel Change"]);
    test.press("go-keep-wait");
    test.has(&["?recovery-wait ", "days=3"]);
    test.send(
        "@link-account devices:account ~recovery-wait-next ~recovery-wait-from recovery-wait-fixed",
    );
    let out = test.has(&["Your server always uses this time.", "content=\"3 days\""]);
    assert!(!out.contains("+select"), "{out}");
}

#[test]
fn recovering_with_a_trusted_person() {
    let mut test = Test::empty(Home::Settings);
    test.press("go-recover");
    test.press("sheet-back-person");
    test.has(&["The person you trust finds both addresses", "dp-in-helper"]);
    test.event("input", "in-address value=\"ana@example.org\"");
    test.press("sheet-next");
    test.has_no(&["?recover "]);
    test.event("input", "in-helper value=\"ben@example.org \"");
    test.press("sheet-next");
    let asked = "address=ana@example.org person=ben@example.org";
    test.answer("recover", &[asked], "error=unknown");
    test.has(&["One of these addresses can’t be found"]);
    test.press("sheet-next");
    // It can take until they turn their device on.
    test.answer(
        "recover",
        &[asked, "Waiting for one of their devices"],
        "waiting",
    );
    test.send("@link-account devices:account digits=482915");
    test.has(&[
        "482 915",
        "You may have to wait",
        "Waiting for a Trusted Person",
        "Show Digits…",
    ]);
    // Who has closed it can see them again.
    test.press("sheet-cancel");
    test.press("go-digits");
    test.has(&["482 915"]);
    let wait = NOW + 86_400;
    test.send(&format!(
        "@link-account devices:account pieces=1 wait={wait}"
    ));
    test.has(&["You can use your account from", "label=Done"]);
    test.send("@link-account devices:account state=ready");
    test.has(&["-app-window dp-sheet"]);
}

#[test]
fn helping_someone_to_recover() {
    let mut test = Test::ready(Home::Settings);
    test.send("@linked-person devices:bob recovering");
    test.go(Place::People);
    test.has(&["Needs help"]);
    test.go(Place::Person("bob".into()));
    test.press("go-help");
    test.has(&["Is This “Bob”?", "Call them on a number that you know"]);
    test.event("input", "in-digits value=\"482 91\"");
    test.press("sheet-next");
    test.has_no(&["?help-recover"]);
    test.event("input", "in-digits value=\"482 915\"");
    test.press("sheet-next");
    test.answer("help-recover", &["person=bob digits=482915"], "error=wrong");
    test.has(&["This code is incorrect"]);
    test.press("sheet-next");
    test.answer("help-recover", &[], "");
    test.has(&["-app-window dp-sheet", "You’ve helped “Bob”"]);
    test.send("@linked-person devices:bob confirmed");
    test.has(&["You’ve confirmed that it’s them", "-button dp-go-help"]);
}

#[test]
fn someone_else_wants_in() {
    let mut test = Test::ready(Home::Settings);
    assert!(!test.act("refuse"));
    test.send("@link-account devices:account recovering");
    test.has(&["A new device wants to use your account"]);
    test.press("go-refuse");
    test.event("press", "ask button=yes");
    test.has(&["?refuse-recover "]);
}

#[test]
fn signing_in() {
    let mut test = Test::empty(Home::Settings);
    test.press("go-recover");
    test.press("sheet-back-password");
    test.has(&[
        "+text-field dp-in-password",
        "purpose=password",
        ".focus dp-in-address",
    ]);
    test.event("input", "in-address value=ana@example.org");
    test.press("sheet-next");
    test.has_no(&["?sign-in"]);
    test.event("input", "in-password value=\"correct horse\"");
    // Nothing of ours ever has it in a log.
    let sheet = format!("{:?}", test.pages.sheet);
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
    test.has(&["Confirm on Another Device", "482 915", "I’ve Lost Them…"]);

    test.press("sheet-no-devices");
    test.answer("recover", &["way=password"], "");
    test.has(&["Check Your Email", ".focus dp-in-mail-code"]);
    test.event("input", "in-mail-code value=\"123 456\"");
    test.press("sheet-next");
    test.answer("sign-in-code", &["code=123456"], "error=expired");
    test.has(&["The code has expired. Sign in again."]);
    test.press("sheet-next");
    let wait = NOW + 86_400;
    test.answer("sign-in-code", &[], &format!("wait={wait}"));
    test.has(&[
        "You can use your account from",
        "can refuse this until then",
        "label=Done",
    ]);
    test.press("sheet-cancel");
    test.send(&format!("@link-account devices:account wait={wait}"));
    test.has(&["You Can Use Your Account From", "Use Another Way…"]);
}

#[test]
fn numbers_after_signing_in() {
    let mut test = Test::empty(Home::Settings);
    test.act("recover");
    test.press("sheet-back-password");
    test.event("input", "in-address value=ana");
    test.event("input", "in-password value=x");
    test.press("sheet-next");
    test.answer("sign-in", &["address=ana@localhost"], "waiting invite=i1");
    let out = test.has(&[
        "Turn on one of your other devices",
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
    test.has(&["-app-window dp-sheet"]);
}

#[test]
fn an_answer_for_a_sheet_that_is_gone() {
    let mut test = Test::empty(Home::Settings);
    test.act("recover");
    test.press("sheet-back-password");
    test.event("input", "in-address value=ana@example.org");
    test.event("input", "in-password value=x");
    test.press("sheet-next");
    let seq = Test::seq(&(test.take)(), "sign-in");
    test.press("sheet-cancel");
    test.act("add-person");
    (test.take)();
    test.send(&format!(".sign-in {seq} digits=482915"));
    test.has_no(&["482"]);
    assert!(matches!(test.pages.sheet, Some(Sheet::Begin(_))));
}

#[test]
fn an_email_address_and_a_password() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Recovery);
    // Only if the server can do it
    test.has_no(&["+button dp-go-password"]);
    test.send("@link-account devices:account server=devices.example.org passwords");
    test.press("go-password");
    test.has(&["+button dp-go-password", "could try to guess the password"]);
    test.event("input", "in-email value=ana@example.org");
    test.event("input", "in-password value=longenough");
    test.event("input", "in-again value=longenouhg");
    test.has(&["The passwords are different."]);
    test.press("sheet-next");
    test.has_no(&["?set-password"]);
    test.event("input", "in-again value=longenough");
    test.press("sheet-next");
    let has = ["email=ana@example.org password=longenough"];
    test.answer("set-password", &has, "error=weak");
    test.has(&["This password is too easy to guess"]);
    test.press("sheet-next");
    test.answer("set-password", &[], "");
    test.has(&["-app-window dp-sheet"]);
    test.send("@link-account devices:account email=ana@example.org recovery=\"devices password\"");
    test.has(&["note=ana@example.org"]);
    test.press("go-forget-password");
    test.event("press", "ask button=yes");
    test.has(&[".forget-password devices:link"]);
}

#[test]
fn a_passphrase_for_remote_access() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Recovery);
    let out = test.has(&["Remote access", "+button dp-go-passphrase"]);
    assert!(!out.contains("+select dp-passphrase-when"), "{out}");
    test.press("go-passphrase");
    // The service asks for it.
    let out = test.has(&["?set-passphrase "]);
    assert!(!out.contains("+text-field"), "{out}");
    test.send("@link-account devices:account passphrase passphrase-when=month");
    test.has(&["+select dp-passphrase-when", "value=month"]);
    test.event("change", "passphrase-when value=always");
    test.has(&["?remote-access ", "ask=always"]);
    test.event("change", "passphrase-when value=never");
    test.has_no(&["?remote-access"]);
    test.press("go-forget-passphrase");
    test.event("press", "ask button=yes");
    test.has(&[".forget-passphrase devices:link"]);
}

#[test]
fn a_server() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Recovery);
    test.has(&["No server", "Use a Server…"]);
    assert!(!test.act("remove-server"));
    test.press("go-change-server");
    test.has(&["It can’t read what they send"]);
    test.event("input", "in-server value=\"not a server\"");
    test.press("sheet-next");
    let out = test.has(&["Enter an address such as"]);
    assert!(!out.contains("?server"), "{out}");
    test.event("input", "in-server value=devices.example.org");
    test.press("sheet-next");
    test.answer(
        "server",
        &["address=devices.example.org"],
        "error=invitation",
    );
    test.has(&["This server requires an invitation", "dp-in-invitation"]);
    test.event("input", "in-invitation value=maple");
    test.press("sheet-next");
    let asked = "address=devices.example.org invitation=maple";
    test.answer("server", &[asked], "");
    test.has(&["-app-window dp-sheet"]);
    test.send("@link-account devices:account server=devices.example.org server-state=online");
    test.has(&["label=devices.example.org", "note=Connected"]);
    test.press("go-remove-server");
    test.event("press", "ask button=yes");
    test.has(&["?server ", "address="]);
}

#[test]
fn what_was_changed() {
    let mut test = Test::ready(Home::Settings);
    test.send(&format!(
        "+link-change devices:c1 what=password device=devices:phone until={}",
        NOW + 80_000
    ));
    test.go(Place::Recovery);
    test.has(&["Changed on “Phone”", "+button dp-refuse-change-0"]);
    test.press("refuse-change-0");
    test.event("press", "ask button=yes");
    test.has(&["?refuse-change ", "change=c1"]);
    test.act("delete-account");
    let out = test.has(&["Delete your account?"]);
    assert!(!out.contains("?delete-account"), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?delete-account "]);
}

// -- The account -------------------------------------------------------------------------------

#[test]
fn the_account() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Account);
    let out = test.has(&[
        "content=Ana",
        "+button link-recovery",
        "+button link-together",
        "+button link-shared-folders",
        "This device",
        "Add Device…",
        "Sign Out…",
    ]);
    // What isn't on it any more
    for one in ["+switch", "+select", "Server", "Bob"] {
        assert!(!out.contains(one), "{one} in {out}");
    }
    // The first is Attic or Phone, but never this one.
    test.press("show-0");
    test.has(&["Without asking", "Lost Device…"]);
    test.go(Place::Account);
    test.press("go-this");
    test.has(&["Remove This Device…"]);
    test.go(Place::Account);
    test.press("go-rename-account");
    test.event("press", "ask button=yes text=\"Ana Silva\"");
    test.has(&["?rename-account ", "name=\"Ana Silva\""]);
    test.press("go-sign-out");
    let out = test.has(&["Sign out on this device?"]);
    assert!(!out.contains("?remove"), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?remove ", "device=here"]);
}

#[test]
fn rows_for_other_pages() {
    let mut test = Test::ready(Home::Settings);
    let mut page = Page::new(());
    test.pages.pause_row(&mut page);
    test.pages.receiving_row(&mut page);
    test.pages.notices_rows(&mut page);
    page.send(&test.out);
    let out = test.has(&["+switch dp-pause", "Allow for 10 Minutes"]);
    assert!(!out.contains("+checkbox"), "nobody has asked yet: {out}");
    test.event("change", "pause checked=true");
    test.has(&["?pause ", "on=true"]);
    test.press("go-receive");
    test.has(&["?receive-nearby ", "seconds=600"]);
    let until = NOW + 540;
    test.send(&format!("@link-account devices:account receiving={until}"));

    test.pages.load_notices();
    let out = test.has(&["to=device:phone", "to=device:nas"]);
    assert!(
        !out.contains("device:bobs") && !out.contains("device:here"),
        "{out}"
    );
    let last = Test::seq(&out, "grants");
    for seq in [last - 1, last] {
        let always = r#"grants='[{"feature":"notifications","answer":"always"}]'"#;
        test.send(&format!(".grants {seq} {always}"));
    }
    let mut page = Page::new(());
    test.pages.receiving_row(&mut page);
    test.pages.notices_rows(&mut page);
    page.send(&test.out);
    test.has(&[
        "9 minutes remaining",
        "label=Phone checked",
        "label=Attic checked",
    ]);
    let own = test.pages.model().own_devices();
    let at = own.iter().position(|d| d.id == "phone").unwrap();
    test.event("change", &format!("notices-{at} checked=false"));
    test.answer(
        "grant",
        &["to=device:phone feature=notifications answer=never"],
        "",
    );
    test.has(&["?grants "]);
}

#[test]
fn pages_of_the_other_app() {
    let mut test = Test::ready(Home::Devices);
    assert!(test.act("account"));
    assert!(test.pages.is_leaving());
    test.answer("open", &["url=byo-settings:account"], "");
    test.act("get-help");
    test.answer("open", &["url=byo-settings:management"], "error=no-app");
    test.has(&["Can’t open this"]);
    test.event("press", "ask button=ok");
    assert!(!test.pages.is_leaving());
    // Old addresses still lead to where these things are now.
    for (url, to) in [
        ("byo-devices:bob", "byo-settings:people?id=person%3Abob"),
        (
            "byo-devices:person:bob",
            "byo-settings:people?id=person%3Abob",
        ),
        ("byo-devices:choir", "byo-settings:people?id=group%3Achoir"),
        ("byo-devices:shared-folders", "byo-settings:shared-folders"),
        (
            "byo-devices:own",
            "byo-settings:people?id=allowed%3Agroup%3Aown",
        ),
        (
            "byo-devices:share-folder?path=/a%20b",
            "byo-settings:shared-folders?path=/a%20b",
        ),
    ] {
        assert!(test.pages.open_address(url), "{url}");
        test.has(&["?open ", to]);
    }
    assert_eq!(*test.pages.place(), Place::This);
    for (url, place) in [
        ("byo-devices:phone", Place::Device("phone".into())),
        ("byo-devices:this", Place::This),
    ] {
        assert!(test.pages.open_address(url), "{url}");
        assert_eq!(*test.pages.place(), place);
    }
    assert!(!test.pages.open_address("byo-devices:byo1:abc"));
    test.has_no(&["?join", "+app-window dp-sheet"]);
}

#[test]
fn an_address_that_comes_before_its_object() {
    let mut test = Test::new(Home::Settings);
    test.send("+link-account devices:account state=ready");
    assert!(
        !test
            .pages
            .open_address("byo-settings:people?id=person%3Abob")
    );
    test.send("+linked-person devices:bob name=Bob state=accepted");
    assert_eq!(*test.pages.place(), Place::Person("bob".into()));
    // Someone who is only there much later doesn't take the page away.
    assert!(
        !test
            .pages
            .open_address("byo-settings:people?id=person%3Akim")
    );
    test.pages.now = NOW + 60;
    test.send("+linked-person devices:eve name=Eve state=accepted");
    test.send("+linked-person devices:kim name=Kim state=accepted");
    assert_eq!(*test.pages.place(), Place::Person("bob".into()));
}

// -- Devices -----------------------------------------------------------------------------------

#[test]
fn this_device() {
    let mut test = Test::ready(Home::Devices);
    test.go(Place::This);
    let out = test.has(&["content=Laptop", "This device", "Settings…"]);
    for one in ["form-group", "+switch", "Pause", "Server"] {
        assert!(!out.contains(one), "{one} in {out}");
    }
}

#[test]
fn what_a_device_can_do() {
    let mut test = Test::ready(Home::Devices);
    test.go(Place::Device("phone".into()));
    let out = test.has(&["content=Online", "+button dp-go-send", "label=Ring"]);
    assert!(
        !out.contains("dp-go-files") && !out.contains("4 ms"),
        "{out}"
    );
    test.press("go-ring");
    test.answer("ring", &[" devices:link device=phone"], "error=offline");
    test.has(&["Can’t ring this device", "can’t be reached"]);
    test.press("go-send");
    test.has(&["+file-dialog dp-files mode=open", "Send to “Phone”"]);
    test.event("select", "files paths=\"/home/ana/a b\\n/c\"");
    test.has(&[
        "?send ",
        " transfer:all device=phone paths=\"/home/ana/a b\\n/c\"",
    ]);

    test.go(Place::Device("nas".into()));
    test.has(&["Last seen 5 minutes ago"]);
    // It isn't there, but files can wait for it.
    assert!(!test.pages.can("files") && test.pages.can("send"));
    test.send("@linked-device devices:nas state=online");
    test.press("go-files");
    test.has(&[
        "?open ",
        " apps:opener paths=remote://nas/ type=inode/directory",
    ]);
    test.press("go-terminal");
    test.has(&["?launch ", " apps:byo-terminal url=byo-device:nas"]);
}

#[test]
fn without_asking() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Device("phone".into()));
    let shell = r#"grants='[{"feature":"shell","answer":"always","from":"device:phone"}]'"#;
    test.answer("grants", &["to=device:phone"], shell);
    let out = test.has(&[
        "Without asking, “Phone” can",
        "Otherwise, this device asks first.",
        "+switch dp-can-shell checked=true",
        "+switch dp-can-screen checked=false",
        "+switch dp-can-control checked=false",
        "More…",
    ]);
    // Everything else is one page further.
    assert!(!out.contains("+select"), "{out}");
    test.event("change", "can-control checked=true");
    test.has(&["to=device:phone feature=control answer=always"]);
    test.event("change", "can-shell checked=false");
    test.has(&["to=device:phone feature=shell answer=default"]);
    test.event("change", "can-agents checked=true");
    test.has_no(&["?grant "]);

    test.press("go-allowed");
    assert_eq!(*test.pages.place(), Place::Allowed("device:phone".into()));
    test.answer("grants", &["to=device:phone"], shell);
    let out = test.has(&[
        "+select dp-grant-shell",
        "+select dp-grant-clipboard",
        "For All My Devices",
    ]);
    assert!(!out.contains("New choices last"), "{out}");

    // Devices only has a button for all of that.
    let mut test = Test::ready(Home::Devices);
    test.go(Place::Device("phone".into()));
    test.has_no(&["dp-can-shell", "Remove…"]);
    test.press("go-device-settings");
    test.has(&["byo-settings:people?id=device%3Aphone"]);
    let mut test = Test::ready(Home::Settings);
    test.pages
        .open_address("byo-settings:people?id=device%3Abobs");
    assert_eq!(*test.pages.place(), Place::Device("bobs".into()));
    test.go(Place::Device("bobs".into()));
    test.has(&["Permissions"]);
}

#[test]
fn used_and_refused() {
    let mut test = Test::ready(Home::Devices);
    test.send(&format!(
        "+link-refusal devices:r1 device=devices:bobs feature=send time={}
         +link-refusal devices:r2 device=devices:bobs feature=future time={}
         +link-use devices:u1 device=devices:bobs feature=screen time={}
         +link-use devices:u2 device=devices:phone feature=send time={}",
        NOW - 60,
        NOW - 90,
        NOW - 3600,
        NOW - 3600
    ));
    test.go(Place::Allowed("device:bobs".into()));
    test.answer("grants", &["to=device:bobs"], "grants='[]'");
    let out = test.has(&[
        "Used recently",
        "Saw your screen",
        "1 hour ago",
        "Not allowed",
    ]);
    assert!(!out.contains("Sent you something"), "{out}");
    let own = test.pages.model.refusals.iter().position(|r| r.id == "r1");
    test.press(&format!("refused-{}", own.unwrap()));
    test.has(&["Always Allow"]);
    test.event("press", "ask button=yes");
    test.has(&[
        "to=device:bobs feature=send answer=always",
        "?forget-refusal ",
        "refusal=r1",
    ]);
    // Nobody can allow for good what this version doesn't know.
    let other = test.pages.model.refusals.iter().position(|r| r.id == "r2");
    test.press(&format!("refused-{}", other.unwrap()));
    let out = test.has(&["Ask Me Again"]);
    assert!(!out.contains("Always Allow"), "{out}");
    test.event("press", "ask button=again");
    test.has(&["?forget-refusal ", "refusal=r2"]);
}

#[test]
fn replacing_and_losing_devices() {
    let mut test = Test::ready(Home::Devices);
    test.act("replace");
    test.press("old-0");
    let out = test.has(&["with this device?", "+alert dp-ask"]);
    assert!(!out.contains("?replace-device"), "{out}");
    test.event("press", "ask button=yes");
    // Whoever doesn't enter the password knows that.
    test.answer("replace-device", &["old="], "error=cancelled");
    test.has_no(&["anceled on the other"]);
    test.press("sheet-cancel");

    test.go(Place::Device("nas".into()));
    test.press("go-lost");
    let out = test.has(&["Lost “Attic”", "It isn’t online", ".focus dp-in-message"]);
    assert!(!out.contains("Erase"), "{out}");
    test.event("input", "in-message value=\"Call Ana\"");
    test.press("sheet-next");
    test.answer("lost", &["device=nas do=lock message=\"Call Ana\""], "");
    test.has(&["-app-window dp-sheet"]);
    test.press("go-lost");
    test.press("sheet-lost-remove");
    let out = test.has(&["You can’t ring or lock this device afterwards."]);
    assert!(!out.contains("do=sign-out"), "{out}");
    test.event("press", "ask button=yes");
    test.answer("lost", &["do=sign-out"], "");
    test.send("@linked-device devices:nas lost=locked");
    test.has(&["Locked, because it’s lost"]);
    test.press("go-found");
    test.has(&["?lost ", "do=found"]);
}

#[test]
fn removing() {
    let mut test = Test::ready(Home::Devices);
    test.go(Place::Device("phone".into()));
    test.act("remove");
    test.has(&["Remove “Phone” from your devices?", "only-people"]);
    test.event("press", "ask button=cancel");
    test.has_no(&["?remove"]);
    test.act("remove");
    test.event("press", "ask button=yes");
    test.has(&["?remove ", "device=phone"]);
    test.send("-linked-device devices:phone");
    assert_eq!(*test.pages.place(), Place::This);
}

#[test]
fn a_guest_with_a_pass() {
    // Also without an account
    let mut test = Test::empty(Home::Devices);
    test.enter_code();
    test.event("input", "in-code value=byo-guest1:AbC");
    test.press("sheet-next");
    test.answer(
        "join",
        &["purpose=guest", "text=byo-guest1:AbC"],
        "invite=g1",
    );
    test.send("+link-invite devices:g1 purpose=guest way=text state=waiting");
    test.send("@link-invite devices:g1 state=done name=TV");
    test.has(&["-app-window dp-sheet"]);
    let until = NOW + 9000;
    test.send(&format!(
        "+linked-device devices:tv name=TV kind=tv state=online guest may=\"play print\" services=player until={until}"
    ));
    test.has(&["title=\"Guest passes\"", "Play and Print", "Until "]);

    // Opened, not entered. Nothing happens by itself, nor with Enter.
    let mut test = Test::ready(Home::Devices);
    test.pages.open_address("BYO-GUEST1:ABC");
    test.has(&["Use this guest pass?", "+button dp-sheet-yes"]);
    test.event("keydown", "sheet-body key=Enter");
    test.has_no(&["?join"]);
    test.press("sheet-yes");
    let has = ["purpose=guest", "text=BYO-GUEST1:ABC"];
    test.answer("join", &has, "error=known");
    test.has(&["You’re already connected with this device."]);
    test.press("sheet-yes");
    test.answer("join", &["purpose=guest"], "invite=i2");
    test.send("+link-invite devices:i2 purpose=guest way=text state=failed error=expired");
    test.has(&["This guest pass has ended."]);
    test.press("sheet-cancel");
    test.send(&format!(
        "+linked-device devices:tv name=TV kind=tv state=online guest may=play until={until}"
    ));
    test.go(Place::Device("tv".into()));
    let out = test.has(&["You’re a guest here: Play"]);
    assert!(!out.contains("?grants "), "{out}");
}

// -- Family, groups and people -----------------------------------------------------------------

#[test]
fn the_first_member_makes_the_family() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Family);
    test.has(&["set limits for children", "Add Member…"]);
    test.press("go-family-member");
    test.has(&["+segmented dp-member-role", "0=Bob", "new=Someone else"]);
    // Bob is known already.
    test.event("change", "member-who value=0");
    test.event("change", "member-trusted checked=true");
    test.press("sheet-next");
    test.answer(
        "create-group",
        &["kind=family name=Family"],
        "group=devices:lee",
    );
    test.send(
        "+linked-group devices:lee name=Family kind=family shared role=organizer state=member",
    );
    test.answer("invite-member", &["group=lee person=bob role=adult"], "");
    test.has(&["-app-window dp-sheet", "?trust ", "person=bob"]);
}

#[test]
fn someone_new_for_the_family() {
    let mut test = Test::family();
    test.go(Place::Family);
    test.press("go-add-member");
    test.press("sheet-next");
    test.codes("person");
    test.send("@link-invite devices:i1 state=asks name=Kim");
    test.press("sheet-yes");
    test.send("@link-invite devices:i1 state=done");
    (test.take)();
    test.send("+linked-person devices:kim name=Kim state=accepted");
    let out = test.has(&["?invite-member ", "group=lee person=kim role=adult"]);
    // Nobody has checked that.
    assert!(!out.contains("?trust"), "{out}");
}

#[test]
fn members_and_roles() {
    let mut test = Test::family();
    test.go(Place::Family);
    let out = test.has(&[
        "Everyone sees the same members",
        "Organizer",
        "What members can do",
        "To leave, make someone else an organizer first.",
    ]);
    assert!(
        !out.contains("+select"),
        "roles are on the pages of members: {out}"
    );
    // Ben is the first one, and has to agree to some things.
    test.press("show-0");
    assert_eq!(*test.pages.place(), Place::Person("ben".into()));
    test.event("change", "role-0 value=adult");
    test.has(&["?role ", "group=lee person=ben role=adult"]);
    test.go(Place::Person("bob".into()));
    test.event("change", "role-0 value=organizer");
    let out = test.has(&["Make “Bob” an organizer of the family?"]);
    assert!(!out.contains("?role "), "{out}");
    test.event("press", "ask button=yes");
    test.has(&["?role ", "person=bob role=organizer"]);
    test.press("expel-0");
    test.event("press", "ask button=yes");
    test.has(&["?remove-member ", "group=lee person=bob"]);

    test.go(Place::Family);
    assert!(!test.act("leave-group"));
    test.send("@group-member devices:m2 role=organizer");
    test.press("go-leave-group");
    test.event("press", "ask button=yes");
    test.has(&["?leave-group ", "group=lee"]);
    // Others can't change anything.
    test.send("@linked-group devices:lee role=adult");
    test.go(Place::Person("ben".into()));
    test.event("change", "role-0 value=adult");
    test.press("expel-0");
    test.has_no(&["?role", "+alert"]);
}

#[test]
fn an_invitation() {
    let mut test = Test::ready(Home::Settings);
    test.send(
        "+linked-group devices:lee name=Lee kind=family shared role=child state=invited by=devices:bob
         +group-member devices:m1 group=devices:lee person=devices:bob name=Bob role=organizer state=member",
    );
    test.go(Place::People);
    test.has(&["title=Requests", "Invitation"]);
    test.go(Place::Family);
    test.press("go-invited");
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
    test.go(Place::Rules);
    test.has(&["Adults who decide", "Ask an adult"]);
}

#[test]
fn different_for_children() {
    let mut test = Test::family();
    test.go(Place::Family);
    test.press("go-allowed");
    assert_eq!(*test.pages.place(), Place::Allowed("group:lee".into()));
    let out = test.has(&["to=group:lee/child"]);
    let last = Test::seq(&out, "grants");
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
    test.has(&["+segmented dp-who", "value=children"]);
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
    test.go(Place::Family);
    test.has(&["title=Requests", "“Ben” wants to add “Mia Chen”"]);
    test.press("yes-0");
    test.has(&["?answer-child ", "question=q1 allow=true"]);
    test.pages.open_address("byo-devices:q1");
    assert_eq!(*test.pages.place(), Place::Question("q1".into()));
    test.press("go-allow");
    test.has(&["question=q1 allow=true"]);
    test.send("@group-question devices:q1 what=fly");
    assert!(!test.act("allow"));
    test.press("yes-0");
    test.has_no(&["?answer-child"]);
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
    test.has_no(&["?limit"]);
}

#[test]
fn the_device_of_a_child() {
    let mut test = Test::family();
    test.go(Place::Family);
    test.press("go-add-member");
    test.event("change", "member-role value=child");
    test.press("sheet-next");
    test.has(&["Child’s Name"]);
    test.event("input", "in-name value=Eli");
    test.press("sheet-next");
    let out = test.has(&[
        "purpose=child way=code group=lee name=Eli",
        "Set Up for a Child….",
    ]);
    assert!(
        !out.contains("dp-in-code"),
        "it is only entered there: {out}"
    );
    let seq = Test::seq(&out, "invite");
    test.send(&format!(".invite {} invite=c1", seq - 1));
    test.send("+link-invite devices:c1 purpose=child state=asks name=Tablet");
    let out = test.has(&[
        "Set up “Tablet” for “Eli”?",
        "can get around these rules",
        "+switch dp-child-manage",
    ]);
    assert!(!out.contains("dp-may-"), "{out}");
    test.press("sheet-yes");
    test.has(&["invite=c1 manage=true", "Confirm on the child’s device."]);

    let mut new = Test::empty(Home::Settings);
    new.press("go-for-child");
    new.event("input", "in-code value=7421-guitar-orbit");
    new.press("sheet-next");
    new.answer("join", &["purpose=child"], "invite=c1");
    new.send("+link-invite devices:c1 purpose=child state=asks name=Ana");
    new.has(&[
        "Set up this device for a child?",
        "“Ana” and the other adults",
    ]);
    new.press("sheet-yes");
    let out = new.has(&["?confirm ", "An adult has to confirm this on their device."]);
    assert!(!out.contains("manage=") && !out.contains("allow="), "{out}");
}

#[test]
fn everyone() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::People);
    let out = test.has(&[
        "title=Requests",
        "Wants to connect",
        "title=Groups",
        "Choir",
        "Add Person…",
    ]);
    assert!(
        !out.contains("Blocked") && !out.contains("Guest passes"),
        "{out}"
    );
    // Eve is the first, as she asks for something, and then Bob.
    test.press("show-0");
    assert_eq!(test.pages.take_move(), Some(Place::Person("eve".into())));
    test.has(&["Wants to connect with you"]);
    test.press("go-accept");
    test.has(&["?confirm ", "person=eve"]);
    test.go(Place::People);
    test.press("show-1");
    assert_eq!(*test.pages.place(), Place::Person("bob".into()));
    test.has(&["Not verified", "Bob’s Tablet"]);
    // Friends is the first list.
    test.event("change", "in-group-1 checked=true");
    test.has(&["?put ", "person=bob groups=\"friends choir\""]);
    test.press("go-compare");
    test.answer("invite", &["way=compare", "person=bob"], "invite=c1");
    test.send("+link-invite devices:c1 purpose=person state=compare digits=111222 name=Bob");
    let out = test.has(&["111 222", "in a call, not in a message"]);
    assert!(!out.contains("dp-may"), "{out}");
    test.event("close", "sheet");
    // His devices are in the other app.
    test.press("show-0");
    test.has(&["url=byo-devices:bobs"]);
    test.act("block");
    test.event("press", "ask button=yes");
    test.has(&["?block ", "person=bob"]);
}

#[test]
fn someone_whose_account_was_recovered() {
    let mut test = Test::ready(Home::Settings);
    test.send("@linked-person devices:bob recovered");
    test.go(Place::Person("bob".into()));
    test.has(&[
        "The account of “Bob” was recovered",
        "Compare the numbers with “Bob” again",
    ]);
    test.press("go-compare");
    test.has(&["?invite ", "way=compare"]);
    // Until that was done
    test.send("@linked-person devices:bob verified");
    test.has(&["-form-group dp-was-recovered"]);
}

#[test]
fn levels_for_people() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Person("bob".into()));
    test.answer("grants", &["to=person:bob"], "grants='[]'");
    let out = test.has(&["Messages and files only", "value=shared"]);
    assert!(!out.contains("dp-grant-"), "{out}");
    test.event("change", "level value=basic");
    let out = test.has(&[
        "to=person:bob feature=shares answer=never",
        "to=person:bob feature=sync answer=never",
        "to=person:bob feature=print answer=never",
    ]);
    assert_eq!(out.matches("?grant ").count(), 3, "{out}");
    let never =
        |name: &str| format!(r#"{{"feature":"{name}","answer":"never","from":"person:bob"}}"#);
    let all = ["shares", "sync", "print"].map(never).join(",");
    test.pages.load_grants();
    test.answer("grants", &[], &format!("grants='[{all}]'"));
    test.has(&["value=basic"]);
    // Nothing that is never allowed gets possible.
    test.event("change", "level value=shared");
    let out = test.has(&["answer=default"]);
    assert!(!out.contains("answer=always"), "{out}");
    test.pages.load_grants();
    let control = r#"grants='[{"feature":"control","answer":"always","from":"person:bob"}]'"#;
    test.answer("grants", &[], control);
    test.has(&["value=custom", "Custom Permissions"]);
    test.event("change", "level value=everything");
    test.has_no(&["?grant "]);
    test.event("change", "level value=custom");
    assert_eq!(*test.pages.place(), Place::Allowed("person:bob".into()));
}

#[test]
fn allowing_things() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Allowed("person:bob".into()));
    test.answer(
        "grants",
        &["to=person:bob"],
        r#"grants='[{"feature":"print","answer":"never","from":"person:bob"}]'"#,
    );
    let out = test.has(&["+select dp-grant-print", "value=never", "Ask (default)"]);
    // Never for friends, so nobody has to think about it.
    assert!(!out.contains("dp-grant-clipboard"), "{out}");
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
    test.has_no(&["?grant "]);
}

#[test]
fn an_answer_that_makes_no_sense() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Group("choir".into()));
    test.has(&["Only you can see this list"]);
    test.press("go-allowed");
    test.answer("grants", &["to=group:choir"], "grants=nonsense");
    test.has(&["Can’t find out what is allowed"]);
}

#[test]
fn a_contact_for_someone() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Person("bob".into()));
    test.press("go-contact");
    // Someone who is called the same is there right away.
    test.answer(
        "complete",
        &["text=Bob kind=email", "kind=phone"],
        "names=\"Bob May\" values=\"556\" ids=c8",
    );
    test.has(&["label=\"Bob May\""]);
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
    test.has_no(&["?photo"]);
}

#[test]
fn what_a_group_knows() {
    let mut test = Test::ready(Home::Settings);
    test.send(
        "+linked-group devices:flat name=Flat kind=household shared role=adult state=member devices=phone",
    );
    test.go(Place::Group("flat".into()));
    test.has(&["Devices that this group knows", "+switch dp-known-2"]);
    // The first is this one, then Attic and Phone.
    test.event("change", "known-0 checked=true");
    test.has(&["?group-devices ", "group=flat devices=\"here phone\""]);
    test.event("change", "known-2 checked=false");
    test.has(&["devices=\"\""]);
}

#[test]
fn guest_passes() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::People);
    test.press("go-guest");
    (test.take)();
    test.press("sheet-next");
    test.has_no(&["?invite"]);
    test.event("change", "guest-print checked=true");
    test.event("change", "guest-play checked=true");
    test.event("change", "guest-shell checked=true");
    test.press("sheet-next");
    let has = ["purpose=guest", "features=\"print play\""];
    test.answer("invite", &has, "invite=g1");
    test.send(&format!(
        "+link-invite devices:g1 purpose=guest features=\"play print\" text=byo-guest1:abc state=waiting until={}",
        NOW + 9000
    ));
    test.has(&["+view dp-pair-picture", "Valid until", "Play and Print"]);
    test.press("sheet-copy");
    test.has(&["+clipboard ", "secret"]);
    test.press("sheet-cancel");
    test.press("end-pass-0");
    test.has(&["?cancel ", "invite=g1"]);
}

// -- Help and management -----------------------------------------------------------------------

#[test]
fn getting_help() {
    let mut test = Test::ready(Home::Settings);
    test.act("get-help");
    // The code is there at once.
    let has = [
        "?get-help ",
        "way=code",
        "+button dp-helper-0",
        "Nobody from a bank",
    ];
    test.answer("get-help", &has, "code=7421-guitar-orbit until=1800000300");
    test.has(&["7421-guitar-orbit"]);
    test.send("+help-session devices:h1 state=waiting");
    test.press("helper-0");
    test.answer("get-help", &["person=bob"], "error=offline");
    test.has(&["can’t be reached"]);
    test.send("+help-session devices:h2 name=Sam state=active control");
    let out = test.has(&["-app-window dp-sheet"]);
    // The code isn't needed any more, but the one who helps stays.
    assert!(
        out.contains("session=h1") && !out.contains("session=h2"),
        "{out}"
    );
    test.send("-help-session devices:h1");
    test.go(Place::Management);
    test.has(&["Sees and controls this device"]);
    test.send("@help-session devices:h2 elevated");
    test.has(&["Can make administrator changes"]);
    test.press("stop-help-0");
    test.has(&["?end-help ", "session=h2"]);

    test.act("help-someone");
    test.event("input", "in-help-code value=\"7421 Guitar orbit\"");
    test.press("sheet-next");
    test.answer("give-help", &["code=7421-guitar-orbit"], "");
    test.has(&["-app-window dp-sheet"]);
}

#[test]
fn who_manages_this_device() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Management);
    let log = r#"log='[{"who":"Sam","time":1799992800,"did":["Restarted"]}]'"#;
    test.answer("management-log", &["Nobody", "only-people=here"], log);
    test.has(&["label=Sam", "note=Restarted", "2 hours ago"]);
    test.press("go-allow-management");
    // Own devices are first: Attic, then Phone. Eve isn't connected yet.
    let out = test.has(&["+button dp-manager-2", "only-people=here"]);
    assert!(!out.contains("+button dp-manager-3"), "{out}");
    test.press("manager-2");
    test.answer("allow-management", &["to=person:bob"], "");
    test.has(&["-app-window dp-sheet"]);
    test.send("+link-manager devices:m1 to=person:bob name=Bob");
    test.has(&["?management-log ", "+button dp-forbid-0"]);
    test.press("forbid-0");
    test.has(&["to manage this device any more?", "only-people=here"]);
    test.event("press", "ask button=yes");
    test.has(&["?forbid-management ", "to=person:bob"]);
    test.press("go-setup-code");
    test.event("input", "in-setup-code value=abc-def");
    test.press("sheet-next");
    test.has(&["?allow-management ", "code=abc-def"]);
    // It isn't one of the ordinary things that one allows.
    assert!(features::find("manage").is_none());
}

#[test]
fn managing_other_devices() {
    let mut test = Test::ready(Home::Devices);
    let office = "+linked-group devices:office name=Office kind=team shared role=administrator state=member
         +group-member devices:g1 group=devices:office person=devices:bob name=Bob role=member state=member
         @linked-device devices:bobs manage=\"status restart\"
         +linked-device devices:desk name=Desk person=devices:bob state=online manage=\"status restart install\"";
    test.send(office);
    test.go(Place::Device("desk".into()));
    let out = test.has(&["You can manage this device", "+button dp-go-task-restart"]);
    assert!(!out.contains("go-task-lock"), "{out}");
    assert!(!test.act("task-lock"));
    test.press("go-task-status");
    let text = "text=\"Up 3 days\\nNo updates\"";
    test.answer("manage", &["device=desk task=status"], text);
    test.has(&["Up 3 days"]);
    test.press("sheet-cancel");
    test.press("go-task-install");
    test.event("press", "ask button=yes value=\"\" text=inkscape");
    test.has(&["?manage "]);

    let mut test = Test::ready(Home::Settings);
    test.send(office);
    test.go(Place::Group("office".into()));
    test.has(&["Devices that you manage", "Create Setup Code…"]);
    assert!(!test.pages.can("task-restart"));
    test.event("change", "managed-0 checked=true");
    test.event("change", "managed-1 checked=true");
    // Only one of them can do that.
    assert!(!test.pages.can("task-install"));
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
    // Bob is the only member, so these are his tablet and Desk.
    test.press("show-2");
    test.has(&["url=byo-devices:desk"]);
    test.press("go-team-code");
    test.answer("setup-code", &["group=office"], "code=abc-def");
    test.has(&["abc-def"]);
}

// -- Everything --------------------------------------------------------------------------------

#[test]
fn hostile_names() {
    let mut test = Test::ready(Home::Devices);
    let long = "x".repeat(5000);
    test.send(&format!(
        "+linked-device devices:odd name=\"a\\nb\u{202e}{long}\" own services=\"{long}\" seen=99999999999999999 rtt=nan"
    ));
    let device = test.pages.model.device("odd").unwrap();
    assert!(device.name.starts_with("abx") && device.name.len() <= 80);
    test.go(Place::Device("odd".into()));
}

/// Whatever is shown, each ID is one of ours, so that nothing gets mixed up with what the app has.
#[test]
fn ids_are_ours() {
    let mut test = Test::family();
    let places = [
        Place::Account,
        Place::Recovery,
        Place::Family,
        Place::People,
        Place::Management,
        Place::Person("ben".into()),
        Place::Group("choir".into()),
        Place::Allowed("person:bob".into()),
    ];
    for place in places {
        test.go(place);
        let out = (test.take)();
        for part in out.split('+').skip(1) {
            let mut words = part.split_whitespace();
            let (kind, id) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let is_object =
                kind.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !kind.is_empty();
            let is_ours = id.starts_with("dp-") || id.starts_with("link-");
            assert!(!is_object || is_ours, "{kind} {id}");
        }
    }
}

#[test]
fn no_words_that_nobody_knows() {
    for source in [
        include_str!("sheets.rs"),
        include_str!("words.rs"),
        include_str!("draw/account.rs"),
        include_str!("draw/people.rs"),
        include_str!("draw/groups.rs"),
        include_str!("draw/devices.rs"),
        include_str!("draw/help.rs"),
    ] {
        let source = source.to_lowercase();
        for word in ["shamir", "seed", "mnemonic", "get back in"] {
            assert!(!source.contains(word), "{word}");
        }
    }
}

#[test]
fn closing() {
    let mut test = Test::ready(Home::Settings);
    test.act("add-device");
    test.codes("device");
    test.pages.close();
    test.has(&["?cancel ", "invite=i1", "invite=n1"]);
    assert_eq!(test.pages.wait(), None);
}

/// It is never longer than until the end of tomorrow.
#[test]
fn how_long_guests_stay() {
    let (today, tomorrow) = (
        steps::end_of_day(NOW, false).unwrap(),
        steps::end_of_day(NOW, true).unwrap(),
    );
    assert!(today >= NOW && today < tomorrow && tomorrow - NOW < 50 * 3600);
}

#[test]
fn the_account_says_which_devices_need_attention() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Account);
    test.send(
        "+linked-device devices:new name=\"New Laptop\" own state=online unconfirmed joined=password
         @linked-device devices:nas lost=locked",
    );
    test.has(&[
        "“New Laptop” was added with email and password",
        "Not confirmed",
        "Lost",
    ]);
    test.press("go-review");
    test.has(&["Confirm…"]);
    assert_eq!(*test.pages.place(), Place::Device("new".into()));
}

#[test]
fn whoever_helps_finds_the_addresses() {
    let mut test = Test::ready(Home::Settings);
    test.go(Place::Person("bob".into()));
    test.has_no(&["You can help to recover this account"]);
    test.send(
        "@link-account devices:account address=ana@example.org
         @linked-person devices:bob trusts-me address=bob@example.org",
    );
    test.has(&[
        "You can help to recover this account",
        "their account (bob@example.org)",
        "yours (ana@example.org)",
    ]);
}

#[test]
fn a_kit_in_front_of_the_camera() {
    let mut test = Test::empty(Home::Settings);
    test.pages.has_camera.store(true, Ordering::Relaxed);
    test.press("go-recover");
    test.press("sheet-back-kit");
    test.has(&["label=\"Scan Code…\""]);
    test.press("sheet-scan");
    test.has(&["+code-scanner dp-scan", "Hold the page"]);
    test.event("found", "scan text=byo1:abc");
    let out = test.has(&["This code is for something else."]);
    assert!(!out.contains("?recover "), "{out}");
    test.event("found", "scan text=BYO-RECOVERY1:ABC");
    test.has(&["doesn’t say where your account is"]);
    let code = "BYO-RECOVERY1:ABC/DEVICES.EXAMPLE.ORG";
    test.event("found", &format!("scan text={code}"));
    // It sees the same code many times.
    test.event("found", &format!("scan text={code}"));
    let asked = format!("words={code}");
    let out = test.has(&[&asked]);
    assert_eq!(out.matches("?recover ").count(), 1, "{out}");
    let seq = Test::seq(&out, "recover");
    test.send(&format!(".recover {seq} error=unknown"));
    test.has(&["This server has no account"]);
}
