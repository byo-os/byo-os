//! One client must not be able to break, block or modify another.

use std::time::{Duration, Instant};

use byo::byo_assert_eq;

use crate::{
    assert_no_message, mock_process, pid, recv_byo_raw, recv_graphics_raw, recv_passthrough_raw,
    send_byo, send_graphics, send_passthrough, try_recv_byo,
};
use byo_orchestrator::channel::TrackedUnboundedReceiver;
use byo_orchestrator::process::WriteMsg;
use byo_orchestrator::router::{Router, RouterMsg};

type Rx = TrackedUnboundedReceiver<WriteMsg>;

const COMP: u32 = 1;
const CTL: u32 = 2;
const APP: u32 = 3;
const EVIL: u32 = 4;

/// Compositor, a daemon claiming `button` and `dialog`, and two apps.
async fn setup() -> (Router, Rx, Rx, Rx, Rx) {
    let mut router = Router::new();
    let mut rxs = Vec::new();
    for (id, name) in [(COMP, "comp"), (CTL, "ctl"), (APP, "app"), (EVIL, "evil")] {
        let (process, rx) = mock_process(id, name);
        router.add_process(process);
        rxs.push(rx);
    }
    send_byo(
        &mut router,
        pid(COMP),
        "#observe view,text,tty,G #handle view?measure",
    )
    .await;
    send_byo(&mut router, pid(CTL), "#claim button,dialog").await;
    let [comp, ctl, app, evil] = rxs.try_into().ok().unwrap();
    (router, comp, ctl, app, evil)
}

#[tokio::test]
async fn foreign_objects_are_read_only() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(
        &mut router,
        pid(APP),
        "+view root class=a { +view child +view last }",
    )
    .await;
    recv_byo_raw(&mut comp);
    for attack in [
        "-view app:child",
        "@view app:root class=x",
        "+view app:root class=x",
        "+view app:new",
        "+view app:root { +view stray }",
        "+view a:b:c",
        // Nor can one empty or sort them.
        "@view app:root { ::_ {} }",
        "@view app:root { @view app:last @view app:child }",
    ] {
        send_byo(&mut router, pid(EVIL), attack).await;
        assert_no_message(&mut comp);
    }
    // One's own objects can be put in another client's, though, and one's own
    // IDs can be qualified.
    send_byo(&mut router, pid(EVIL), "@view app:root { +view evil:mine }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, @view app:root { +view evil:mine });
}

#[tokio::test]
async fn expansions_cannot_touch_foreign_objects() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(&mut router, pid(EVIL), "+view w").await;
    recv_byo_raw(&mut comp);
    send_byo(&mut router, pid(APP), "+button b").await;
    let body = ".expand 0 { +view r { +view evil:w } -view evil:w @view evil:w x }";
    send_byo(&mut router, pid(CTL), body).await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:r);
}

#[tokio::test]
async fn cycles_and_deep_trees_are_refused() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(
        &mut router,
        pid(APP),
        "+view a { +view a { +view lost } +view b }",
    )
    .await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view app:a { +view app:b });
    send_byo(&mut router, pid(APP), "@view b { +view a }").await;
    assert_no_message(&mut comp);
    // Build a deep tree one level at a time.
    send_byo(&mut router, pid(APP), "+view d0").await;
    for i in 0..2000 {
        let cmd = format!("@view d{i} {{ +view d{} }}", i + 1);
        send_byo(&mut router, pid(APP), &cmd).await;
    }
    send_byo(
        &mut router,
        pid(APP),
        "@view b { +view d0 } -view a -view d0",
    )
    .await;
    let mut last = String::new();
    while let Some(msg) = try_recv_byo(&mut comp) {
        last = msg;
    }
    byo_assert_eq!(last, -view app:a -view app:d0);
}

#[tokio::test]
async fn app_content_stays_with_the_app() {
    let (mut router, mut comp, mut ctl, mut app, _) = setup().await;
    send_byo(&mut router, pid(APP), "+dialog d { +view body }").await;
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r { ::_ {} } }").await;
    recv_byo_raw(&mut comp);
    recv_byo_raw(&mut ctl);
    // Re-expansion must not make the daemon the owner.
    send_byo(&mut router, pid(APP), "@dialog d label=x").await;
    recv_byo_raw(&mut ctl);
    send_byo(&mut router, pid(CTL), ".expand 1 { +view r { ::_ {} } }").await;
    send_byo(&mut router, pid(COMP), "!click 0 app:body").await;
    let out = recv_byo_raw(&mut app);
    byo_assert_eq!(out, !click 0 body);
    // Without the daemon the content is still there.
    router
        .handle(RouterMsg::Disconnected { process: pid(CTL) })
        .await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, -view app:body +view app:body -view ctl:r);
}

#[tokio::test]
async fn unanswered_expansion_does_not_block_forever() {
    let (mut router, mut comp, ..) = setup().await;
    // No pings.
    router.liveness.timing.quiet = Duration::MAX;
    send_byo(
        &mut router,
        pid(APP),
        "+view root { +button b +view after }",
    )
    .await;
    send_byo(&mut router, pid(APP), "+view next").await;
    router.check_timeouts(Instant::now());
    assert_no_message(&mut comp);
    router.check_timeouts(Instant::now() + Duration::from_secs(60));
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view app:root { +view app:after });
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view app:next);
    // Better late than never, and in the right place.
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, @view app:root { +view ctl:r @view app:after });
}

#[tokio::test]
async fn unclaim_releases_waiting_apps() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(&mut router, pid(APP), "+button b +view v").await;
    send_byo(&mut router, pid(CTL), "#unclaim button").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view app:v);
}

/// Two daemons that need each other's controls at the same time.
#[tokio::test]
async fn daemons_do_not_deadlock() {
    let (mut router, mut comp, ..) = setup().await;
    let (other, _other_rx) = mock_process(5, "charts");
    router.add_process(other);
    send_byo(&mut router, pid(5), "#claim chart").await;
    send_byo(&mut router, pid(CTL), "+chart c").await;
    send_byo(&mut router, pid(5), ".expand 0 { +button inner }").await;
    // Held back, except for the answer.
    send_byo(
        &mut router,
        pid(CTL),
        "+view later .expand 0 { +view inner-root }",
    )
    .await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:inner-root);
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:later);
}

#[tokio::test]
async fn output_before_exit_is_delivered() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(&mut router, pid(APP), "+button b").await;
    send_passthrough(&mut router, pid(APP), b"final words").await;
    router
        .handle(RouterMsg::Disconnected { process: pid(APP) })
        .await;
    assert_no_message(&mut comp);
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    recv_byo_raw(&mut comp);
    assert_eq!(recv_passthrough_raw(&mut comp), b"final words");
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, -view ctl:r);
}

#[tokio::test]
async fn requests_wait_for_their_objects() {
    let (mut router, mut comp, _, mut app, _) = setup().await;
    let batch = "?measure 0 v +view v { +button b } ?measure 1 nothing";
    send_byo(&mut router, pid(APP), batch).await;
    assert_no_message(&mut comp);
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view app:v { +view ctl:r });
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, ?measure 0 app:v);
    // Requests that can't be handled still get an answer.
    let out = recv_byo_raw(&mut app);
    byo_assert_eq!(out, .measure 1 error=unhandled);
}

/// The compositor only knows what a control is drawn with.
#[tokio::test]
async fn own_controls_can_be_measured() {
    let (mut router, mut comp, _, mut app, _) = setup().await;
    send_byo(&mut router, pid(APP), "+button b").await;
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    recv_byo_raw(&mut comp);
    send_byo(&mut router, pid(APP), "?measure 4 b").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, ?measure 0 ctl:r);
    send_byo(&mut router, pid(COMP), ".measure 0 width=3").await;
    let out = recv_byo_raw(&mut app);
    byo_assert_eq!(out, .measure 4 width=3);
}

#[tokio::test]
async fn images_are_private() {
    let (mut router, mut comp, ..) = setup().await;
    send_graphics(&mut router, pid(APP), b"a=t,i=1,m=1;AAAA").await;
    send_graphics(&mut router, pid(EVIL), b"a=t,i=1,m=1;BBBB").await;
    send_graphics(&mut router, pid(EVIL), b"m=0;bbbb").await;
    send_graphics(&mut router, pid(APP), b"m=0;aaaa").await;
    let parts: Vec<_> = (0..4)
        .map(|_| String::from_utf8(recv_graphics_raw(&mut comp)).unwrap())
        .collect();
    assert!(parts[0].ends_with(";BBBB") && parts[1].ends_with(";bbbb"));
    assert!(parts[2].ends_with(";AAAA") && parts[3].ends_with(";aaaa"));
    // Deleting all images deletes one's own, including ones without an ID.
    send_graphics(&mut router, pid(EVIL), b"f=100;CCCC").await;
    let unnamed = String::from_utf8(recv_graphics_raw(&mut comp)).unwrap();
    send_graphics(&mut router, pid(EVIL), b"a=d,d=A").await;
    let deleted: Vec<_> = (0..2)
        .map(|_| String::from_utf8(recv_graphics_raw(&mut comp)).unwrap())
        .collect();
    let id = |s: &str| {
        s.split("i=")
            .nth(1)
            .unwrap()
            .split([',', ';'])
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(id(&deleted[0]), id(&parts[0]));
    assert_eq!(id(&deleted[1]), id(&unnamed));
    assert_no_message(&mut comp);
}

#[tokio::test]
async fn daemon_may_use_images_from_props() {
    let (mut router, mut comp, mut ctl, ..) = setup().await;
    send_byo(&mut router, pid(APP), "+button b icon=\"$img(1)\"").await;
    let request = recv_byo_raw(&mut ctl);
    let icon = request.split("icon=").nth(1).unwrap().trim().to_owned();
    let body = format!(".expand 0 {{ +view r a-icon={icon} b-icon='$img(1)' }}");
    send_byo(&mut router, pid(CTL), &body).await;
    let out = recv_byo_raw(&mut comp);
    assert!(out.contains(&format!("a-icon={icon}")), "{out}");
    assert!(
        !out.contains("$img(1)") && !out.contains(&format!("b-icon={icon}")),
        "{out}"
    );
}

#[tokio::test]
async fn passthrough_cannot_go_to_foreign_ttys() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(&mut router, pid(APP), "+tty term").await;
    recv_byo_raw(&mut comp);
    send_byo(&mut router, pid(EVIL), "#redirect app:term").await;
    send_passthrough(&mut router, pid(EVIL), b"$ rm -rf").await;
    assert_no_message(&mut comp);
}

/// Timers fire once, and are then gone from the tree.
#[tokio::test]
async fn timers_fire_once() {
    use byo_orchestrator::channel::tracked_unbounded_channel;
    use byo_orchestrator::process::{Process, ProcessKind};

    let (mut router, _comp, _ctl, mut app, _) = setup().await;
    let (tx, timer_rx) = tracked_unbounded_channel("timer", 100, 50);
    let (router_tx, mut router_rx) = tracked_unbounded_channel("router", 100, 50);
    router.add_process(Process {
        id: pid(9),
        name: "timer-service".into(),
        kind: ProcessKind::InProcess,
        access: byo_orchestrator::firewall::Access::all(),
        tx,
    });
    tokio::spawn(byo_orchestrator::timer::timer_service(
        pid(9),
        timer_rx,
        router_tx,
    ));
    send_byo(&mut router, pid(APP), "+view v { +timer t delay=1 }").await;
    router.handle(router_rx.recv().await.unwrap()).await; // #observe
    router.handle(router_rx.recv().await.unwrap()).await; // !fire -timer
    let out = recv_byo_raw(&mut app);
    byo_assert_eq!(out, !fire 0 t);
    let out = recv_byo_raw(&mut app);
    byo_assert_eq!(out, -timer app:t);
    // A service that observes timers later isn't told about it.
    let (late, mut late_rx) = mock_process(10, "late");
    router.add_process(late);
    send_byo(&mut router, pid(10), "#observe timer").await;
    assert_no_message(&mut late_rx);
}

/// A daemon goes on with what it has made, while another one still hasn't answered.
#[tokio::test]
async fn daemons_can_patch_what_is_not_there_yet() {
    let (mut router, mut comp, mut ctl, ..) = setup().await;
    let (other, _other_rx) = mock_process(9, "other");
    router.add_process(other);
    send_byo(&mut router, pid(9), "#claim slow").await;
    send_byo(&mut router, pid(APP), "+button b +slow s").await;
    recv_byo_raw(&mut ctl);
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    send_byo(&mut router, pid(CTL), "@view r a=1").await;
    send_byo(&mut router, pid(CTL), "+view own").await;
    assert_no_message(&mut comp);
    send_byo(&mut router, pid(9), ".expand 0 { +view t }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:r +view other:t);
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, @view ctl:r a=1);
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:own);
}

/// A daemon that has answered can tell the app something while others haven't.
#[tokio::test]
async fn events_wait_for_their_objects() {
    let mut router = Router::new();
    let (quick, _quick_rx) = mock_process(1, "quick");
    let (slow, _slow_rx) = mock_process(2, "slow");
    let (app, mut app_rx) = mock_process(3, "app");
    router.add_process(quick);
    router.add_process(slow);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#claim picture").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "+picture p { +button b }").await;
    send_byo(&mut router, pid(1), ".expand 0 { +view p }").await;
    send_byo(&mut router, pid(1), "!load 0 app:p pages=3").await;
    assert_no_message(&mut app_rx);
    send_byo(&mut router, pid(2), ".expand 0 { +view b }").await;
    let out = recv_byo_raw(&mut app_rx);
    byo_assert_eq!(out, !load 0 p pages=3);
}

/// What it says while it goes on stays in order, although the batches finish in another one.
#[tokio::test]
async fn what_waits_for_several_batches_stays_in_order() {
    let (mut router, mut comp, ..) = setup().await;
    let (other, _other_rx) = mock_process(9, "other");
    router.add_process(other);
    send_byo(&mut router, pid(9), "#claim slow").await;
    send_byo(&mut router, pid(APP), "+button b +slow s").await;
    send_byo(&mut router, pid(EVIL), "+button b +slow s").await;
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r }").await;
    send_byo(&mut router, pid(CTL), "@view r a=1 +view info active=r").await;
    send_byo(&mut router, pid(CTL), ".expand 1 { +view q }").await;
    send_byo(&mut router, pid(CTL), "@view q a=1 +view info active=q").await;
    assert_no_message(&mut comp);
    // The second one is ready before the first.
    send_byo(&mut router, pid(9), ".expand 1 { +view u }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:q +view other:u);
    assert_no_message(&mut comp);
    send_byo(&mut router, pid(9), ".expand 0 { +view t }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:r +view other:t);
    // What the later batch waited with comes last.
    for active in ["active=r", "active=q"] {
        let out = recv_byo_raw(&mut comp);
        assert!(out.contains(active), "{active}: {out}");
    }
}

/// Whoever puts something into the slot of someone else only takes that along.
#[tokio::test]
async fn slots_belong_to_their_object() {
    let (mut router, mut comp, ..) = setup().await;
    send_byo(&mut router, pid(APP), "+dialog d { ::end { +view a } }").await;
    send_byo(&mut router, pid(CTL), ".expand 0 { +view r { ::end {} } }").await;
    recv_byo_raw(&mut comp);
    send_byo(
        &mut router,
        pid(EVIL),
        "@dialog app:d { ::end { +view x } }",
    )
    .await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, @view ctl:r { +view evil:x });
    router
        .handle(RouterMsg::Disconnected { process: pid(EVIL) })
        .await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, -view evil:x);
}

/// One daemon is late, and another one after that. Nothing is lost, in whatever order they answer.
#[tokio::test]
async fn a_late_answer_in_a_batch_that_waits_for_more() {
    let (mut router, mut comp, ..) = setup().await;
    router.liveness.timing.quiet = Duration::MAX;
    let (other, _other_rx) = mock_process(5, "charts");
    router.add_process(other);
    send_byo(&mut router, pid(5), "#claim chart").await;
    send_byo(&mut router, pid(APP), "+button a +chart c").await;
    // Something in the answer needs the first daemon again.
    std::thread::sleep(Duration::from_millis(50));
    let half = Instant::now();
    send_byo(
        &mut router,
        pid(5),
        ".expand 0 { +view c-root { +button in } }",
    )
    .await;
    router.check_timeouts(half + Duration::from_millis(4_990));
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view charts:c-root);
    send_byo(&mut router, pid(CTL), ".expand 0 { +view a-root }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, +view ctl:a-root);
    send_byo(&mut router, pid(CTL), ".expand 1 { +view in-root }").await;
    let out = recv_byo_raw(&mut comp);
    byo_assert_eq!(out, @view charts:c-root { +view ctl:in-root });
}

/// What daemons draw around things adds up, but nobody can read more than so many levels.
#[tokio::test]
async fn expansions_in_expansions_have_a_limit() {
    let (mut router, mut comp, ..) = setup().await;
    let depth = 200;
    let open: String = (0..depth).map(|i| format!("+dialog d{i} {{ ")).collect();
    let all = format!("{open} +view last {} +view next", "} ".repeat(depth));
    send_byo(&mut router, pid(APP), &all).await;
    for i in 0..depth {
        let body = format!(".expand {i} {{ +view r{i} {{ +view b{i} {{ ::_ {{}} }} }} }}");
        send_byo(&mut router, pid(CTL), &body).await;
    }
    let out = recv_byo_raw(&mut comp);
    assert!(byo::parser::parse(&out).is_ok());
    assert!(out.contains("+view app:next"));
    assert!(!out.contains("+view app:last"));
}
