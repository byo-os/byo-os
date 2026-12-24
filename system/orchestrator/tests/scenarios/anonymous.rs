//! Anonymous (`_`) objects behave like named ones, minus being referenceable.

use byo::byo_assert_eq;
use byo_orchestrator::router::Router;

use crate::{assert_no_message, mock_process, pid, recv_byo_raw, send_byo};

/// Anonymous parents keep their place in the tree, so a late observer sees the
/// same structure as one that was there from the start.
#[tokio::test]
async fn anonymous_parents_survive_replay() {
    let mut router = Router::new();
    let (app, _app_rx) = mock_process(1, "app");
    router.add_process(app);
    send_byo(
        &mut router,
        pid(1),
        "+view root { +view x +view _ { +view inner } +view y }",
    )
    .await;

    let (comp, mut comp_rx) = mock_process(2, "comp");
    router.add_process(comp);
    send_byo(&mut router, pid(2), "#observe view").await;

    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out,
        +view app:root {
            +view app:x
            +view app:_anon-0 { +view app:inner }
            +view app:y
        }
    );
}

/// Two anonymous siblings are distinct objects.
#[tokio::test]
async fn anonymous_objects_get_distinct_ids() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (app, _app_rx) = mock_process(2, "app");
    router.add_process(comp);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "+view _ +view _").await;

    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view app:_anon-0 +view app:_anon-1);
}

/// Anonymous controls are expanded.
#[tokio::test]
async fn anonymous_claimed_type_expands() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (daemon, mut daemon_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(comp);
    router.add_process(daemon);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "+view root { +button _ label=Hi }").await;

    let req = recv_byo_raw(&mut daemon_rx);
    byo_assert_eq!(req, ?expand 0 app:_anon-0 kind=button label=Hi);
    send_byo(&mut router, pid(2), ".expand 0 { +view b }").await;

    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, +view app:root { +view controls:b });
}

/// Anonymous objects inside an expansion keep their identity when the source is
/// re-expanded, so only real changes reach the compositor.
#[tokio::test]
async fn anonymous_in_expansion_reconciles() {
    let mut router = Router::new();
    let (comp, mut comp_rx) = mock_process(1, "comp");
    let (daemon, _daemon_rx) = mock_process(2, "controls");
    let (app, _app_rx) = mock_process(3, "app");
    router.add_process(comp);
    router.add_process(daemon);
    router.add_process(app);
    send_byo(&mut router, pid(1), "#observe view,text").await;
    send_byo(&mut router, pid(2), "#claim button").await;
    send_byo(&mut router, pid(3), "+button save label=A").await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 0 { +view b { +view _ { +text t content=A } } }",
    )
    .await;
    let _ = recv_byo_raw(&mut comp_rx);

    send_byo(&mut router, pid(3), "@button save label=B").await;
    send_byo(
        &mut router,
        pid(2),
        ".expand 1 { +view b { +view _ { +text t content=B } } }",
    )
    .await;
    let out = recv_byo_raw(&mut comp_rx);
    byo_assert_eq!(out, @text controls:t content=B);
    assert_no_message(&mut comp_rx);
}
