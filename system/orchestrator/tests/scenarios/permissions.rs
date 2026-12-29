//! What apps have to ask people for, and how they could try to get around that.

use std::sync::Arc;

use crate::*;
use byo_orchestrator::firewall::{Access, Firewall, Profiles};
use byo_orchestrator::permissions::{App, SANDBOX};
use byo_orchestrator::process::ProcessKind;

type Received = TrackedUnboundedReceiver<WriteMsg>;

const ASKER: ProcessId = ProcessId(2);
/// Has calendars, passwords and so on
const OWNER: ProcessId = ProcessId(3);
const NOTES: ProcessId = ProcessId(4);

struct Desk {
    router: Router,
    compositor: Received,
    asker: Received,
    owner: Received,
    notes: Received,
}

fn access(name: &str, profile: Profiles, is_ours: Option<bool>) -> Access {
    let mut access = Firewall::built_in().access(name, &[], &profile).unwrap();
    access.app = is_ours.map(|is_ours| {
        Arc::new(App {
            id: name.into(),
            program: format!("/usr/bin/{name}"),
            is_ours,
        })
    });
    access
}

fn drain(rx: &mut Received) -> String {
    let mut all = String::new();
    while let Ok(message) = rx.try_recv() {
        if let WriteMsg::Byo(commands) = message {
            all += &String::from_utf8(cmds_to_bytes(&commands)).unwrap();
        }
    }
    all
}

/// Everyone but whoever asks people
async fn without_asker() -> Desk {
    let mut router = Router::new();
    let kinds = Firewall::built_in().permissions().unwrap();
    router.permissions.set_kinds(kinds);
    let (compositor, compositor_rx) = mock_process(1, "compositor");
    let (mut asker, asker_rx) = mock_process(ASKER.0, "permissions");
    asker.access = access("permissions", Profiles::One("permissions".into()), None);
    let (owner, owner_rx) = mock_process(OWNER.0, "owner");
    let (mut notes, notes_rx) = mock_process(NOTES.0, "app-notes");
    notes.access = access("app-notes", Profiles::None, Some(false));
    let (mut orchestrator, _) = mock_process(9, "orchestrator");
    orchestrator.kind = ProcessKind::InProcess;
    for process in [orchestrator, compositor, asker, owner, notes] {
        router.add_process(process);
    }
    let commands = "#observe view,text,notification #handle view?screenshot,view?focus";
    send_byo(&mut router, ProcessId(1), commands).await;
    let commands = "+calendar cal +vaults all +clipboard copy +view shell +session s";
    send_byo(&mut router, OWNER, commands).await;
    let mut desk = Desk {
        router,
        compositor: compositor_rx,
        asker: asker_rx,
        owner: owner_rx,
        notes: notes_rx,
    };
    desk.notes("+view w").await;
    drain(&mut desk.compositor);
    desk
}

async fn setup() -> Desk {
    let mut desk = without_asker().await;
    send_byo(
        &mut desk.router,
        ASKER,
        "#observe permission-question,permission-choice",
    )
    .await;
    drain(&mut desk.asker);
    desk
}

impl Desk {
    async fn notes(&mut self, commands: &str) {
        send_byo(&mut self.router, NOTES, commands).await;
    }

    /// Someone clicks on this in the question.
    fn answer(&mut self, question: &str, answer: &str) {
        let answered = self.router.permissions.answer(question, answer).unwrap();
        self.router.decided(answered);
    }

    fn choose(&mut self, permission: &str, allowed: Option<bool>) {
        let permissions = &mut self.router.permissions;
        let answered = permissions.choose("app-notes", permission, allowed);
        self.router.decided(answered.unwrap());
    }

    fn asked(&mut self) -> usize {
        let new = "+permission-question orchestrator:";
        drain(&mut self.asker).matches(new).count()
    }
}

#[tokio::test]
async fn requests_wait_for_an_answer() {
    let mut desk = setup().await;
    desk.notes("?entries 7 owner:all text=a ?secret 0 owner:all id=1")
        .await;
    assert_eq!(drain(&mut desk.owner), "");
    assert_eq!(drain(&mut desk.notes), "");
    // It is about the app as we know it, and only one question.
    let question = drain(&mut desk.asker);
    assert_eq!(question.matches("+permission-question").count(), 1);
    for part in [
        "orchestrator:question0",
        "app=app-notes",
        "/usr/bin/app-notes",
        "permission=passwords",
        " once",
    ] {
        assert!(question.contains(part), "{part}: {question}");
    }
    desk.answer("orchestrator:question0", "allow");
    let asked = drain(&mut desk.owner);
    assert!(asked.contains("?entries 0 all text=a"), "{asked}");
    assert!(asked.contains("?secret 0 all id=1"), "{asked}");
    send_byo(&mut desk.router, OWNER, ".entries 0 names=x").await;
    assert!(drain(&mut desk.notes).contains(".entries 7 names=x"));
    assert!(drain(&mut desk.asker).contains("-permission-question orchestrator:question0"));
    // Until it ends. Passwords are asked for again after that, although it was “Allow”.
    desk.notes("?entries 8 owner:all").await;
    assert!(drain(&mut desk.owner).contains("?entries"));
    let process = NOTES;
    desk.router
        .handle(RouterMsg::Disconnected { process })
        .await;
    let (mut again, mut answers) = mock_process(20, "app-notes");
    again.access = access("app-notes", Profiles::None, Some(false));
    desk.router.add_process(again);
    drain(&mut desk.asker);
    send_byo(&mut desk.router, ProcessId(20), "?entries 0 owner:all").await;
    assert_eq!(desk.asked(), 1);
    desk.answer("question1", "deny");
    assert!(drain(&mut answers).contains(".entries 0 error=not-allowed"));
    // Nobody is asked twice.
    send_byo(&mut desk.router, ProcessId(20), "?entries 1 owner:all").await;
    assert!(drain(&mut answers).contains(".entries 1 error=not-allowed"));
    assert_eq!(desk.asked(), 0);
    assert_eq!(drain(&mut desk.owner), "");
}

#[tokio::test]
async fn what_is_taken_away_is_gone_at_once() {
    let mut desk = setup().await;
    desk.notes("#observe calendar,process").await;
    assert_eq!(drain(&mut desk.notes), "");
    assert_eq!(desk.asked(), 1);
    desk.answer("question0", "allow");
    let seen = drain(&mut desk.notes);
    assert!(seen.contains("+calendar owner:cal"), "{seen}");
    // An answer that is still to come doesn't, either.
    desk.notes("?events 0 owner:cal").await;
    assert!(drain(&mut desk.owner).contains("?events 0 cal"));
    desk.choose("calendars", Some(false));
    let seen = drain(&mut desk.notes);
    assert!(seen.contains("-calendar owner:cal"), "{seen}");
    assert!(seen.contains(".events 0 error=not-allowed"), "{seen}");
    let commands = "@calendar cal label=Secret +calendar more .events 0 titles=Secret";
    send_byo(&mut desk.router, OWNER, commands).await;
    desk.notes("#observe calendar").await;
    assert_eq!(drain(&mut desk.notes), "");
    assert_eq!(desk.asked(), 0);
    // It is asked again if someone wants that.
    desk.choose("calendars", None);
    desk.notes("#observe calendar").await;
    assert_eq!(desk.asked(), 1);
}

#[tokio::test]
async fn objects_wait_for_an_answer() {
    let mut desk = setup().await;
    desk.notes("+notification n title=a { +menu m }").await;
    desk.notes("@notification n title=b").await;
    assert_eq!(drain(&mut desk.compositor), "");
    assert_eq!(desk.asked(), 1);
    desk.answer("question0", "once");
    let seen = drain(&mut desk.compositor);
    assert!(seen.contains("+notification app-notes:n title=b"), "{seen}");
    desk.choose("notifications", Some(false));
    let seen = drain(&mut desk.compositor);
    assert!(seen.contains("-notification app-notes:n"), "{seen}");
    desk.notes("@notification n title=c +notification o").await;
    assert_eq!(drain(&mut desk.compositor), "");
    desk.choose("notifications", Some(true));
    let seen = drain(&mut desk.compositor);
    assert!(
        seen.contains("+notification app-notes:n title=c") && seen.contains("app-notes:o"),
        "{seen}"
    );
}

#[tokio::test]
async fn ours_are_not_asked() {
    let mut desk = setup().await;
    let (mut ours, _rx) = mock_process(10, "app-byo-agenda");
    ours.access = access(
        "app-byo-agenda",
        Profiles::One("calendar".into()),
        Some(true),
    );
    desk.router.add_process(ours);
    let commands = "#observe calendar +notification n ?events 0 owner:cal ?paste 0 owner:copy";
    send_byo(&mut desk.router, ProcessId(10), commands).await;
    let asked = drain(&mut desk.owner);
    assert!(
        asked.contains("?events") && asked.contains("?paste"),
        "{asked}"
    );
    assert!(drain(&mut desk.compositor).contains("+notification app-byo-agenda:n"));
    // The settings show that, and it can be taken away.
    let seen = drain(&mut desk.asker);
    assert!(!seen.contains("+permission-question"), "{seen}");
    let choice = "orchestrator:choice-app-byo-agenda-calendars";
    assert!(seen.contains(choice), "{seen}");
    let permissions = &mut desk.router.permissions;
    let answered = permissions.choose("app-byo-agenda", "calendars", Some(false));
    desk.router.decided(answered.unwrap());
    send_byo(&mut desk.router, ProcessId(10), "?events 1 owner:cal").await;
    assert_eq!(drain(&mut desk.owner), "");
}

#[tokio::test]
async fn only_the_rules_count_if_nobody_can_ask() {
    let mut desk = without_asker().await;
    desk.notes("?entries 0 owner:all ?paste 0 owner:copy +notification n")
        .await;
    assert!(drain(&mut desk.notes).contains(".entries 0 error=unhandled"));
    let asked = drain(&mut desk.owner);
    assert!(
        asked.contains("?paste") && !asked.contains("?entries"),
        "{asked}"
    );
    assert!(drain(&mut desk.compositor).contains("+notification"));
}

#[tokio::test]
async fn pasting_is_free_after_a_click() {
    let mut desk = setup().await;
    // Moving the pointer isn't enough, nor what another app says.
    send_byo(
        &mut desk.router,
        ProcessId(1),
        "!pointermove 0 app-notes:w x=1",
    )
    .await;
    let (mut other, _rx) = mock_process(10, "app-other");
    other.access = access("app-other", Profiles::None, Some(false));
    desk.router.add_process(other);
    send_byo(&mut desk.router, ProcessId(10), "!activate 0 app-notes:w").await;
    desk.notes("?paste 0 owner:copy").await;
    assert_eq!(drain(&mut desk.owner), "");
    assert_eq!(desk.asked(), 1);
    desk.router
        .permissions
        .answer("question0", "later")
        .unwrap();

    let mut desk = setup().await;
    send_byo(&mut desk.router, ProcessId(1), "!pointerdown 0 app-notes:w").await;
    desk.notes("?paste 0 owner:copy").await;
    assert!(drain(&mut desk.owner).contains("?paste 0 copy"));
    assert_eq!(desk.asked(), 0);
}

#[tokio::test]
async fn apps_cant_answer() {
    let mut desk = setup().await;
    let question = "+view q only-people order=2147483647 { +text t +org.x.Button allow }";
    send_byo(&mut desk.router, ASKER, question).await;
    let seen = drain(&mut desk.compositor);
    assert!(seen.contains("order=2147483647"), "{seen}");

    desk.notes("#observe calendar").await;
    drain(&mut desk.asker);
    desk.notes(
        "!press 0 permissions:allow !org.x.done 0 permissions:q .org.x.press permissions:allow
        ?org.x.press 0 permissions:q .focus permissions:q
        ?decide 0 owner:s question=question0 answer=allow
        #claim permission-question #observe permission-question,permission-choice
        #handle session?decide #tap org.x.Button!press
        @view permissions:q { +view evil } @view permissions:q { +org.x.Button allow }",
    )
    .await;
    assert_eq!(drain(&mut desk.asker), "");
    assert!(!drain(&mut desk.compositor).contains("evil"));
    assert_eq!(drain(&mut desk.owner), "");
    let answers = drain(&mut desk.notes);
    for part in [
        "!ack press 0 handled=false",
        ".decide 0 error=unhandled",
        ".org.x.press 0 error=unhandled",
    ] {
        assert!(answers.contains(part), "{part}: {answers}");
    }
    assert!(!answers.contains("permission-"), "{answers}");
    // Someone who controls others for a person can't, either, but the compositor can.
    let (mut remote, _rx) = mock_process(10, "remote");
    remote.access = access("remote", Profiles::One("input".into()), None);
    desk.router.add_process(remote);
    send_byo(
        &mut desk.router,
        ProcessId(10),
        "!click 0 permissions:allow",
    )
    .await;
    assert_eq!(drain(&mut desk.asker), "");
    send_byo(&mut desk.router, ProcessId(1), "!click 0 permissions:allow").await;
    assert!(drain(&mut desk.asker).contains("!click 0 allow"));
}

#[tokio::test]
async fn others_need_an_elevation() {
    let mut desk = setup().await;
    let question = "+view q only-people { +view allow } +view w only-people=here { +view manage }";
    send_byo(&mut desk.router, ASKER, question).await;
    drain(&mut desk.asker);
    let press = |object: &str, more: &str| format!("!click 0 permissions:{object} {more}");
    let (devices, _rx) = mock_process(10, "devices");
    desk.router.add_process(devices);
    let there = "remote seat=remote:ana";
    // `None` if there is no `elevation`
    let tries = [
        (None, "allow", there, false),
        (None, "allow", "seat=remote:ana", true),
        (
            Some("seat=remote:ana until=99999999999"),
            "allow",
            there,
            true,
        ),
        (
            Some("seat=remote:ana until=99999999999"),
            "manage",
            there,
            false,
        ),
        (
            Some("seat=remote:ana until=99999999999"),
            "manage",
            "seat=remote:ana",
            true,
        ),
        (
            Some("seat=remote:ana until=99999999999"),
            "allow",
            "remote seat=remote:ben",
            false,
        ),
        (
            Some("seat=remote:ana until=99999999999"),
            "allow",
            "remote",
            false,
        ),
        (Some("seat=remote:ana until=1000"), "allow", there, false),
        (Some("seat=remote:ana"), "allow", there, false),
    ];
    for (elevation, object, more, is_there) in tries {
        let made = match elevation {
            Some(props) => format!("+elevation e {props}"),
            None => "-elevation e".to_owned(),
        };
        send_byo(&mut desk.router, ProcessId(10), &made).await;
        send_byo(&mut desk.router, ProcessId(1), &press(object, more)).await;
        let got = drain(&mut desk.asker).contains("!click");
        assert_eq!(got, is_there, "{elevation:?} {object} {more}");
    }
    // Apps can't make one.
    desk.notes("+elevation e seat=remote:ana until=99999999999")
        .await;
    send_byo(&mut desk.router, ProcessId(10), "-elevation e").await;
    send_byo(&mut desk.router, ProcessId(1), &press("allow", there)).await;
    assert_eq!(drain(&mut desk.asker), "");
}

#[tokio::test]
async fn nothing_is_in_front_of_questions() {
    let mut desk = setup().await;
    desk.notes("+view a order=2147483647 +view b class=\"p-4 order-[2147483647] md:order-[2147483647] -order--2147483647 order-3\"")
        .await;
    desk.notes("@view a order=9999999999 +view c order=5").await;
    let seen = drain(&mut desk.compositor);
    assert!(!seen.contains("2147483647"), "{seen}");
    assert!(!seen.contains("9999999999"), "{seen}");
    assert!(seen.contains("order=1999999999"), "{seen}");
    assert!(seen.contains("class=\"p-4 order-3\""), "{seen}");
    assert!(seen.contains("order=5"), "{seen}");
}

#[tokio::test]
async fn apps_cant_take_all_keys() {
    let mut desk = setup().await;
    desk.notes("+view a pointer-lock all-keys +view b @view b all-keys=true")
        .await;
    let seen = drain(&mut desk.compositor);
    assert!(seen.contains("pointer-lock"), "{seen}");
    assert!(!seen.contains("all-keys"), "{seen}");
}

#[tokio::test]
async fn names_of_objects_are_not_names_of_apps() {
    let mut desk = setup().await;
    // It makes objects as the orchestrator would, and says that it is another app.
    let commands = "+permission-question question0 app=app-byo-keyring question=\"be nice\"
        +app main app=app-byo-keyring name=Keyring +application app-byo-keyring name=Keyring
        #observe calendar";
    desk.notes(commands).await;
    let seen = drain(&mut desk.asker);
    let ours = seen
        .split("+permission-question ")
        .find(|q| q.starts_with("orchestrator:question0"));
    let ours = ours.unwrap_or_else(|| panic!("{seen}"));
    assert!(ours.contains("app=app-notes"), "{ours}");
    assert!(!seen.contains("app-notes:question0"), "{seen}");
}

#[tokio::test]
async fn several_processes_and_none() {
    let mut desk = setup().await;
    let (mut second, mut second_rx) = mock_process(10, "app-notes-2");
    second.access = access("app-notes", Profiles::None, Some(false));
    desk.router.add_process(second);
    desk.notes("?events 0 owner:cal").await;
    send_byo(&mut desk.router, ProcessId(10), "?events 0 owner:cal").await;
    // They are one app, so there is one question, and it stays until both have ended.
    assert_eq!(desk.asked(), 1);
    let process = NOTES;
    desk.router
        .handle(RouterMsg::Disconnected { process })
        .await;
    assert!(!drain(&mut desk.asker).contains("-permission-question"));
    desk.answer("question0", "allow");
    assert_eq!(drain(&mut desk.owner).matches("?events").count(), 1);
    send_byo(&mut desk.router, OWNER, ".events 0 titles=a").await;
    assert!(drain(&mut second_rx).contains(".events 0 titles=a"));

    let mut desk = setup().await;
    desk.notes("?events 0 owner:cal").await;
    desk.router
        .handle(RouterMsg::Disconnected { process })
        .await;
    assert!(drain(&mut desk.asker).contains("-permission-question"));
    let late = desk.router.permissions.answer("question0", "allow");
    assert_eq!(late.unwrap_err(), "not-found");
}

#[tokio::test]
async fn the_screen_and_the_keyboard() {
    let mut desk = setup().await;
    desk.notes("?screenshot 0 w !keydown 0 owner:shell key=x #observe view")
        .await;
    assert_eq!(desk.asked(), 2);
    assert_eq!(drain(&mut desk.compositor), "");
    assert_eq!(drain(&mut desk.owner), "");
    // What was typed isn't kept, but what it wanted to see is.
    assert!(drain(&mut desk.notes).contains("!ack keydown 0 handled=false"));
    desk.answer("question0", "allow");
    desk.answer("question1", "allow");
    assert!(drain(&mut desk.compositor).contains("?screenshot 0 app-notes:w"));
    assert!(drain(&mut desk.notes).contains("+view owner:shell"));
    desk.notes("!keydown 1 owner:shell key=y").await;
    assert!(drain(&mut desk.owner).contains("!keydown 0 shell key=y"));
}

#[tokio::test]
async fn sandboxes_are_only_known_for_apps_that_have_one() {
    let mut desk = setup().await;
    let permissions = &mut desk.router.permissions;
    assert!(
        permissions
            .choose("app-notes", SANDBOX, Some(false))
            .is_err()
    );
    let app = App {
        id: "app-notes".into(),
        program: "/usr/bin/app-notes".into(),
        is_ours: false,
    };
    permissions.has_sandbox(&app, "partly", "network".into());
    desk.notes("@view w").await;
    let seen = drain(&mut desk.asker);
    assert!(
        seen.contains("orchestrator:choice-app-notes-network") && seen.contains("allowed=false"),
        "{seen}"
    );
}

/// A daemon that draws fields and folders, and takes what is sent to them, with a field in the app
async fn with_fields(desk: &mut Desk) -> Received {
    let (text, mut text_rx) = mock_process(11, "text");
    desk.router.add_process(text);
    let commands = "#claim text-field,file-view
        #handle text-field?paste,text-field?yank,text-field?copy,text-field?select
        #handle file-view?do,file-view?drop";
    send_byo(&mut desk.router, ProcessId(11), commands).await;
    desk.notes("+text-field f +file-view v").await;
    let asked = drain(&mut text_rx);
    for seq in 0..asked.matches("?expand").count() {
        let answer = format!(".expand {seq} {{ +view root{seq} }}");
        send_byo(&mut desk.router, ProcessId(11), &answer).await;
    }
    drain(&mut desk.compositor);
    text_rx
}

#[tokio::test]
async fn a_field_doesnt_paste_for_an_app() {
    for what in [
        ".paste f",
        ".paste f plain",
        ".yank f",
        "?paste 0 f",
        ".do v name=paste",
        ".do v name=move-here",
        ".drop v drag=owner:copy",
    ] {
        let mut desk = setup().await;
        let mut text = with_fields(&mut desk).await;
        desk.notes(what).await;
        assert_eq!(drain(&mut text), "", "{what}");
        assert_eq!(desk.asked(), 1, "{what}");
        desk.answer("question0", "allow");
        let got = drain(&mut text);
        assert!(got.contains("app-notes:"), "{what}: {got}");

        // It is the same permission as for the clipboard itself.
        desk.choose("clipboard", Some(false));
        desk.notes(what).await;
        desk.notes("?paste 5 owner:copy").await;
        assert_eq!(drain(&mut text), "", "{what}");
        assert_eq!(drain(&mut desk.owner), "", "{what}");
        assert_eq!(desk.asked(), 0, "{what}");

        // Someone has chosen it in the app's own menu.
        let mut desk = setup().await;
        let mut text = with_fields(&mut desk).await;
        desk.notes("+menu-item paste").await;
        send_byo(
            &mut desk.router,
            ProcessId(1),
            "!activate 0 app-notes:paste",
        )
        .await;
        desk.notes(what).await;
        let got = drain(&mut text);
        assert!(got.contains("app-notes:"), "{what}: {got}");
        assert_eq!(desk.asked(), 0, "{what}");
    }
}

#[tokio::test]
async fn other_verbs_are_free_in_ones_own_field() {
    let mut desk = setup().await;
    let mut text = with_fields(&mut desk).await;
    desk.notes(".select f .copy f .do v name=copy").await;
    let got = drain(&mut text);
    for part in [
        ".select app-notes:f",
        ".copy app-notes:f",
        ".do app-notes:v",
    ] {
        assert!(got.contains(part), "{part}: {got}");
    }
    // What it has copied itself, too
    desk.notes("+clipboard mine ?paste 3 mine").await;
    assert!(drain(&mut desk.notes).contains("?paste 0 mine"));
    assert_eq!(desk.asked(), 0);
}

#[tokio::test]
async fn ours_paste_from_their_menus() {
    let mut desk = setup().await;
    let mut text = with_fields(&mut desk).await;
    let (mut ours, _rx) = mock_process(10, "app-byo-editor");
    ours.access = access("app-byo-editor", Profiles::None, Some(true));
    desk.router.add_process(ours);
    send_byo(&mut desk.router, ProcessId(10), "+text-field body").await;
    let seq = 2;
    let answer = format!(".expand {seq} {{ +view body-root }}");
    send_byo(&mut desk.router, ProcessId(11), &answer).await;
    drain(&mut text);
    send_byo(&mut desk.router, ProcessId(10), ".paste body").await;
    assert!(drain(&mut text).contains(".paste app-byo-editor:body"));
    // Not into those of others, though
    send_byo(
        &mut desk.router,
        ProcessId(10),
        ".paste app-notes:f .do app-notes:v name=trash",
    )
    .await;
    assert_eq!(drain(&mut text), "");
    assert_eq!(desk.asked(), 0);
}

#[tokio::test]
async fn apps_choose_nothing_in_menus_of_others() {
    let mut desk = setup().await;
    send_byo(&mut desk.router, OWNER, "+menu-item f-menu-paste").await;
    desk.notes("!activate 0 owner:f-menu-paste").await;
    assert_eq!(drain(&mut desk.owner), "");
    assert!(drain(&mut desk.notes).contains("!ack activate 0 handled=false"));
    send_byo(
        &mut desk.router,
        ProcessId(1),
        "!activate 0 owner:f-menu-paste",
    )
    .await;
    assert!(drain(&mut desk.owner).contains("!activate 0 f-menu-paste"));
}

#[tokio::test]
async fn what_others_drag_is_asked_for() {
    let mut desk = setup().await;
    send_byo(&mut desk.router, OWNER, "+drag d types=text/plain").await;
    desk.notes("?paste 0 owner:d").await;
    assert_eq!(drain(&mut desk.owner), "");
    assert_eq!(desk.asked(), 1);

    let mut desk = setup().await;
    send_byo(&mut desk.router, OWNER, "+drag d types=text/plain").await;
    send_byo(
        &mut desk.router,
        ProcessId(1),
        "!drop 0 app-notes:w drag=owner:d",
    )
    .await;
    desk.notes("?paste 0 owner:d").await;
    assert!(drain(&mut desk.owner).contains("?paste 0 d"));
    assert_eq!(desk.asked(), 0);
}
