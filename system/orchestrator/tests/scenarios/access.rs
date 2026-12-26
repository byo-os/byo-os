//! What programs can't do to others that the rules don't allow.

use crate::*;
use byo_orchestrator::firewall::{Firewall, Profiles};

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
