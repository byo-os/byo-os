use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(Reminders, Box<dyn Fn() -> String>);

const TODOS: &str = "count=4 ids=\"a\\nb\\nc\\nd\" lists=\"todo-x\\ntodo-x\\ntodo-x\\ntodo-y\" \
                     titles=\"Milk\\nBread\\nOats\\nRent\" notes=\"\\n\\n\\n\" \
                     dues=\"2026-06-10T17:00\\n\\n\\n2026-06-09\" priorities=\"high\\n\\n\\n\" \
                     flags=\"yes\\n\\n\\n\" tags=\"shop\\n\\n\\n\" parents=\"\\n\\nb\\n\" \
                     repeats=\"\\n\\n\\nFREQ=MONTHLY\" done=\"\\n\\n\\n\"";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let now = "2026-06-10T14:20".parse().unwrap();
        let mut reminders = Reminders::new(out, "reminders".into(), now);
        reminders.show();
        let mut test = Self(reminders, Box::new(take));
        test.send(
            "!resize 0 body width=980 height=660 !range 0 places first=0 last=20 \
             !range 0 todos first=0 last=20",
        );
        let out = test.send(
            "+reminder-list c:todo-x label=Shop color=\"#112233\" icon=\"sf:cart\" order=0 \
             +reminder-list c:todo-y label=Home color=\"#445566\" order=1 +calendars c:all version=1",
        );
        assert!(out.contains("?reminders 1 c:all"), "{out}");
        let out = test.answer("reminders", TODOS);
        assert!(
            out.contains("content=Overdue") && out.contains("content=Milk"),
            "{out}"
        );
        assert!(out.contains("content=\"Today at 17:00\""), "{out}");
        test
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

    fn shop(&mut self) -> String {
        self.go(Place::List("todo-x".into()))
    }
}

#[test]
fn quick_entry() {
    let mut t = Test::new();
    t.shop();
    let out = t.send("!input 0 add-0 value=\"Call Ana tomorrow at 5 #work !!\"");
    assert!(out.contains("+state entry text="), "{out}");
    let hint = "Tomorrow at 17:00  ·  Medium priority  ·  #work";
    assert!(out.contains(hint), "{out}");
    let out = t.send("!change 0 add-0 value=\"Call Ana tomorrow at 5 #work !!\" entered");
    for part in [
        "?put-reminder",
        "title=\"Call Ana\"",
        "list=todo-x",
        "due=2026-06-11T17:00",
        "remind=0",
        "priority=medium",
        "tags=work",
        "-state entry",
        "+text-field add-1",
        ".focus add-1",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    // As it is
    t.send("!input 1 add-1 value=\"Watch tomorrow\"");
    let out = t.send("!press 0 do-literal");
    assert!(out.contains("Use Dates"), "{out}");
    let out = t.send("!change 1 add-1 value=\"Watch tomorrow\" entered");
    assert!(
        out.contains("title=\"Watch tomorrow\"") && !out.contains("due="),
        "{out}"
    );
    // What the place says
    t.go(Place::Today);
    let out = t.send("!input 2 add-2 value=Eggs !change 2 add-2 value=Eggs entered");
    assert!(out.contains("due=2026-06-10 remind=-540"), "{out}");
}

#[test]
fn places_and_completing() {
    let mut t = Test::new();
    let out = t.shop();
    assert!(
        out.contains("content=Oats") && !out.contains("content=Rent"),
        "{out}"
    );
    let out = t.send("!change 0 check-1 checked=true");
    assert!(
        out.contains("?complete") && out.contains("id=b done=true"),
        "{out}"
    );
    let out = t.go(Place::Completed);
    assert!(
        out.contains("?reminders") && out.contains("c:all completed"),
        "{out}"
    );
    let out = t.answer(
        "reminders",
        "count=1 ids=z lists=todo-x titles=Old done=\"2026-06-09T10:00\"",
    );
    assert!(
        out.contains("content=Yesterday") && out.contains("content=Old"),
        "{out}"
    );
    // A tag that nobody has any more
    t.0.place = Place::Tag("shop".into());
    t.0.load();
    t.answer("reminders", "count=0");
    assert_eq!(t.0.place, Place::All);
}

#[test]
fn searching() {
    let mut t = Test::new();
    let out = t.send("!input 0 find-0 value=oat");
    assert!(
        out.contains("content=Oats") && out.contains("content=Results"),
        "{out}"
    );
    let out = t.send("!keydown 0 body key=Escape target=\"reminders:find-0\"");
    assert!(
        out.contains("+text-field find-1") && out.contains("content=Milk"),
        "{out}"
    );
}

#[test]
fn all_about_one() {
    let mut t = Test::new();
    t.shop();
    let out = t.send("!select 0 todos selected=0");
    assert!(out.contains("?reminder ") && out.contains("id=a"), "{out}");
    let out = t.answer("reminder", "id=a notes=N url=\"\" remind=0");
    let form = t.0.form;
    assert!(
        out.contains(&format!("+text-field in{form}-notes value=N")),
        "{out}"
    );

    let out = t.send(&format!("!change 0 in{form}-day value=\"24 dec\""));
    assert!(
        out.contains("due=2026-12-24T17:00") && !out.contains("remind="),
        "{out}"
    );
    let out = t.send(&format!("!change 1 in{form}-time value=\"\""));
    assert!(out.contains("due=2026-06-10 remind=-540"), "{out}");
    let out = t.send(&format!("!change 2 in{form}-repeat value=1"));
    assert!(out.contains("FREQ=DAILY"), "{out}");
    let out = t.send(&format!("!change 3 in{form}-tags values=\"#shop\nnew\""));
    assert!(out.contains("tags=\"shop,new\""), "{out}");
    let out = t.send(&format!("!change 4 in{form}-day value=nonsense"));
    assert!(
        out.contains(&format!("+text-field in{}-day", form + 1)),
        "{out}"
    );

    // Something that isn't finished is saved before another one is there.
    let form = form + 1;
    let out = t.send(&format!("!input 1 in{form}-title value=\"Oat milk\""));
    assert!(out.contains("+state typed id=a name=title"), "{out}");
    let out = t.send("!select 1 todos selected=1");
    assert!(
        out.contains("id=a title=\"Oat milk\"") && out.contains("-state typed"),
        "{out}"
    );
}

#[test]
fn after_a_crash() {
    let (out, take) = test_out();
    let now = "2026-06-10T14:20".parse().unwrap();
    let mut t = Test(Reminders::new(out, "reminders".into(), now), Box::new(take));
    t.0.show();
    let out = t.send("+state entry text=\"Call An\" +state typed id=a name=notes text=Mor");
    assert!(
        out.contains("+text-field add-1") && out.contains("value=\"Call An\""),
        "{out}"
    );
    let out = t.send("+calendars c:all version=1");
    assert!(
        out.contains("?put-reminder") && out.contains("id=a notes=Mor"),
        "{out}"
    );
}

#[test]
fn dragging() {
    let mut t = Test::new();
    t.shop();
    let out = t.send("!dragstart 0 todos index=0 seat=s:s");
    let id = out
        .split("+drag ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let drag = format!("drag=\"reminders:{id}\" x=5 height=48");
    // Below the last one, which is a part of the second
    let out = t.send(&format!("!dragover 0 row-2-in y=45 {drag}"));
    assert!(out.contains("handled=true action=move"), "{out}");
    let out = t.send(&format!("!drop 0 row-2-in y=45 {drag}"));
    assert!(
        out.contains("id=a parent=b") && out.contains("ids=\"c\\na\""),
        "{out}"
    );
    assert!(out.contains("-drag"), "{out}");

    // Not into itself
    let out = t.send("!dragstart 1 todos index=1 seat=s:s");
    let id = out
        .split("+drag ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let drag = format!("drag=\"reminders:{id}\" x=5 height=48");
    let out = t.send(&format!("!dragover 1 row-2-in y=24 {drag}"));
    assert!(out.contains("handled=false"), "{out}");
    // Into another list
    let home = Side::Place(Place::List("todo-y".into()));
    let at = t.0.sides().iter().position(|s| *s == home).unwrap();
    let out = t.send(&format!("!drop 1 place-{at}-in y=5 {drag}"));
    assert!(out.contains("id=b list=todo-y"), "{out}");
}

#[test]
fn with_the_keyboard() {
    let mut t = Test::new();
    t.shop();
    t.send("!select 0 todos selected=1");
    let out = t.send("!keydown 0 body key=ArrowUp mod-ctrl mod-alt target=\"reminders:todos\"");
    assert!(
        out.contains("?arrange") && out.contains("ids=\"b\\na\""),
        "{out}"
    );
    let out = t.send("!keydown 1 body key=\"]\" mod-ctrl target=\"reminders:todos\"");
    assert!(out.contains("id=b parent=a"), "{out}");
    let out = t.send("!keydown 2 body key=z mod-ctrl target=\"reminders:todos\"");
    assert!(
        out.contains("?undo") && out.contains("of=reminders"),
        "{out}"
    );
    // In a field, this is about the text.
    let out = t.send("!keydown 3 body key=z mod-ctrl target=\"reminders:add-0\"");
    assert!(
        !out.contains("?undo") && out.contains("handled=false"),
        "{out}"
    );
    let out = t.send("!keydown 4 body key=Delete target=\"reminders:todos\"");
    assert!(
        out.contains("?remove-reminder") && out.contains("id=b"),
        "{out}"
    );
    // What is inside of it goes with it, so it isn't the next one.
    assert_eq!(t.0.chosen.as_deref(), Some("a"));
}

#[test]
fn lists() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-newlist");
    assert!(out.contains("?create-list"), "{out}");
    t.send("+reminder-list c:todo-new label=\"New list\" color=\"#112233\" order=2");
    let out = t.answer("create-list", "id=todo-new");
    assert!(out.contains("+text-field place-name"), "{out}");
    let out = t.send("!change 0 place-name value=Work");
    assert!(out.contains(".set c:todo-new label=Work"), "{out}");
    let out = t.send("!activate 0 menu-list-color-e5484d !activate 1 menu-list-icon-2");
    assert!(
        out.contains("color=\"#e5484d\"") && out.contains("icon=\"sf:briefcase"),
        "{out}"
    );
    let out = t.send("!activate 2 menu-list-up");
    assert!(out.contains(".set c:todo-new order=1"), "{out}");
    t.send("!activate 3 menu-list-delete -reminder-list c:todo-new");
    assert_eq!(t.0.place, Place::All);
}

#[test]
fn small_windows() {
    let mut t = Test::new();
    t.shop();
    t.send("!resize 1 body width=500 height=660");
    let out = t.send("!select 0 todos selected=0");
    assert!(out.contains("+button info-0"), "{out}");
    // The toolbar has the title.
    assert!(out.contains("info-0") && !out.contains("+text head-name"));
    let out = t.send("!press 0 info-0");
    let pages = "@navigation-view pages panes=";
    assert!(out.contains(&format!("{pages}sidebar")), "{out}");
    let out = t.send("!press 1 do-back");
    assert!(out.contains(&format!("{pages}content")), "{out}");
    let out = t.send("!back 0 nav");
    assert!(out.contains("showing=sidebar"), "{out}");
    let out = t.send("!input 0 find-0 value=x");
    assert!(
        out.contains("title=Results") && out.contains("showing=content"),
        "{out}"
    );
}

#[test]
fn swiping() {
    let mut t = Test::new();
    t.shop();
    let id = t.0.todo_at(0).unwrap().id.clone();
    let out = t.send("!press 0 todos action=flag index=0");
    // It has one already.
    assert!(out.contains("flagged=false"), "{out}");
    let out = t.send("!press 1 todos action=delete index=0");
    assert!(
        out.contains("?remove-reminder") && out.contains(&format!("id={id}")),
        "{out}"
    );
    let out = t.send("!press 2 todos action=other index=0");
    assert!(out.contains("!ack press 2 handled=false"), "{out}");
}

#[test]
fn from_a_notification() {
    let mut t = Test::new();
    let out = t.send("!open 0 main url=\"byo-reminders:d\"");
    assert!(
        out.contains("id=d") && out.contains("content=Rent"),
        "{out}"
    );
    assert_eq!(id_of("byo-reminders:a%20b").as_deref(), Some("a b"));
    assert_eq!(id_of("byo-reminders:/today"), None);
    assert!(!t.0.commands(parse("!quit 0 main").unwrap()));
}

#[test]
fn what_cannot_be_added_comes_back() {
    let mut t = Test::new();
    t.shop();
    t.send("!input 0 add-0 value=Eggs !change 0 add-0 value=Eggs entered");
    let out = t.answer("put-reminder", "error=unhandled");
    for part in [
        "The calendar service isn’t running, or Reminders isn’t allowed to use it.",
        "+text-field add-1",
        "value=Eggs",
        "+state entry text=Eggs",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    // Nothing has changed in the field, so only the key says that it should be tried again.
    let out = t.send("!keydown 0 body key=Enter target=\"reminders:add-1\"");
    assert!(
        out.contains("?put-reminder") && out.contains("title=Eggs"),
        "{out}"
    );
    // What is typed by then stays, and the other one comes back after it.
    t.send("!input 1 add-2 value=Flour");
    let first = t.0.next;
    t.send(&format!(".put-reminder {first} error=no"));
    assert_eq!(t.0.entry, "Flour");
    let out = t.send("!change 1 add-2 value=Flour entered");
    assert!(
        out.contains("title=Flour") && out.contains("value=Eggs"),
        "{out}"
    );
}

#[test]
fn texts_that_cannot_be_saved_stay() {
    let mut t = Test::new();
    t.shop();
    t.send("!select 0 todos selected=0");
    t.answer("reminder", "id=a notes=N url=\"\" remind=0");
    let form = t.0.form;
    let field = format!("in{form}-notes");
    let out = t.send(&format!(
        "!input 0 {field} value=More !change 0 {field} value=More"
    ));
    assert!(out.contains("id=a notes=More"), "{out}");
    let out = t.answer("put-reminder", "error=unhandled");
    assert!(out.contains("+state typed id=a name=notes"), "{out}");
    assert_eq!((t.0.form, t.0.kept("a", "notes")), (form, Some("More")));
    // It is tried again when someone goes on.
    let out = t.send("!select 1 todos selected=1");
    assert!(out.contains("id=a notes=More"), "{out}");
    let (seq, _) =
        t.0.asked
            .iter()
            .find(|(_, a)| matches!(a, Asked::Typed(..)))
            .unwrap();
    let answer = format!(".put-reminder {seq} id=a");
    t.send(&answer);
    assert!(t.0.kept.is_empty());

    // A day stays in its field, too.
    let form = t.0.form;
    t.send(&format!("!change 1 in{form}-day value=tomorrow"));
    t.answer("put-reminder", "error=unhandled");
    assert_eq!(t.0.form, form);
}

#[test]
fn sharing() {
    let mut t = Test::new();
    let out = t.send("!share 0 main text=\"Buy *this*\\nSoon\" url=\"https://a.org/x\"");
    assert!(out.contains("?put-reminder"), "{out}");
    assert!(
        out.contains("title=\"Buy *this*\" notes=Soon url=\"https://a.org/x\"")
            || out.contains("title=\"Buy *this*\" notes=Soon url=https://a.org/x"),
        "{out}"
    );
    assert_eq!(t.0.place, Place::All);
    assert!(
        t.send("!share 1 main title=\" \"")
            .contains("handled=false")
    );

    // We may be there before the service is.
    let (out, take) = test_out();
    let mut early = Reminders::new(out, "reminders".into(), t.0.now);
    early.commands(parse("!share 0 main text=Tea").unwrap());
    assert!(!take().contains("?put-reminder"));
    early.commands(parse("+calendars c:all version=1").unwrap());
    assert!(take().contains("title=Tea"));
}

#[test]
fn sharing_one_of_them() {
    let mut t = Test::new();
    assert!(!t.send("!activate 0 menu-share").contains("+share"));
    t.shop();
    t.0.choose(Some("a".into()));
    let out = t.send("!activate 1 menu-share seat=c:s");
    assert!(
        out.contains("+share share parent=w title=Milk text="),
        "{out}"
    );
    assert!(out.contains("Due 10 Jun 2026, 17:00"), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    assert!(t.send("!press 0 do-share").contains("+share share"));
}

#[test]
fn settings() {
    let mut t = Test::new();
    t.send("!change 0 preference-start value=all");
    assert_eq!(t.0.place, Place::All);
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(out.contains("todo-y=Home"), "{out}");
    t.send(
        "!change 0 preference-in-list value=todo-y !change 1 preference-in-remind-at value=-480",
    );
    assert!(
        t.send("!close 0 preferences")
            .contains("-app-window preferences")
    );
    let out = t.send("!change 2 add-0 value=\"Water plants tomorrow\" entered");
    assert!(out.contains("list=todo-y"), "{out}");
    assert!(out.contains("remind=-480"), "{out}");
}

#[test]
fn routes_lead_back() {
    let mut t = Test::new();
    assert_eq!(t.0.route(), "/");
    let out = t.shop();
    assert_eq!(t.0.route(), "/lists/todo-x");
    assert!(
        out.contains("route=") && out.contains("lists/todo-x"),
        "{out}"
    );
    t.send("!open 0 todos index=0");
    let id = t.0.chosen.clone().unwrap();
    let route = t.0.route();
    assert_eq!(route, format!("/reminders/{id}"));

    let out = t.send("!navigate 0 nav route=\"/flagged\"");
    assert!(out.contains("!ack navigate 0 handled=true"), "{out}");
    assert_eq!(t.0.place, Place::Flagged);
    t.send(&format!("!navigate 1 nav route=\"{route}\""));
    assert_eq!((t.0.chosen.clone(), t.0.route()), (Some(id), route));
    t.send("!open 1 main url=\"byo-reminders:/completed\"");
    assert_eq!(t.0.place, Place::Completed);
    t.send("!navigate 2 nav route=\"/\"");
    assert!(t.0.is_choosing && t.0.place == Place::Today);
    for wrong in ["/lists/none", "/what", "lists"] {
        let out = t.send(&format!("!navigate 3 nav route=\"{wrong}\""));
        assert!(out.contains("!ack navigate 3 handled=false"), "{out}");
    }
}
