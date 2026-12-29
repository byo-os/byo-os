use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(Contacts, Box<dyn Fn() -> String>);

const PEOPLE: &str = "count=3 ids=\"a\\nb\\nc\" names=\"Ana Silva\\nBo Lund\\nBo Lund\" \
                      sorts=\"Silva Ana\\nLund Bo\\nLund Bo\" companies=\"Bakery\\n\\n\" \
                      emails=\"ana@example.org\\nbo@example.org\\n\" phones=\"\\n\\n\" \
                      books=\"in-x\\nin-x\\nin-x\" photos=\"\\n\\n\" groups=\"Family\\nWork\"";

const ANA: &str = "id=a book=in-x name=\"Ana Silva\" given=Ana family=Silva company=Bakery \
                   phones=\"mobile=%2B351%2091\" emails=\"home=ana%40example.org\" \
                   addresses=\"home=;;Rua%2520Nova;Porto;;;\" birthday=1985-04-12 groups=Family";

impl Test {
    fn closed() -> Self {
        let (out, take) = test_out();
        let today = "2026-06-10".parse().unwrap();
        Self(Contacts::new(out, "people".into(), today), Box::new(take))
    }

    fn new() -> Self {
        let mut t = Self::closed();
        t.0.show();
        t.send(
            "!resize 0 body width=980 height=660 !range 0 places first=0 last=20 \
             !range 0 people first=0 last=20",
        );
        let out = t.send(
            "+opener a:opener +address-book c:in-x label=Personal order=0 +contacts c:all version=1",
        );
        assert!(out.contains("?contacts 1 c:all sort=family"), "{out}");
        assert!(out.contains("?duplicates 2 c:all"), "{out}");
        let out = t.send(&format!(
            ".contacts 1 {PEOPLE} .duplicates 2 count=1 sets=\"b c\""
        ));
        for part in ["Ana Silva", "Family", "Duplicates"] {
            assert!(out.contains(part), "{part}: {out}");
        }
        t
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()), "{text}");
        (self.1)()
    }

    /// Answer the last request.
    fn answer(&mut self, kind: &str, props: &str) -> String {
        let seq = self.0.next;
        self.send(&format!(".{kind} {seq} {props}"))
    }

    fn go(&mut self, place: Place) -> String {
        let at = self
            .0
            .sides()
            .iter()
            .position(|s| *s == Side::Place(place.clone()));
        self.send(&format!("!select 0 places selected={}", at.unwrap()))
    }

    /// Choose the first one, who is below a letter.
    fn ana(&mut self) -> String {
        let out = self.send("!select 0 people selected=1");
        assert!(out.contains("?contact ") && out.contains("id=a"), "{out}");
        self.answer("contact", ANA)
    }

    fn edit(&mut self) -> String {
        self.ana();
        let out = self.send("!press 0 do-edit");
        let field = format!("in{}", self.0.form.as_ref().unwrap().number);
        assert!(
            out.contains(&format!("+text-field {field}-given value=Ana")),
            "{out}"
        );
        field
    }
}

#[test]
fn a_card() {
    let mut t = Test::new();
    let out = t.ana();
    for part in [
        "12 April 1985  ·  41 years old",
        "+351 91",
        "Rua Nova",
        "content=Porto",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let out = t.send("!press 0 do-reach-0-0 !press 1 pop-reach-1-0");
    assert!(out.contains("a:opener url=tel:+35191"), "{out}");
    assert!(
        out.contains("url=mailto:ana@example.org")
            || out.contains("url=\"mailto:ana@example.org\""),
        "{out}"
    );
    // Without an app for maps, a website shows it.
    let out = t.send("!press 2 do-reach-2-0");
    assert!(out.contains("geo:0,0?q=Rua%20Nova"), "{out}");
    let out = t.answer("open", "error=\"no app\"");
    assert!(
        out.contains("openstreetmap.org/search?query=Rua%20Nova"),
        "{out}"
    );
    let out = t.send("!pointerdown 0 entry-0-0 button=2 client-x=5 client-y=5");
    assert!(out.contains("+menu-item pop-copyvalue"), "{out}");
    let out = t.send("!activate 0 pop-copyvalue seat=s:s");
    assert!(out.contains("+clipboard copy"), "{out}");
    let id = t.0.copied.as_ref().unwrap().id.clone();
    let out = t.send(&format!(
        "?paste 7 people:{id} type=\"text/plain;charset=utf-8\""
    ));
    assert!(out.contains(".paste 7") && out.contains("+351 91"), "{out}");
}

#[test]
fn editing() {
    let mut t = Test::new();
    let field = t.edit();
    // There is an empty line for another number.
    let out = t.send(&format!("!input 0 {field}-value-0-1 value=22"));
    assert!(out.contains("+state form id=a"), "{out}");
    assert!(
        out.contains(&format!("+text-field {field}-value-0-2")),
        "{out}"
    );
    t.send(&format!("!change 0 {field}-label-0-1 value=\"+own\""));
    let out = t.send(&format!("!change 1 {field}-name-0-1 value=Boat"));
    assert!(out.contains("Boat=Boat"), "{out}");
    t.send(&format!("!change 2 {field}-part-2-0-5 value=\"4000\""));
    t.send(&format!("!change 3 {field}-birthday value=\"13 April\""));
    let out = t.send("!press 1 do-done");
    for part in [
        "?put",
        "id=a phones=\"mobile=%2B351%2091\\nBoat=22\"",
        "addresses=\"home=%3B%3BRua%2520Nova%3BPorto%3B%3B4000%3B\"",
        "birthday=--04-13",
        "-state form",
    ] {
        let has_it = out.contains(part) || out.replace('"', "").contains(part);
        assert!(has_it, "{part}: {out}");
    }
    // Only what is different
    assert!(!out.contains("given=") && !out.contains("emails="), "{out}");
    // Nothing is lost if it can't be saved.
    let out = t.answer("put", "error=\"the disk is full\"");
    assert!(out.contains("the disk is full"), "{out}");
    assert_eq!(t.0.form.as_ref().unwrap().card.entries[0][1].label, "Boat");
}

#[test]
fn birthdays_nobody_understands() {
    let mut t = Test::new();
    let field = t.edit();
    let out = t.send(&format!("!change 0 {field}-birthday value=soon"));
    assert!(
        out.contains("value=\"12 April 1985\"") && !out.contains(&format!("+text-field {field}-")),
        "{out}"
    );
}

#[test]
fn someone_new() {
    let mut t = Test::new();
    t.go(Place::Group("Family".into()));
    t.send("!press 0 do-new");
    let field = format!("in{}", t.0.form.as_ref().unwrap().number);
    t.send(&format!("!input 0 {field}-given value=Eva"));
    let out = t.send("!keydown 0 body key=s mod-ctrl target=\"people:x\"");
    assert!(
        out.contains("?put") && out.contains("given=Eva groups=Family"),
        "{out}"
    );
    let out = t.answer("put", "id=e");
    assert!(out.contains("?contact ") && out.contains("id=e"), "{out}");
    // Nobody at all isn't saved.
    t.send("!press 1 do-new");
    let out = t.send("!press 2 do-done");
    assert!(!out.contains("?put"), "{out}");
}

#[test]
fn after_a_crash() {
    let mut t = Test::closed();
    t.0.show();
    t.send("+state form given=Eva notes=Mor");
    let out = t.send("+contacts c:all version=1");
    assert!(
        out.contains("value=Eva") && out.contains("value=Mor"),
        "{out}"
    );
    let out = t.send("!press 0 do-done");
    assert!(out.contains("given=Eva notes=Mor"), "{out}");
}

#[test]
fn groups() {
    let mut t = Test::new();
    let out = t.go(Place::Group("Work".into()));
    assert!(
        out.contains("?contacts") && out.contains("group=Work"),
        "{out}"
    );
    let out = t.answer(
        "contacts",
        "count=1 ids=b names=\"Bo Lund\" sorts=\"Lund Bo\"",
    );
    assert!(
        out.contains("content=\"Bo Lund\"") || out.contains("head-count content=1"),
        "{out}"
    );
    assert_eq!(t.0.rows.len(), 2);

    let out = t.send("!press 0 do-newgroup");
    assert!(
        out.contains("+text-field place-name value=\"New Group\""),
        "{out}"
    );
    t.send("!change 0 place-name value=Friends");
    let friends = Side::Place(Place::Group("Friends".into()));
    let at = t.0.sides().iter().position(|s| *s == friends).unwrap();
    // The first one with someone in it is made by dragging them there.
    t.go(Place::All);
    let out = t.send("!dragstart 0 people index=1 seat=s:s");
    let id = out
        .split("+drag ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    assert!(out.contains("?export"), "{out}");
    let drag = format!("drag=\"people:{id}\" types=\"text/vcard\"");
    let out = t.send(&format!("!dragover 0 place-{at}-in {drag}"));
    assert!(out.contains("handled=true action=move"), "{out}");
    let out = t.send(&format!("!drop 0 place-{at}-in {drag}"));
    assert!(out.contains("?contact ") && out.contains("id=a"), "{out}");
    let out = t.answer("contact", ANA);
    assert!(
        out.contains("?put") && out.contains("groups=\"Family\\nFriends\""),
        "{out}"
    );
}

#[test]
fn what_is_dragged_may_take_a_moment() {
    let mut t = Test::new();
    let out = t.send("!dragstart 0 people index=1 seat=s:s");
    let id = out
        .split("+drag ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_owned();
    let out = t.send(&format!("?paste 3 people:{id} type=text/vcard"));
    assert!(!out.contains(".paste"), "{out}");
    let out = t.answer("export", "type=text/vcard text=\"BEGIN:VCARD\"");
    assert!(
        out.contains(".paste 3") && out.contains("BEGIN:VCARD"),
        "{out}"
    );
    let out = t.send(&format!("?paste 4 people:{id} type=image/png"));
    assert!(out.contains("no-such-type"), "{out}");
}

#[test]
fn duplicates() {
    let mut t = Test::new();
    let out = t.go(Place::Duplicates);
    assert!(
        out.contains("content=\"2 cards\"") && out.contains("+button do-same-0"),
        "{out}"
    );
    let out = t.send("!press 0 do-same-0");
    assert!(
        out.contains("?merge") && out.contains("ids=\"b\\nc\""),
        "{out}"
    );
    // Several at once
    let out = t.send("!select 1 people selected=\"1-2\"");
    assert!(out.contains("content=\"2 contacts\""), "{out}");
    let out = t.send("!press 1 do-several-merge");
    assert!(out.contains("?merge"), "{out}");
}

#[test]
fn in_a_narrow_window() {
    let mut t = Test::new();
    let out = t.send("!resize 1 body width=400 height=700");
    // The toolbar has the titles, and the field to search in is above the list.
    for part in [
        "@navigation-view split toolbar=bar-top inside=sidebar",
        "sidebar-title=Groups can-go-back",
        "+view find-0-row",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let out = t.ana();
    assert!(out.contains("Ana"), "{out}");
    assert!(t.0.step == Step::Card);
    let out = t.send("!back 0 nav");
    assert!(out.contains("showing=sidebar"), "{out}");
    let out = t.send("!back 1 split");
    assert!(
        out.contains("@navigation-view split panes=sidebar"),
        "{out}"
    );
}

#[test]
fn searching_and_deleting() {
    let mut t = Test::new();
    let out = t.send("!input 0 find-0 value=ana");
    assert!(out.contains("text=ana"), "{out}");
    t.answer("contacts", "count=1 ids=a names=\"Ana Silva\"");
    assert_eq!(t.0.rows, [Row::Person(0)]);
    let out = t.send("!keydown 0 body key=Escape target=\"people:find-0\"");
    assert!(out.contains("+text-field find-1"), "{out}");
    t.ana();
    let out = t.send("!keydown 1 body key=Delete target=\"people:people\"");
    assert!(out.contains("?remove") && out.contains("ids=a"), "{out}");
    let out = t.send("!keydown 2 body key=z mod-ctrl target=\"people:people\"");
    assert!(out.contains("?undo"), "{out}");
}

#[test]
fn pictures() {
    let mut t = Test::new();
    t.send("@contacts c:all version=2");
    let seq = t.0.latest.0;
    let people = PEOPLE.replace("photos=\"\\n\\n\"", "photos=\"yes\\n\\n\"");
    let out = t.send(&format!(".contacts {seq} {people}"));
    assert!(
        out.contains("?photo") && out.contains("id=a size=64"),
        "{out}"
    );
    let rows = byo_kit::icons::Picture {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    };
    let data = BASE64_STANDARD.encode(rows.to_png().unwrap());
    let out = t.answer("photo", &format!("data=\"{data}\""));
    assert!(out.contains("background-image="), "{out}");
}

#[test]
fn files() {
    let mut t = Test::new();
    let out = t.send("!open 0 main paths=\"/a.vcf\\n/b.vcf\"");
    assert!(
        out.contains("path=\"/a.vcf\"") && out.contains("path=\"/b.vcf\""),
        "{out}"
    );
    t.send("!activate 0 menu-exportall");
    let out = t.send("!select 0 export paths=\"/x.vcf\"");
    assert!(out.contains("?export") && !out.contains("ids="), "{out}");
    let out = t.send("!open 1 main url=\"byo-contacts:b\"");
    assert!(out.contains("id=b"), "{out}");
}

#[test]
fn what_cannot_be_saved_comes_back() {
    let mut t = Test::new();
    t.send("!press 0 do-new");
    let field = format!("in{}", t.0.form.as_ref().unwrap().number);
    t.send(&format!("!input 0 {field}-given value=Eva"));
    t.send("!press 1 do-done");
    let seq = t.0.next;
    // Someone else is written about by then.
    t.send("!press 2 do-new");
    let out = t.send(&format!(".put {seq} error=unhandled"));
    let words = "The contacts service isn’t running, or Contacts isn’t allowed to use it.";
    assert!(out.contains(words), "{out}");
    assert!(t.0.form.as_ref().unwrap().card.is_empty());
    let out = t.send("!press 3 do-cancel");
    assert!(
        out.contains("value=Eva") && out.contains("+state form"),
        "{out}"
    );

    // Without the service, the form stays.
    let out = t.send("-contacts c:all");
    assert!(t.0.service.is_none(), "{out}");
    let out = t.send("!press 4 do-done");
    assert!(out.contains(words) && t.0.form.is_some(), "{out}");
}

#[test]
fn a_sign_until_there_is_a_name() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-new");
    assert!(
        out.contains("sf:person.fill fd:avatar-default") && !out.contains("content=NN"),
        "{out}"
    );
    let field = format!("in{}", t.0.form.as_ref().unwrap().number);
    let out = t.send(&format!("!input 0 {field}-given value=Eva"));
    assert!(out.contains("+text form-badge-letters content=E"), "{out}");
}

#[test]
fn groups_that_cannot_be_renamed() {
    let mut t = Test::new();
    t.go(Place::Group("Work".into()));
    t.0.rename("Work".into(), "");
    let out = t.send("!change 0 place-name value=Office");
    assert!(out.contains("?rename-group"), "{out}");
    let seq =
        t.0.asked
            .iter()
            .find(|(_, a)| matches!(a, Asked::Renamed(..)));
    let seq = *seq.unwrap().0;
    let out = t.send(&format!(".rename-group {seq} error=no"));
    assert!(out.contains("+text-field place-name value=Office"), "{out}");
    assert_eq!(t.0.place, Place::Group("Work".into()));
    let out = t.send("!keydown 0 body key=Enter target=\"people:place-name\"");
    assert!(
        out.contains("?rename-group") && out.contains("to=Office"),
        "{out}"
    );
}

#[test]
fn sharing() {
    let mut t = Test::new();
    t.send("!select 0 people selected=1");
    let out = t.send("!activate 0 menu-share seat=s:s");
    assert!(out.contains("?export"), "{out}");
    let seq =
        t.0.asked
            .iter()
            .find(|(_, a)| matches!(a, Asked::Share(..)));
    let seq = *seq.unwrap().0;
    let out = t.send(&format!(".export {seq} text=\"BEGIN:VCARD\""));
    let share = "+share share parent=w title=\"Ana Silva\" name=\"Ana Silva.vcf\" type=text/vcard";
    assert!(out.contains(share), "{out}");
    assert!(t.send("!close 0 share").contains("-share share"));
    assert!(t.send("!press 0 do-share").contains("?export"));

    // The service may not be there yet if we were started for it.
    let mut t = Test::closed();
    let out = t.send("!share 0 main paths=\"/a/b.vcf\"");
    assert!(!out.contains("?import"), "{out}");
    let out = t.send("+contacts c:all version=1");
    assert!(out.contains("?import") && out.contains("/a/b.vcf"), "{out}");
}

#[test]
fn settings() {
    let mut t = Test::new();
    let out = t.send("!activate 0 menu-sort-given");
    assert!(out.contains(".set preference-sort value=given"), "{out}");
    assert!(out.contains("sort=given"), "{out}");
    let out = t.send("!change 0 preference-sort value=family");
    assert!(out.contains("sort=family"), "{out}");
    t.send("+address-book c:in-y label=Work order=1");
    let out = t.send("!activate 1 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(out.contains("in-y=Work"), "{out}");
    t.send("!change 1 preference-in-book value=in-y !close 0 preferences");
    t.send("!activate 2 menu-new");
    assert_eq!(t.0.form.as_ref().unwrap().card.book, "in-y");
}

#[test]
fn someone_who_is_connected() {
    let mut t = Test::new();
    let out = t.ana();
    assert!(!out.contains("do-message"), "{out}");
    let out = t.send(
        "+linked-person devices:p1 name=Ana contact=a state=asks
         +linked-person devices:p2 name=Bo state=accepted",
    );
    assert!(!out.contains("do-message"), "{out}");
    let out = t.send("@linked-person devices:p1 state=accepted");
    assert!(
        out.contains("+button do-message") && out.contains("Connected"),
        "{out}"
    );
    let out = t.send("!press 0 do-message");
    assert!(out.contains("url=byo-chat:p-p1"), "{out}");
    let out = t.send("!press 1 do-linked");
    assert!(out.contains("byo-settings:people?id=person%3Ap1"), "{out}");
    let out = t.send("-linked-person devices:p1");
    assert!(out.contains("-button do-message"), "{out}");
}
