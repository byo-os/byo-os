use byo::byo_assert_eq;
use byo::protocol::{Command, Prop, RequestKind};

use crate::{assert_no_message, mock_process, pid, recv_byo_raw, send_byo, try_recv_byo};
use byo_orchestrator::router::Router;

/// Test 8: Claim registration is fire-and-forget.
///
/// Expected flow:
/// 1. Controls daemon sends `?claim 0 button`
/// 2. Router registers the claim internally
/// 3. No message is sent back to controls (fire-and-forget)
/// 4. With an empty state tree, no replay occurs either
#[tokio::test]
async fn claim_registration() {
    let mut router = Router::new();
    let (controls, mut controls_rx) = mock_process(1, "controls");
    router.add_process(controls);

    send_byo(&mut router, pid(1), "#claim button").await;

    // Fire-and-forget: no echo, no replay (state tree is empty).
    assert_no_message(&mut controls_rx);
}

/// Test 9: Basic expansion cycle.
///
/// Expected flow:
/// 1. Compositor observes `view,text`
/// 2. Controls daemon claims `button`
/// 3. App sends `+button save label="Save"`
/// 4. Router sees button is claimed by controls, sends
///    `?expand 0 app:save kind=button label="Save"` to controls
/// 5. Controls responds with
///    `.expand 0 { +view save-root class="btn" { +text save-label content="Save" } }`
/// 6. Router qualifies expansion IDs under "controls", rewrites batch
/// 7. Compositor receives:
///    `+view controls:save-root class="btn" { +text controls:save-label content="Save" }`
#[tokio::test]
async fn basic_expansion() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    // Step 1: Compositor observes view and text.
    send_byo(&mut router, pid(1), "#observe view,text").await;

    // Step 2: Controls daemon claims button.
    send_byo(&mut router, pid(2), "#claim button").await;

    // Step 3: App sends a button upsert.
    send_byo(&mut router, pid(3), "+button save label=\"Save\"").await;

    // Step 4: Controls daemon should receive a ?expand request.
    // Check what messages are available on each channel.
    let compositor_msg = try_recv_byo(&mut compositor_rx);
    assert!(
        compositor_msg.is_none(),
        "compositor should have no message yet, got: {:?}",
        compositor_msg
    );

    let expand_msg_opt = try_recv_byo(&mut controls_rx);
    assert!(
        expand_msg_opt.is_some(),
        "controls should have received ?expand, but channel is empty"
    );
    let expand_msg = expand_msg_opt.unwrap();
    byo_assert_eq!(expand_msg, ?expand 0 app:save kind=button label="Save");

    // Step 5: Controls responds with expansion.
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view save-root class=\"btn\" { +text save-label content=\"Save\" } }",
    )
    .await;

    // Step 6-7: Compositor should now receive the rewritten batch.
    let s = recv_byo_raw(&mut compositor_rx);
    let cmds = byo::parser::parse(&s).unwrap();

    // Expect: +view controls:save-root class="btn" { +text controls:save-label content="Save" }
    // That is: Upsert, Push, Upsert, Pop
    assert_eq!(
        cmds.len(),
        4,
        "expected 4 commands, got {}: {s}",
        cmds.len()
    );
    assert!(
        matches!(
            &cmds[0],
            Command::Upsert { kind, id, props }
            if *kind == "view" && *id == "controls:save-root"
               && props.iter().any(|p| matches!(p, Prop::Value { key, value } if *key == "class" && value.as_ref() == "btn"))
        ),
        "expected +view controls:save-root, got: {s}"
    );
    assert!(
        matches!(&cmds[1], Command::Push { .. }),
        "expected Push, got: {s}"
    );
    assert!(
        matches!(
            &cmds[2],
            Command::Upsert { kind, id, props }
            if *kind == "text" && *id == "controls:save-label"
               && props.iter().any(|p| matches!(p, Prop::Value { key, value } if *key == "content" && value.as_ref() == "Save"))
        ),
        "expected +text controls:save-label, got: {s}"
    );
    assert!(matches!(&cmds[3], Command::Pop), "expected Pop, got: {s}");

    // No further messages.
    assert_no_message(&mut compositor_rx);
}

/// Test 10: Expansion with native siblings preserved in order.
///
/// Expected flow:
/// 1. Compositor observes `view,text`
/// 2. Controls claims `button`
/// 3. App sends `+view root { +view child1 +button save label="Save" +view child3 }`
/// 4. Router expands button, sends `?expand` to controls
/// 5. Controls responds `.expand 0 { +view save-root class="btn" }`
/// 6. Compositor gets:
///    `+view app:root { +view app:child1 +view controls:save-root class="btn" +view app:child3 }`
///    (button replaced in-place, native siblings preserved)
#[tokio::test]
async fn expansion_with_native_siblings() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    send_byo(&mut router, pid(1), "#observe view,text").await;
    send_byo(&mut router, pid(2), "#claim button").await;

    // App sends a view with native children and one button.
    send_byo(
        &mut router,
        pid(3),
        "+view root { +view child1 +button save label=\"Save\" +view child3 }",
    )
    .await;

    // Controls receives ?expand.
    let expand_msg = recv_byo_raw(&mut controls_rx);
    let expand_cmds = byo::parser::parse(&expand_msg).unwrap();
    assert_eq!(expand_cmds.len(), 1);
    assert!(
        matches!(
            &expand_cmds[0],
            Command::Request {
                kind: RequestKind::Expand,
                ..
            }
        ),
        "expected ?expand, got: {expand_msg}"
    );

    // Controls responds.
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view save-root class=\"btn\" }",
    )
    .await;

    // Compositor receives the rewritten batch.
    let s = recv_byo_raw(&mut compositor_rx);
    let cmds = byo::parser::parse(&s).unwrap();

    // Expected structure:
    // +view app:root { +view app:child1 +view controls:save-root class="btn" +view app:child3 }
    // = Upsert(root) Push Upsert(child1) Upsert(save-root) Upsert(child3) Pop
    assert_eq!(
        cmds.len(),
        6,
        "expected 6 commands, got {}: {s}",
        cmds.len()
    );
    assert!(
        matches!(&cmds[0], Command::Upsert { kind, id, .. } if *kind == "view" && *id == "app:root"),
        "expected +view app:root, got: {s}"
    );
    assert!(matches!(&cmds[1], Command::Push { .. }));
    assert!(
        matches!(&cmds[2], Command::Upsert { kind, id, .. } if *kind == "view" && *id == "app:child1"),
        "expected +view app:child1, got: {s}"
    );
    assert!(
        matches!(
            &cmds[3],
            Command::Upsert { kind, id, props }
            if *kind == "view" && *id == "controls:save-root"
               && props.iter().any(|p| matches!(p, Prop::Value { key, value } if *key == "class" && value.as_ref() == "btn"))
        ),
        "expected +view controls:save-root, got: {s}"
    );
    assert!(
        matches!(&cmds[4], Command::Upsert { kind, id, .. } if *kind == "view" && *id == "app:child3"),
        "expected +view app:child3, got: {s}"
    );
    assert!(matches!(&cmds[5], Command::Pop));
}

/// Test 11: Expansion blocks subsequent output from the same app.
///
/// Expected flow:
/// 1. Compositor observes `view`
/// 2. Controls claims `button`
/// 3. App sends `+button save label="Save"` (triggers expansion, blocks queue)
/// 4. App sends `+view sidebar` (should be queued, not delivered yet)
/// 5. Controls responds `.expand 0 { +view save-root }`
/// 6. THEN compositor gets both: first the expansion result, then `+view app:sidebar`
#[tokio::test]
async fn expansion_blocks_output() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;

    // App sends a button (triggers expansion, blocks output queue).
    send_byo(&mut router, pid(3), "+button save label=\"Save\"").await;

    // Consume the ?expand from controls.
    let _expand_msg = recv_byo_raw(&mut controls_rx);

    // App sends another message while blocked.
    send_byo(&mut router, pid(3), "+view sidebar").await;

    // Compositor should have received nothing yet.
    assert_no_message(&mut compositor_rx);

    // Controls responds with expansion.
    send_byo(&mut router, pid(2), ".expand 0 { +view save-root }").await;

    // Now compositor should receive the expansion result first.
    let s1 = recv_byo_raw(&mut compositor_rx);
    let cmds1 = byo::parser::parse(&s1).unwrap();
    assert!(
        cmds1.iter().any(|c| matches!(c, Command::Upsert { kind, id, .. } if *kind == "view" && *id == "controls:save-root")),
        "expected expansion result with controls:save-root, got: {s1}"
    );

    // Then the queued sidebar message.
    let s2 = recv_byo_raw(&mut compositor_rx);
    let cmds2 = byo::parser::parse(&s2).unwrap();
    assert_eq!(cmds2.len(), 1, "expected 1 command for sidebar, got: {s2}");
    assert!(
        matches!(&cmds2[0], Command::Upsert { kind, id, .. } if *kind == "view" && *id == "app:sidebar"),
        "expected +view app:sidebar, got: {s2}"
    );
}

/// Test 12: Multiple expansions in one batch.
///
/// Expected flow:
/// 1. Compositor observes `view`
/// 2. Controls claims `button`
/// 3. App sends `+button save label="Save" +button cancel label="Cancel"`
///    (two expansions in one batch)
/// 4. Router sends `?expand 0 ...` and `?expand 1 ...` to controls
/// 5. Controls responds to both
/// 6. Only after BOTH are complete does compositor get the rewritten batch
#[tokio::test]
async fn multiple_expansions_one_batch() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;

    // App sends two buttons in one batch.
    send_byo(
        &mut router,
        pid(3),
        "+button save label=\"Save\" +button cancel label=\"Cancel\"",
    )
    .await;

    // Controls should receive two ?expand requests.
    let expand1 = recv_byo_raw(&mut controls_rx);
    let expand2 = recv_byo_raw(&mut controls_rx);

    let cmds1 = byo::parser::parse(&expand1).unwrap();
    let cmds2 = byo::parser::parse(&expand2).unwrap();
    assert_eq!(cmds1.len(), 1);
    assert_eq!(cmds2.len(), 1);
    assert!(
        matches!(
            &cmds1[0],
            Command::Request {
                kind: RequestKind::Expand,
                seq: 0,
                ..
            }
        ),
        "expected ?expand 0, got: {expand1}"
    );
    assert!(
        matches!(
            &cmds2[0],
            Command::Request {
                kind: RequestKind::Expand,
                seq: 1,
                ..
            }
        ),
        "expected ?expand 1, got: {expand2}"
    );

    // Respond to first only.
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view save-root class=\"btn-save\" }",
    )
    .await;

    // Compositor should NOT have received anything yet (second expansion still pending).
    assert_no_message(&mut compositor_rx);

    // Respond to second.
    send_byo(
        &mut router,
        pid(2),
        ".expand 1 { +view cancel-root class=\"btn-cancel\" }",
    )
    .await;

    // Now compositor should receive the full rewritten batch.
    let s = recv_byo_raw(&mut compositor_rx);
    byo_assert_eq!(s,
        +view controls:save-root class="btn-save"
        +view controls:cancel-root class="btn-cancel"
    );
}

/// Test 14: Unclaim stops future expansion.
///
/// Expected flow:
/// 1. Compositor observes `view,button`
/// 2. Controls claims `button`
/// 3. Controls unclaims `button` via `?unclaim 0 button`
/// 4. App sends `+button save label="Save"`
/// 5. Since button is no longer claimed, it's forwarded as native to compositor
/// 6. Compositor gets `+button app:save label="Save"`
#[tokio::test]
async fn unclaim_stops_expansion() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, mut _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);

    send_byo(&mut router, pid(1), "#observe view,button").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(2), "#unclaim button").await;

    // App sends a button. Since unclaimed, no expansion should happen.
    send_byo(&mut router, pid(3), "+button save label=\"Save\"").await;

    // Controls should NOT receive any ?expand.
    assert_no_message(&mut controls_rx);

    // Compositor should receive the button as a native type with qualified ID.
    let s = recv_byo_raw(&mut compositor_rx);
    let cmds = byo::parser::parse(&s).unwrap();
    assert_eq!(cmds.len(), 1, "expected 1 command, got: {s}");
    assert!(
        matches!(
            &cmds[0],
            Command::Upsert { kind, id, props }
            if *kind == "button" && *id == "app:save"
               && props.iter().any(|p| matches!(p, Prop::Value { key, value } if *key == "label" && value.as_ref() == "Save"))
        ),
        "expected +button app:save label=Save, got: {s}"
    );
}

/// A daemon that releases a type and claims it again is asked for all of them, although it has drawn them before.
#[tokio::test]
async fn claiming_again_draws_all_anew() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view,native").await;
    send_byo(&mut router, pid(2), "#claim button,bar").await;
    send_byo(&mut router, pid(3), "+bar b { +button x }").await;
    recv_byo_raw(&mut controls_rx);
    recv_byo_raw(&mut controls_rx);
    send_byo(&mut router, pid(2), ".expand 0 { +view b { ::_ {} } }").await;
    send_byo(&mut router, pid(2), ".expand 1 { +view x }").await;
    let out = recv_byo_raw(&mut compositor_rx);
    byo_assert_eq!(out, +view controls:b { +view controls:x });

    // Claiming what it has already changes nothing.
    send_byo(&mut router, pid(2), "#claim button,bar").await;
    assert_no_message(&mut controls_rx);

    send_byo(&mut router, pid(2), "#unclaim button,bar #claim button,bar").await;
    let out = recv_byo_raw(&mut controls_rx);
    byo_assert_eq!(out, ?expand 2 app:b kind=bar);
    let out = recv_byo_raw(&mut controls_rx);
    byo_assert_eq!(out, ?expand 3 app:x kind=button in=app:b);
    send_byo(&mut router, pid(2), ".expand 2 { +native b { ::_ {} } }").await;
    assert_no_message(&mut compositor_rx);
    send_byo(&mut router, pid(2), ".expand 3 { +native x }").await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("+native controls:b"), "{out}");
    assert!(out.contains("+native controls:x"), "{out}");
}

/// That is also so for those that wait for others to be drawn.
#[tokio::test]
async fn claiming_again_while_others_wait() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (slow, mut slow_rx) = mock_process(3, "slow");
    let (app, _app_rx) = mock_process(4, "app");
    for process in [compositor, controls, slow, app] {
        router.add_process(process);
    }
    send_byo(&mut router, pid(1), "#observe view,native").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "#claim icon").await;
    send_byo(&mut router, pid(4), "+button x +icon i").await;
    recv_byo_raw(&mut controls_rx);
    recv_byo_raw(&mut slow_rx);
    send_byo(&mut router, pid(2), ".expand 0 { +view x }").await;
    send_byo(&mut router, pid(2), "#unclaim button #claim button").await;
    assert_no_message(&mut controls_rx);

    send_byo(&mut router, pid(3), ".expand 0 { +view i }").await;
    let out = recv_byo_raw(&mut controls_rx);
    byo_assert_eq!(out, ?expand 1 app:x kind=button);
    while compositor_rx.try_recv().is_ok() {}
    send_byo(&mut router, pid(2), ".expand 1 { +native x }").await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("+native controls:x"), "{out}");
}

/// What a daemon has in a slot until an app has something there can also come later.
#[tokio::test]
async fn a_fallback_can_come_later() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view,text").await;
    send_byo(&mut router, pid(2), "#claim row").await;
    send_byo(
        &mut router,
        pid(3),
        "+row a +row b { ::start { +view own } }",
    )
    .await;
    recv_byo_raw(&mut controls_rx);
    recv_byo_raw(&mut controls_rx);
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view a { +view a-box { ::start {} } } }",
    )
    .await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 1 { +view b { +view b-box { ::start {} } } }",
    )
    .await;
    while compositor_rx.try_recv().is_ok() {}

    send_byo(
        &mut router,
        pid(2),
        "@view a-box { ::start { +text a-icon } } @view b-box { ::start { +text b-icon } }",
    )
    .await;
    let out = recv_byo_raw(&mut compositor_rx);
    byo_assert_eq!(out, @view controls:a-box { +text controls:a-icon });
    assert_no_message(&mut compositor_rx);
}

/// A daemon learns which of its own controls another one is in.
#[tokio::test]
async fn items_know_their_list() {
    let mut router = Router::new();
    let (controls, mut controls_rx) = mock_process(1, "controls");
    let (app, _app_rx) = mock_process(2, "app");
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#claim list,item").await;
    let batch = "+list l { +item a ::_ { +item b in=x } +view v { +item c } }";
    send_byo(&mut router, pid(2), batch).await;
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 0 app:l kind=list"
    );
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 1 app:a kind=item in=app:l"
    );
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 2 app:b kind=item in=app:l"
    );
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 3 app:c kind=item"
    );
    for seq in 0..4 {
        send_byo(
            &mut router,
            pid(1),
            &format!(".expand {seq} {{ +view e{seq} {{ ::_ {{}} }} }}"),
        )
        .await;
    }
    while controls_rx.try_recv().is_ok() {}
    send_byo(&mut router, pid(2), "@item b x=1 @list l { +item d }").await;
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 4 app:b kind=item in=app:l x=1"
    );
    assert_eq!(
        recv_byo_raw(&mut controls_rx).trim(),
        "?expand 5 app:d kind=item in=app:l"
    );
}

/// Something can be destroyed and made again in the same batch, before what it is in is made. The daemon hears of
/// that first anyway.
#[tokio::test]
async fn items_that_move_come_after_their_new_list() {
    let mut router = Router::new();
    let (controls, mut controls_rx) = mock_process(1, "controls");
    let (app, _app_rx) = mock_process(2, "app");
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#claim list,item").await;
    send_byo(&mut router, pid(2), "+item a").await;
    recv_byo_raw(&mut controls_rx);
    send_byo(&mut router, pid(1), ".expand 0 { +view e }").await;
    send_byo(&mut router, pid(2), "-item a +list l { +item a }").await;
    let expected = [
        "?expand 1 app:l kind=list",
        "-item app:a",
        "?expand 2 app:a kind=item in=app:l",
    ];
    for request in expected {
        assert_eq!(recv_byo_raw(&mut controls_rx).trim(), request);
    }
}

/// What a daemon adds to its expansion later belongs to it like the rest.
#[tokio::test]
async fn additions_belong_to_the_expansion() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, _controls_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim box").await;
    send_byo(&mut router, pid(3), "+box b { +view icon }").await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view root { +view old } }",
    )
    .await;
    while compositor_rx.try_recv().is_ok() {}

    // A place for the content of the app
    let new = "-view old @view root { +view new { ::_ {} } }";
    send_byo(&mut router, pid(2), new).await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("-view controls:old"), "{out}");
    let (new, icon) = (out.find("+view controls:new"), out.find("+view app:icon"));
    assert!(new.is_some() && new < icon, "{out}");

    // The next expansion replaces all of it.
    send_byo(&mut router, pid(3), "@box b x=1").await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 1 { +view root { +view other } }",
    )
    .await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("-view controls:new"), "{out}");
}

/// A daemon can have controls in what it makes itself, and not only in expansions.
#[tokio::test]
async fn daemon_uses_its_own_controls() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (daemon, mut daemon_rx) = mock_process(2, "controls");
    router.add_process(comp);
    router.add_process(daemon);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(
        &mut router,
        pid(2),
        "+view window { +button done label=Done }",
    )
    .await;
    let out = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(out, ?expand 0 controls:done kind=button label=Done);

    // Its answer comes while its own output waits for it.
    send_byo(&mut router, pid(2), ".expand 0 { +view done-root }").await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view controls:window { +view controls:done-root });
}

/// All that a daemon was asked since the last time
fn asked(rx: &mut crate::TrackedUnboundedReceiver<crate::WriteMsg>) -> Vec<String> {
    let mut all = Vec::new();
    while let Some(out) = crate::try_recv_byo(rx) {
        all.extend(out.trim().lines().map(|line| line.trim().to_owned()));
    }
    all
}

/// With a single phone, each control is on it, wherever it is.
#[tokio::test]
async fn everything_is_on_the_only_phone() {
    let mut router = Router::new();
    let (compositor, _compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(compositor);
    router.add_process(controls);
    router.add_process(app);
    send_byo(&mut router, pid(1), "+screen s main device=phone").await;
    send_byo(&mut router, pid(2), "#claim list,item,button").await;
    let batch = "+button top +view v { +list l { +item i } }";
    send_byo(&mut router, pid(3), batch).await;
    let expected = [
        "?expand 0 app:top kind=button device=phone",
        "?expand 1 app:l kind=list device=phone",
        "?expand 2 app:i kind=item in=app:l device=phone",
    ];
    assert_eq!(asked(&mut controls_rx), expected);
    // What another control is drawn with
    send_byo(&mut router, pid(2), ".expand 0 { +view a }").await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 1 { +view b { +button more ::_ {} } }",
    )
    .await;
    let nested = ["?expand 3 controls:more kind=button device=phone"];
    assert_eq!(asked(&mut controls_rx), nested);
    for (seq, id) in [(2, "c"), (3, "d")] {
        let answer = format!(".expand {seq} {{ +view {id} }}");
        send_byo(&mut router, pid(2), &answer).await;
    }
    assert!(asked(&mut controls_rx).is_empty());

    // It becomes a desktop, and all of them are asked for once. The list asks for its own button.
    send_byo(&mut router, pid(1), "@screen s ~device").await;
    let expected = [
        "?expand 4 app:top kind=button",
        "?expand 5 app:l kind=list",
        "?expand 6 app:i kind=item in=app:l",
    ];
    assert_eq!(asked(&mut controls_rx), expected);
    send_byo(
        &mut router,
        pid(2),
        ".expand 5 { +view b { +button more ::_ {} } }",
    )
    .await;
    let nested = ["?expand 7 controls:more kind=button"];
    assert_eq!(asked(&mut controls_rx), nested);
    for (seq, id) in [(4, "a"), (6, "c"), (7, "d")] {
        let answer = format!(".expand {seq} {{ +view {id} }}");
        send_byo(&mut router, pid(2), &answer).await;
    }
    assert!(asked(&mut controls_rx).is_empty());

    // A compositor that starts again changes nothing.
    router
        .handle(crate::RouterMsg::Disconnected { process: pid(1) })
        .await;
    let (compositor, _compositor_rx) = mock_process(4, "compositor");
    router.add_process(compositor);
    send_byo(&mut router, pid(4), "+screen s main").await;
    assert!(asked(&mut controls_rx).is_empty());
}

/// With several kinds, it depends on what is around something, also in what other daemons draw.
#[tokio::test]
async fn what_is_around_says_the_device() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (controls, mut controls_rx) = mock_process(2, "controls");
    let (windows, mut windows_rx) = mock_process(3, "windows");
    let (app, _app_rx) = mock_process(4, "app");
    for process in [compositor, controls, windows, app] {
        router.add_process(process);
    }
    send_byo(
        &mut router,
        pid(1),
        "#observe view +screen a main +screen b device=phone",
    )
    .await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "#claim app-window").await;
    let batch = "+button x device=phone
         +button y screen=compositor:b
         +view v screen=b { +button z +view w device=desktop { +button q } }
         +view u device=phone { +button r }";
    send_byo(&mut router, pid(4), batch).await;
    let expected = [
        // Without a screen, it is on the main one. It can't say anything else itself.
        "?expand 0 app:x kind=button",
        "?expand 1 app:y kind=button device=phone screen=compositor:b",
        "?expand 2 app:z kind=button device=phone",
        "?expand 3 app:q kind=button",
        "?expand 4 app:r kind=button device=phone",
    ];
    assert_eq!(asked(&mut controls_rx), expected);
    for seq in 0..5 {
        let answer = format!(".expand {seq} {{ +view e{seq} }}");
        send_byo(&mut router, pid(2), &answer).await;
    }
    asked(&mut compositor_rx);

    // The window daemon puts a window on the phone.
    let window = "+app-window n { +button ok }";
    send_byo(&mut router, pid(4), window).await;
    asked(&mut windows_rx);
    assert_eq!(asked(&mut controls_rx), ["?expand 5 app:ok kind=button"]);
    send_byo(&mut router, pid(2), ".expand 5 { +view e5 }").await;
    let root = ".expand 0 { +view root device=phone { +view body { ::_ {} } } }";
    send_byo(&mut router, pid(3), root).await;
    // Nobody sees the one for a desktop first.
    let again = ["?expand 6 app:ok kind=button device=phone"];
    assert_eq!(asked(&mut controls_rx), again);
    assert!(asked(&mut compositor_rx).is_empty());
    let answer = ".expand 6 { +view e5 class=large }";
    send_byo(&mut router, pid(2), answer).await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("+view controls:e5 class=large"), "{out}");
    assert_no_message(&mut compositor_rx);

    // It goes to the desktop, with a command of its own, and its content isn't touched otherwise.
    send_byo(&mut router, pid(3), "@view root ~device").await;
    let again = ["?expand 7 app:ok kind=button"];
    assert_eq!(asked(&mut controls_rx), again);
    assert!(asked(&mut compositor_rx).is_empty());
    send_byo(&mut router, pid(2), ".expand 7 { +view e5 }").await;
    let out = recv_byo_raw(&mut compositor_rx);
    assert!(out.contains("@view windows:root ~device"), "{out}");
    assert!(out.contains("@view controls:e5 ~class"), "{out}");

    // Something is moved to something else.
    send_byo(&mut router, pid(4), "@view v { @button x @button r }").await;
    assert!(asked(&mut controls_rx).is_empty(), "naming moves nothing");
    send_byo(&mut router, pid(4), "@view w { +button r }").await;
    assert_eq!(asked(&mut controls_rx), ["?expand 8 app:r kind=button"]);
    send_byo(&mut router, pid(2), ".expand 8 { +view e4 }").await;
    assert!(asked(&mut controls_rx).is_empty());
}
