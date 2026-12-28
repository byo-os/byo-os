use byo::byo_assert_eq;
use byo::protocol::Command;

use crate::{assert_no_message, mock_process, pid, recv_byo_raw, send_byo};
use byo_orchestrator::router::{Router, RouterMsg};

/// Test 38: App disconnect notifies compositor and cleans state.
///
/// Expected message flow:
/// 1. Compositor observes `view`
/// 2. App sends `+view sidebar class="w-64"`, compositor receives it
/// 3. App disconnects via `RouterMsg::Disconnected { process: app_pid }`
/// 4. Compositor receives `-view app:sidebar` (destroy notification)
/// 5. State tree is cleaned up
/// 6. A new observer registers — it should get NO resync for disconnected app
#[tokio::test]
async fn app_disconnect_cleans_state() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, mut _app_rx) = mock_process(2, "app");
    router.add_process(compositor);
    router.add_process(app);

    // Step 1: Compositor observes view.
    send_byo(&mut router, pid(1), "#observe view").await;

    // Step 2: App sends a view upsert.
    send_byo(&mut router, pid(2), "+view sidebar class=\"w-64\"").await;

    // Compositor receives the upsert.
    let s = recv_byo_raw(&mut compositor_rx);
    let cmds = byo::parser::parse(&s).unwrap();
    assert_eq!(cmds.len(), 1);
    assert!(
        matches!(
            &cmds[0],
            Command::Upsert { kind, id, .. } if *kind == "view" && *id == "app:sidebar"
        ),
        "expected +view app:sidebar, got: {s}"
    );

    // Step 3: App disconnects.
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;

    // Step 4: Compositor receives destroy notification.
    let destroy_s = recv_byo_raw(&mut compositor_rx);
    let destroy_cmds = byo::parser::parse(&destroy_s).unwrap();
    assert_eq!(
        destroy_cmds.len(),
        1,
        "expected 1 destroy command, got: {destroy_s}"
    );
    assert!(
        matches!(
            &destroy_cmds[0],
            Command::Destroy { kind, id } if *kind == "view" && *id == "app:sidebar"
        ),
        "expected -view app:sidebar, got: {destroy_s}"
    );

    // Step 5: Register a NEW observer. State was cleaned, so no resync.
    let (a11y, mut a11y_rx) = mock_process(3, "a11y");
    router.add_process(a11y);
    send_byo(&mut router, pid(3), "#observe view").await;

    assert_no_message(&mut a11y_rx);
}

/// Test 39: Daemon disconnect removes claims — subsequent app commands bypass expansion.
///
/// Expected message flow:
/// 1. Compositor observes `view,button`
/// 2. Controls daemon claims `button`
/// 3. Controls disconnects via `RouterMsg::Disconnected { process: controls_pid }`
/// 4. Router removes the claim for `button`
/// 5. App sends `+button save label="Save"` — button is no longer claimed
/// 6. Compositor receives `+button app:save label="Save"` as native (no expansion)
#[tokio::test]
async fn daemon_disconnect_removes_claims() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut _controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    // Step 1: Compositor observes view and button.
    send_byo(&mut router, pid(1), "#observe view,button").await;

    // Step 2: Controls daemon claims button.
    send_byo(&mut router, pid(2), "#claim button").await;

    // Step 3: Controls disconnects.
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;

    // Step 4: Claim for button should be removed.

    // Step 5: App sends a button. Since button is no longer claimed, no expansion occurs.
    send_byo(&mut router, pid(3), "+button save label=\"Save\"").await;

    // Step 6: Compositor should receive the button as a native type with qualified ID.
    let s = recv_byo_raw(&mut compositor_rx);
    let cmds = byo::parser::parse(&s).unwrap();
    assert_eq!(cmds.len(), 1, "expected 1 command, got {}: {s}", cmds.len());
    assert!(
        matches!(
            &cmds[0],
            Command::Upsert { kind, id, props }
            if *kind == "button" && *id == "app:save"
               && props.iter().any(|p| matches!(p, byo::Prop::Value { key, value } if *key == "label" && value.as_ref() == "Save"))
        ),
        "expected +button app:save label=Save, got: {s}"
    );

    // No further messages.
    assert_no_message(&mut compositor_rx);
}

/// Test 40: App disconnect with expansion — compositor receives destroys for
/// expansion children, and daemon is notified.
///
/// Expected flow:
/// 1. Controls daemon claims `button`, compositor observes `view,text`
/// 2. App creates `+button save label="Save"` → daemon expands
/// 3. App disconnects
/// 4. Compositor receives `-view controls:save-root` (expansion child destroy)
/// 5. Controls daemon receives destroy notifications for its expansion objects
#[tokio::test]
async fn app_disconnect_with_expansion_notifies_observers() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, mut _app_rx) = mock_process(2, "app");
    let (controls, mut controls_rx) = mock_process(3, "controls");
    router.add_process(compositor);
    router.add_process(app);
    router.add_process(controls);

    send_byo(&mut router, pid(1), "#observe view,text").await;
    send_byo(&mut router, pid(3), "#claim button").await;

    // App creates a button (triggers expansion).
    send_byo(&mut router, pid(2), "+button save label=Save").await;

    // Controls daemon receives expand request.
    let expand_msg = recv_byo_raw(&mut controls_rx);
    assert!(
        expand_msg.contains("?expand"),
        "expected expand request, got: {expand_msg}"
    );

    // Controls daemon responds with expansion.
    send_byo(
        &mut router,
        pid(3),
        ".expand 0 { +view save-root class=btn { +text save-label content=Save } }",
    )
    .await;

    // Consume compositor's rewritten output.
    let _ = recv_byo_raw(&mut compositor_rx);

    // App disconnects.
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;

    // Compositor should receive destroy for the expansion objects.
    // The source `-button app:save` is not observed (compositor observes view,text),
    // so it gets destroys for the topmost observed descendants.
    let destroy_s = recv_byo_raw(&mut compositor_rx);
    let destroy_cmds = byo::parser::parse(&destroy_s).unwrap();

    // The label is inside the root, so destroying the root covers it.
    let destroy_kinds: Vec<(&str, &str)> = destroy_cmds
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Destroy { kind, id } => Some((&**kind, &**id)),
            _ => None,
        })
        .collect();

    assert_eq!(destroy_kinds, [("view", "controls:save-root")]);

    // Controls daemon should be notified about its expansion objects.
    let daemon_msg = recv_byo_raw(&mut controls_rx);
    let daemon_cmds = byo::parser::parse(&daemon_msg).unwrap();
    let daemon_destroys: Vec<(&str, &str)> = daemon_cmds
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Destroy { kind, id } => Some((&**kind, &**id)),
            _ => None,
        })
        .collect();

    assert!(
        daemon_destroys
            .iter()
            .any(|(k, id)| *k == "view" && *id == "controls:save-root"),
        "daemon should be notified about -view controls:save-root, got: {daemon_msg}"
    );

    // No further messages.
    assert_no_message(&mut compositor_rx);
}

/// Test 41: Daemon disconnect removes expansion objects from compositor.
///
/// Expected flow:
/// 1. Controls daemon claims `button`, compositor observes `view,text`
/// 2. App creates `+button save label="Save"` → daemon expands
/// 3. Controls daemon disconnects
/// 4. Compositor receives destroys for daemon's expansion objects
/// 5. App's source object (`button save`) remains in state for re-expansion
#[tokio::test]
async fn daemon_disconnect_removes_expansion_from_compositor() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, mut _app_rx) = mock_process(2, "app");
    let (controls, mut controls_rx) = mock_process(3, "controls");
    router.add_process(compositor);
    router.add_process(app);
    router.add_process(controls);

    send_byo(&mut router, pid(1), "#observe view,text").await;
    send_byo(&mut router, pid(3), "#claim button").await;

    // App creates a button (triggers expansion).
    send_byo(&mut router, pid(2), "+button save label=Save").await;

    // Controls daemon receives expand request.
    let _ = recv_byo_raw(&mut controls_rx);

    // Controls daemon responds with expansion.
    send_byo(
        &mut router,
        pid(3),
        ".expand 0 { +view save-root class=btn { +text save-label content=Save } }",
    )
    .await;

    // Consume compositor's rewritten output.
    let _ = recv_byo_raw(&mut compositor_rx);

    // Controls daemon disconnects.
    router
        .handle(RouterMsg::Disconnected { process: pid(3) })
        .await;

    // Compositor should receive destroy for the daemon's expansion objects.
    let destroy_s = recv_byo_raw(&mut compositor_rx);
    let destroy_cmds = byo::parser::parse(&destroy_s).unwrap();

    let destroy_kinds: Vec<(&str, &str)> = destroy_cmds
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Destroy { kind, id } => Some((&**kind, &**id)),
            _ => None,
        })
        .collect();

    assert!(
        destroy_kinds
            .iter()
            .any(|(k, id)| *k == "view" && *id == "controls:save-root"),
        "expected -view controls:save-root, got: {destroy_s}"
    );

    assert_no_message(&mut compositor_rx);

    // Verify source object survives: a new daemon claiming button should
    // receive a re-expand for the app's existing button.
    let (controls2, mut controls2_rx) = mock_process(4, "controls2");
    router.add_process(controls2);
    send_byo(&mut router, pid(4), "#claim button").await;

    let replay_msg = recv_byo_raw(&mut controls2_rx);
    assert!(
        replay_msg.contains("?expand") && replay_msg.contains("app:save"),
        "new daemon should receive re-expand for app:save, got: {replay_msg}"
    );
}

/// Test 42: Disconnect with multiple objects — all are cleaned up.
///
/// App has multiple root objects. All should get destroy notifications.
#[tokio::test]
async fn disconnect_multiple_objects() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, mut _app_rx) = mock_process(2, "app");
    router.add_process(compositor);
    router.add_process(app);

    send_byo(&mut router, pid(1), "#observe view").await;

    // App creates multiple views.
    send_byo(
        &mut router,
        pid(2),
        "+view sidebar class=w-64 +view content class=flex-1 +view footer class=h-12",
    )
    .await;
    let _ = recv_byo_raw(&mut compositor_rx);

    // App disconnects.
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;

    // Compositor should receive destroy for all objects.
    let destroy_s = recv_byo_raw(&mut compositor_rx);
    let destroy_cmds = byo::parser::parse(&destroy_s).unwrap();

    let destroy_ids: Vec<&str> = destroy_cmds
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Destroy { id, .. } => Some(&**id),
            _ => None,
        })
        .collect();

    assert_eq!(
        destroy_ids.len(),
        3,
        "expected 3 destroys, got {}: {destroy_s}",
        destroy_ids.len()
    );
    assert!(destroy_ids.contains(&"app:sidebar"), "missing app:sidebar");
    assert!(destroy_ids.contains(&"app:content"), "missing app:content");
    assert!(destroy_ids.contains(&"app:footer"), "missing app:footer");
}

/// A daemon that dies before answering `?expand` must not leave the app blocked,
/// and the control must appear once a new daemon claims the type.
#[tokio::test]
async fn daemon_disconnect_mid_expansion_releases_app() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (daemon, _daemon_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(comp);
    router.add_process(daemon);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "+view root { +button save }").await;
    send_byo(&mut router, pid(3), "+view queued").await;
    assert_no_message(&mut comp_rx);

    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view app:root);
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view app:queued);

    let (daemon, mut daemon_rx) = mock_process(4, "controls");
    router.add_process(daemon);
    send_byo(&mut router, pid(4), "#claim button").await;
    let req = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(req, ?expand 0 app:save kind=button);
    send_byo(&mut router, pid(4), ".expand 0 { +view b }").await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out,
        @view app:root { +view controls:b }
    );
}

/// A batch waiting on two daemons survives one of them dying: the other's
/// expansion is still delivered, and destroys of the dead daemon's types stick.
#[tokio::test]
async fn daemon_disconnect_mid_expansion_keeps_other_daemon() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (dead, _dead_rx) = mock_process(2, "controls");
    let (live, _live_rx) = mock_process(3, "charts");
    let (app, _app_rx) = mock_process(4, "app");
    router.add_process(comp);
    router.add_process(dead);
    router.add_process(live);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "#claim chart").await;
    send_byo(&mut router, pid(4), "+button old").await;
    send_byo(&mut router, pid(2), ".expand 0 { +view old-root }").await;
    let _ = recv_byo_raw(&mut comp_rx);

    send_byo(&mut router, pid(4), "-button old +button b +chart c").await;
    send_byo(&mut router, pid(2), ".expand 1 { +view b-root }").await;
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, -view controls:old-root);

    send_byo(&mut router, pid(3), ".expand 0 { +view c-root }").await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view charts:c-root);

    // Only the button that still exists is replayed.
    let (daemon, mut daemon_rx) = mock_process(5, "controls");
    router.add_process(daemon);
    send_byo(&mut router, pid(5), "#claim button").await;
    let req = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(req, ?expand 0 app:b kind=button);
    assert_no_message(&mut daemon_rx);
}

/// A daemon that comes back while a batch waits for another one only sees the old props at first.
#[tokio::test]
async fn new_daemons_get_props_that_were_on_their_way() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (dead, _dead_rx) = mock_process(2, "controls");
    let (live, _live_rx) = mock_process(3, "charts");
    let (app, _app_rx) = mock_process(4, "app");
    for process in [comp, dead, live, app] {
        router.add_process(process);
    }
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "#claim chart").await;
    send_byo(&mut router, pid(4), "+button b label=A").await;
    send_byo(&mut router, pid(2), ".expand 0 { +view r }").await;
    recv_byo_raw(&mut comp_rx);
    send_byo(&mut router, pid(4), "@button b label=B +chart c").await;
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;
    let (daemon, mut daemon_rx) = mock_process(5, "controls");
    router.add_process(daemon);
    send_byo(&mut router, pid(5), "#claim button").await;
    let req = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(req, ?expand 0 app:b kind=button label=A);
    send_byo(&mut router, pid(5), ".expand 0 { +view r }").await;
    send_byo(&mut router, pid(3), ".expand 0 { +view c-root }").await;
    let req = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(req, ?expand 1 app:b kind=button label=B);
}

/// Whoever waits for an answer from a process that is gone gets one.
#[tokio::test]
async fn waiting_ends_with_the_other_side() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, mut app_rx) = mock_process(2, "app");
    router.add_process(compositor);
    router.add_process(app);
    send_byo(
        &mut router,
        pid(1),
        "#observe view #handle view?frame +view own",
    )
    .await;
    send_byo(&mut router, pid(2), "+view v ?frame 7 v ?frame 8 v").await;
    send_byo(&mut router, pid(2), "!hint 3 compositor:own").await;
    while compositor_rx.try_recv().is_ok() {}
    assert_no_message(&mut app_rx);

    router
        .handle(RouterMsg::Disconnected { process: pid(1) })
        .await;
    let out = recv_byo_raw(&mut app_rx);
    byo_assert_eq!(out, !ack hint 3 handled=false);
    let out = recv_byo_raw(&mut app_rx);
    byo_assert_eq!(out, .frame 7 error=unhandled);
    let out = recv_byo_raw(&mut app_rx);
    byo_assert_eq!(out, .frame 8 error=unhandled);
    assert_no_message(&mut app_rx);
}

/// A `lock` is still there if whoever has made it crashes, as a compositor may start before the next one of that name.
#[tokio::test]
async fn a_lock_outlives_its_maker() {
    let mut router = Router::new();
    let (lock, _lock_rx) = mock_process(2, "lock");
    router.add_process(lock);
    let payload = "+lock one { +view inside } +lock two +view other";
    send_byo(&mut router, pid(2), payload).await;
    router
        .handle(RouterMsg::Disconnected { process: pid(2) })
        .await;

    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    router.add_process(compositor);
    send_byo(&mut router, pid(1), "#observe lock,view").await;
    let said = recv_byo_raw(&mut compositor_rx);
    assert!(
        said.contains("+lock lock:one") && said.contains("+lock lock:two"),
        "{said}"
    );
    assert!(!said.contains("+view"), "{said}");

    // The next one takes over, and only that unlocks it.
    let (lock, _lock_rx) = mock_process(3, "lock");
    router.add_process(lock);
    send_byo(&mut router, pid(3), "+lock one { +view field }").await;
    let said = recv_byo_raw(&mut compositor_rx);
    assert!(
        said.contains("-lock lock:two") && said.contains("+view lock:field"),
        "{said}"
    );
    assert!(!said.contains("-lock lock:one"), "{said}");
    send_byo(&mut router, pid(3), "@lock one open").await;
    assert!(recv_byo_raw(&mut compositor_rx).contains("@lock lock:one open"));
    router
        .handle(RouterMsg::Disconnected { process: pid(3) })
        .await;
    assert!(recv_byo_raw(&mut compositor_rx).contains("-lock lock:one"));
}
