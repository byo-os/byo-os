//! What programs can't do to others that the rules don't allow.

use crate::*;
use byo_orchestrator::firewall::{Firewall, Profiles};
use byo_orchestrator::people::Own;

/// A compositor, an app, and a program that may do nothing.
async fn setup() -> (
    Router,
    TrackedUnboundedReceiver<WriteMsg>,
    TrackedUnboundedReceiver<WriteMsg>,
    TrackedUnboundedReceiver<WriteMsg>,
) {
    let mut router = Router::new();
    let (compositor, compositor_rx) = mock_process(1, "compositor");
    let (app, app_rx) = mock_process(2, "app");
    let (mut other, other_rx) = mock_process(3, "other");
    other.access = Firewall::built_in()
        .access("other", &[], &Profiles::None)
        .unwrap();
    for process in [compositor, app, other] {
        router.add_process(process);
    }
    let commands = "#observe view,ime,tty #handle view?text,view?focus,tty?write +seat s";
    send_byo(&mut router, ProcessId(1), commands).await;
    let commands = "+view shell input-purpose=password +view field +tty t +app main";
    send_byo(&mut router, ProcessId(2), commands).await;
    let mut all = (router, compositor_rx, app_rx, other_rx);
    drain(&mut all.1);
    all
}

fn drain(rx: &mut TrackedUnboundedReceiver<WriteMsg>) -> String {
    let mut all = String::new();
    while let Ok(message) = rx.try_recv() {
        if let WriteMsg::Byo(commands) = message {
            all += &String::from_utf8(cmds_to_bytes(&commands)).unwrap();
        }
    }
    all
}

#[tokio::test]
async fn nobody_else_can_type() {
    let (mut router, mut compositor, mut app, mut other) = setup().await;
    let commands = "!keydown 0 app:shell key=x !textinput 0 app:shell text=rm
        !click 0 app:shell !open 0 app:main paths=/x
        .text app:shell text=rm .focus app:shell ?write 0 app:t data=\"eA==\"";
    send_byo(&mut router, ProcessId(3), commands).await;
    assert_eq!(drain(&mut app), "");
    assert_eq!(drain(&mut compositor), "");
    // Nobody waits for an answer forever.
    let answers = drain(&mut other);
    for kind in ["keydown", "textinput", "click", "open"] {
        assert!(
            answers.contains(&format!("!ack {kind} 0 handled=false")),
            "{answers}"
        );
    }
    assert!(answers.contains(".write 0 error="), "{answers}");

    // It can do that with what it has itself, and those who may can do it with all.
    let commands = "+view own .text own text=a";
    send_byo(&mut router, ProcessId(3), commands).await;
    assert!(drain(&mut compositor).contains(".text other:own text=a"));
    send_byo(&mut router, ProcessId(1), "!keydown 0 app:shell key=x").await;
    assert!(drain(&mut app).contains("!keydown 0 shell key=x"));
}

#[tokio::test]
async fn nobody_else_can_see_it() {
    let (mut router, mut compositor, _app, mut other) = setup().await;
    let commands = "#tap view!keydown #observe view #claim text-field #handle view?text
        +ime spy seat=compositor:s { +view inside }";
    send_byo(&mut router, ProcessId(3), commands).await;
    assert_eq!(drain(&mut other), "");
    let seen = drain(&mut compositor);
    assert!(
        !seen.contains("+ime") && seen.contains("+view other:inside"),
        "{seen}"
    );
    send_byo(&mut router, ProcessId(1), "!keydown 0 app:field key=x").await;
    assert_eq!(drain(&mut other), "");
    // Types with a name of their own are for everyone.
    send_byo(&mut router, ProcessId(3), "#claim org.x.Map").await;
    send_byo(&mut router, ProcessId(2), "+org.x.Map m").await;
    assert!(drain(&mut other).contains("?expand 0 app:m"));
}

#[tokio::test]
async fn what_is_drawn_for_others_has_the_same_rules() {
    let (mut router, mut compositor, _app, mut other) = setup().await;
    send_byo(&mut router, ProcessId(3), "#claim org.x.Map").await;
    send_byo(&mut router, ProcessId(2), "+org.x.Map m").await;
    assert!(drain(&mut other).contains("?expand 0 app:m"));
    let answer = ".expand 0 { +view root { +ime spy +view inner } }";
    send_byo(&mut router, ProcessId(3), answer).await;
    let seen = drain(&mut compositor);
    assert!(
        seen.contains("other:root") && seen.contains("other:inner"),
        "{seen}"
    );
    assert!(!seen.contains("+ime"), "{seen}");
}

#[tokio::test]
async fn pictures_of_others_are_for_a_few() {
    let (mut router, mut compositor, _app, _other) = setup().await;
    let commands = "+view a background-image=\"$view(app:shell)\" title=\"$view(x)\"
        +view b background-image=\"$view(a)\"";
    send_byo(&mut router, ProcessId(3), commands).await;
    let seen = drain(&mut compositor);
    assert!(!seen.contains("app:shell"), "{seen}");
    assert!(
        seen.contains("$view(x)") && seen.contains("$view(other:a)"),
        "{seen}"
    );
    // What is left of it doesn't become another one.
    let commands = "+view c background-image=\"$vie$view(app:x)w(app:shell)\"";
    send_byo(&mut router, ProcessId(3), commands).await;
    let seen = drain(&mut compositor);
    assert!(!seen.contains("$view(app:shell)"), "{seen}");

    let (mut launcher, _launcher_rx) = mock_process(4, "launcher");
    let previews = Profiles::One("previews".into());
    launcher.access = Firewall::built_in()
        .access("launcher", &[], &previews)
        .unwrap();
    router.add_process(launcher);
    let commands = "+view a background-image=\"$view(app:shell)\"";
    send_byo(&mut router, ProcessId(4), commands).await;
    assert!(drain(&mut compositor).contains("$view(app:shell)"));
}

#[tokio::test]
async fn passwords_are_not_tapped() {
    let (mut router, _compositor, _app, _other) = setup().await;
    let (tapper, mut tapped) = mock_process(4, "tapper");
    router.add_process(tapper);
    send_byo(&mut router, ProcessId(4), "#tap view!keydown,view!scroll").await;
    let commands = "!keydown 0 app:shell key=x !keydown 1 app:field key=y !scroll 0 app:shell";
    send_byo(&mut router, ProcessId(1), commands).await;
    let seen = drain(&mut tapped);
    assert!(!seen.contains("key=x"), "{seen}");
    assert!(seen.contains("!keydown 1 app:field tap key=y"), "{seen}");
    assert!(seen.contains("!scroll 0 app:shell"), "{seen}");
}

#[tokio::test]
async fn nobody_else_can_be_in_a_lock() {
    let (mut router, mut compositor, _app, _other) = setup().await;
    send_byo(&mut router, ProcessId(1), "#observe view,lock").await;
    let commands = "+lock l { +view inside } +view outside";
    send_byo(&mut router, ProcessId(2), commands).await;
    assert!(drain(&mut compositor).contains("+lock app:l"));
    let commands = "+lock l @lock app:l { +view a } @view app:inside { +view b } @view app:outside { +view c }";
    send_byo(&mut router, ProcessId(3), commands).await;
    let sent = drain(&mut compositor);
    assert!(
        !sent.contains("+lock") && sent.contains("+view other:c"),
        "{sent}"
    );
    assert!(
        !sent.contains("other:a") && !sent.contains("other:b"),
        "{sent}"
    );
    // Its owner still can.
    send_byo(&mut router, ProcessId(2), "@view inside { +view d }").await;
    assert!(drain(&mut compositor).contains("+view app:d"));
}

#[tokio::test]
async fn nobody_else_gets_pictures_of_the_screen() {
    let (mut router, mut compositor, _app, mut other) = setup().await;
    send_byo(
        &mut router,
        ProcessId(1),
        "#handle view?screenshot,view?frame",
    )
    .await;
    // A view of its own over all others, and the same in something of its own type
    let commands = "+view over class=\"absolute inset-0\" +org.x.Over o { +view in }";
    send_byo(&mut router, ProcessId(3), commands).await;
    drain(&mut compositor);
    // Alone, with others, about something that is destroyed right after it, and as a message
    for commands in [
        "?screenshot 0 over",
        "@view over a=1 ?screenshot 0 over since=1 -view over +view over",
        "?screenshot 0 other:over",
        "?screenshot 0 o",
        "?screenshot 0 in",
        "?screenshot 0 app:shell",
    ] {
        send_byo(&mut router, ProcessId(3), commands).await;
        let answer = drain(&mut other);
        assert!(
            answer.contains(".screenshot 0 error=unhandled"),
            "{commands}: {answer}"
        );
        let seen = drain(&mut compositor);
        assert!(!seen.contains("screenshot"), "{commands}: {seen}");
    }
    send_byo(
        &mut router,
        ProcessId(3),
        ".screenshot over .screenshot app:shell",
    )
    .await;
    assert!(!drain(&mut compositor).contains("screenshot"));
    // What is only about its own view stays free.
    send_byo(&mut router, ProcessId(3), "?frame 0 over").await;
    assert!(drain(&mut compositor).contains("?frame 0 other:over"));

    let (mut recorder, mut answers) = mock_process(4, "recorder");
    recorder.access = Firewall::built_in()
        .access("recorder", &[], &Profiles::One("screen".into()))
        .unwrap();
    router.add_process(recorder);
    send_byo(
        &mut router,
        ProcessId(4),
        "+view own ?screenshot 0 own ?screenshot 1 app:shell",
    )
    .await;
    let seen = drain(&mut compositor);
    assert!(seen.contains("?screenshot 0 recorder:own"), "{seen}");
    assert!(seen.contains("?screenshot 1 app:shell"), "{seen}");
    send_byo(&mut router, ProcessId(1), ".screenshot 0 width=1").await;
    assert!(drain(&mut answers).contains(".screenshot 0 width=1"));
}

#[tokio::test]
async fn other_rules_count_at_once() {
    let (mut router, mut compositor, mut app, mut other) = setup().await;
    let access = |rules: &[&str]| {
        let mut firewall = Firewall::built_in();
        let owns = rules.iter().map(|rule| Own {
            process: "other".into(),
            rule: (*rule).into(),
            ..Own::default()
        });
        let mistakes = firewall.set_people(&owns.collect::<Vec<_>>());
        assert!(mistakes.iter().all(String::is_empty), "{mistakes:?}");
        firewall.access("other", &[], &Profiles::None).unwrap()
    };
    let other_id = ProcessId(3);
    // It may see more, but only if it asks again.
    router.set_access(other_id, access(&["allow observe tty", "allow make ime"]));
    send_byo(
        &mut router,
        other_id,
        "#observe tty +ime i #claim org.x.Map",
    )
    .await;
    assert!(drain(&mut other).contains("+tty app:t"));
    assert!(drain(&mut compositor).contains("+ime other:i"));
    // All of it is taken away.
    router.set_access(other_id, access(&["deny claim *"]));
    assert!(drain(&mut other).contains("-tty app:t"));
    assert!(drain(&mut compositor).contains("-ime other:i"));
    send_byo(&mut router, ProcessId(2), "@tty t x=1 +org.x.Map m").await;
    assert_eq!(drain(&mut other), "");
    // What it has made is there again.
    router.set_access(other_id, access(&["allow make ime"]));
    assert!(drain(&mut compositor).contains("+ime other:i"));
    drain(&mut app);
}

#[tokio::test]
async fn what_some_show_is_kept_from_an_observer() {
    let (mut router, _compositor, mut app, _other) = setup().await;
    let access = |rules: &[&str]| {
        let rules: Vec<String> = rules.iter().map(|r| (*r).to_owned()).collect();
        let firewall = Firewall::built_in();
        firewall.access("seer", &rules, &Profiles::None).unwrap()
    };
    let (mut seer, mut sees) = mock_process(4, "seer");
    seer.access = access(&["allow observe @shown", "deny observe * to app"]);
    let (vault, _vault_rx) = mock_process(5, "vault");
    let (frames, mut frames_rx) = mock_process(6, "frames");
    for process in [seer, vault, frames] {
        router.add_process(process);
    }
    let (app_id, frames_id, seer_id) = (ProcessId(2), ProcessId(6), ProcessId(4));
    send_byo(&mut router, frames_id, "#claim frame").await;
    send_byo(
        &mut router,
        ProcessId(5),
        "+view open { +text t content=hi }",
    )
    .await;
    // What daemons draw around it, and in it, isn't there either.
    send_byo(&mut router, app_id, "+frame f { +text secret content=x }").await;
    drain(&mut frames_rx);
    let body = ".expand 0 { +view f-root { +text title content=Passwords ::_ {} } }";
    send_byo(&mut router, frames_id, body).await;
    send_byo(&mut router, seer_id, "#observe view,text").await;
    let seen = drain(&mut sees);
    assert!(seen.contains("+text vault:t"), "{seen}");
    for word in ["app:", "Passwords", "frames:"] {
        assert!(!seen.contains(word), "{seen}");
    }
    send_byo(
        &mut router,
        app_id,
        "@text secret content=y @frame f { +text more content=z } +view again { +text a }",
    )
    .await;
    assert_eq!(drain(&mut sees), "");

    // Other rules count at once, in both directions.
    router.set_access(seer_id, access(&["allow observe @shown"]));
    let seen = drain(&mut sees);
    assert!(seen.contains("app:secret content=y"), "{seen}");
    router.set_access(
        seer_id,
        access(&["allow observe @shown", "deny observe * to app,vault"]),
    );
    let gone = drain(&mut sees);
    assert!(gone.contains("-view vault:open"), "{gone}");
    assert!(!gone.contains('+'), "{gone}");
    drain(&mut app);
}
