use byo_orchestrator::router::{Router, RouterMsg};

use crate::{assert_no_message, mock_process, pid, recv_byo_raw, send_byo};

/// What a daemon saves is only for its successor, and only if it is still about
/// something.
#[tokio::test]
async fn successors_get_what_was_saved() {
    let mut router = Router::new();
    let (compositor, mut compositor_rx) = mock_process(1, "compositor");
    let (app, _app_rx) = mock_process(2, "app");
    let (daemon, _daemon_rx) = mock_process(3, "text");
    for process in [compositor, app, daemon] {
        router.add_process(process);
    }
    send_byo(&mut router, pid(1), "#observe state,view").await;
    send_byo(&mut router, pid(2), "+view a +view b").await;
    recv_byo_raw(&mut compositor_rx);

    let saved = "+state one for=app:a text=x { +view lost } +state two for=app:b
        +state three n=1 flag +state four @state three n=2 ~flag -state four";
    send_byo(&mut router, pid(3), saved).await;
    send_byo(&mut router, pid(2), "-view b").await;
    assert_eq!(recv_byo_raw(&mut compositor_rx).trim(), "-view app:b");
    let process = pid(3);
    router.handle(RouterMsg::Disconnected { process }).await;
    assert_no_message(&mut compositor_rx);

    let (daemon, mut daemon_rx) = mock_process(4, "text");
    router.add_process(daemon);
    let restored = recv_byo_raw(&mut daemon_rx);
    let lines: Vec<&str> = restored.trim().lines().collect();
    assert_eq!(lines, ["+state one for=app:a text=x", "+state three n=2"]);

    // Someone else doesn't.
    let (other, mut other_rx) = mock_process(5, "other");
    router.add_process(other);
    assert_no_message(&mut other_rx);

    let process = pid(4);
    router.handle(RouterMsg::Disconnected { process }).await;
    router.forget_saved("text");
    let (daemon, mut daemon_rx) = mock_process(6, "text");
    router.add_process(daemon);
    assert_no_message(&mut daemon_rx);
}
