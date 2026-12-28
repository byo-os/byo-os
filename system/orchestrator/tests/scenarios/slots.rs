//! Where app content ends up in expansions, and where changes to them go.

use byo::byo_assert_eq;

use crate::{assert_no_message, mock_process, pid, recv_byo_raw, send_byo};
use byo_orchestrator::channel::TrackedUnboundedReceiver;
use byo_orchestrator::process::WriteMsg;
use byo_orchestrator::router::Router;

type Rx = TrackedUnboundedReceiver<WriteMsg>;

struct Env {
    router: Router,
    comp: Rx,
    ctl: Rx,
    _app: Rx,
    seq: u64,
}

impl Env {
    async fn new() -> Self {
        let mut router = Router::new();
        let (process, comp) = mock_process(1, "comp");
        router.add_process(process);
        let (process, ctl) = mock_process(2, "ctl");
        router.add_process(process);
        let (process, app) = mock_process(3, "app");
        router.add_process(process);
        send_byo(&mut router, pid(1), "#observe view,text").await;
        send_byo(&mut router, pid(2), "#claim button,dialog,scroll").await;
        Env {
            router,
            comp,
            ctl,
            _app: app,
            seq: 0,
        }
    }

    async fn app(&mut self, payload: &str) {
        send_byo(&mut self.router, pid(3), payload).await;
    }

    /// Answer the next `?expand`, which must be for `id`.
    async fn expand(&mut self, id: &str, body: &str) {
        let request = recv_byo_raw(&mut self.ctl);
        let expected = format!("\n?expand {} {id} ", self.seq);
        assert!(
            request.starts_with(&expected),
            "expected {expected}, got {request}"
        );
        send_byo(
            &mut self.router,
            pid(2),
            &format!(".expand {} {{ {body} }}", self.seq),
        )
        .await;
        self.seq += 1;
    }

    fn out(&mut self) -> String {
        recv_byo_raw(&mut self.comp)
    }
}

const DIALOG: &str = "+view r { ::header { +text fallback } +view body { ::_ {} } }";

#[tokio::test]
async fn content_replaces_fallback_and_back() {
    let mut e = Env::new().await;
    e.app("+dialog d { +text a ::header { +text h } }").await;
    e.expand("app:d", DIALOG).await;
    let out = e.out();
    byo_assert_eq!(out, +view ctl:r { +text app:h +view ctl:body { +text app:a } });
    // Clearing a slot brings back the fallback. The daemon isn't involved.
    e.app("@dialog d { ::header {} }").await;
    let out = e.out();
    byo_assert_eq!(out,
        @view ctl:r { +text ctl:fallback @view ctl:body }
        -text app:h
    );
    e.app("@dialog d { ::header { +text h2 } }").await;
    let out = e.out();
    byo_assert_eq!(out,
        @view ctl:r { +text app:h2 @view ctl:body }
        -text ctl:fallback
    );
    e.app("@dialog d { ::_ {} }").await;
    let out = e.out();
    byo_assert_eq!(out, -text app:a);
    assert_no_message(&mut e.ctl);
}

#[tokio::test]
async fn new_content_goes_into_the_slot() {
    let mut e = Env::new().await;
    e.app("+dialog d { +text a }").await;
    e.expand("app:d", DIALOG).await;
    e.out();
    e.app("@dialog d { +text b }").await;
    let out = e.out();
    byo_assert_eq!(out, @view ctl:body { +text app:b });
    e.app("@dialog d { ::_ { +text c @text a } }").await;
    let out = e.out();
    byo_assert_eq!(out, @view ctl:body { +text app:c @text app:a });
}

#[tokio::test]
async fn re_expansion_updates_in_place() {
    let mut e = Env::new().await;
    e.app("+view v { +view before +button b +view after }")
        .await;
    e.expand("app:b", "+view r { +text l }").await;
    e.out();
    e.app("@button b icon").await;
    e.expand("app:b", "+view r { +view icon +text l } +view second")
        .await;
    let out = e.out();
    byo_assert_eq!(out,
        @view app:v { @view ctl:r +view ctl:second }
        @view ctl:r { +view ctl:icon @text ctl:l }
    );
    e.app("@button b ~icon").await;
    e.expand("app:b", "+view r { +text l content=x }").await;
    let out = e.out();
    byo_assert_eq!(out,
        @text ctl:l content=x
        -view ctl:second
        -view ctl:icon
    );
}

/// Content that moves with its slot is moved, not made anew.
#[tokio::test]
async fn content_moves_with_its_slot() {
    let mut e = Env::new().await;
    e.app("+dialog d { +view content { +text t } }").await;
    e.expand("app:d", "+view r { ::_ {} +view box }").await;
    e.out();
    e.app("@dialog d boxed").await;
    e.expand("app:d", "+view r { +view box { ::_ {} } }").await;
    let out = e.out();
    byo_assert_eq!(out, @view ctl:box { +view app:content });
}

#[tokio::test]
async fn nested_controls_are_updated() {
    let mut e = Env::new().await;
    e.app("+dialog d ok=1").await;
    let body = |ok| format!("+view r {{ ::_ {{}} +button ok label={ok} +button cancel }}");
    e.expand("app:d", &body(1)).await;
    e.expand("ctl:ok", "+text ok-l content=1").await;
    e.expand("ctl:cancel", "+text cancel-l").await;
    e.out();
    e.app("@dialog d ok=2").await;
    e.expand("app:d", &body(2)).await;
    // Only the button that changed is expanded again.
    e.expand("ctl:ok", "+text ok-l content=2").await;
    assert_no_message(&mut e.ctl);
    let out = e.out();
    byo_assert_eq!(out, @text ctl:ok-l content=2);
}

/// A control that passes its content on to another one.
#[tokio::test]
async fn slot_in_nested_control() {
    let mut e = Env::new().await;
    e.app("+scroll s { +text a }").await;
    e.expand("app:s", "+dialog d { ::_ { ::_ {} } ::header { +text h } }")
        .await;
    e.expand("ctl:d", DIALOG).await;
    let out = e.out();
    byo_assert_eq!(out, +view ctl:r { +text ctl:h +view ctl:body { +text app:a } });
    e.app("@scroll s { +text b }").await;
    let out = e.out();
    byo_assert_eq!(out, @view ctl:body { +text app:b });
}

#[tokio::test]
async fn upsert_keeps_the_place() {
    let mut e = Env::new().await;
    e.app("+view v { +view a +button b +view c }").await;
    e.expand("app:b", "+view r").await;
    e.out();
    e.app("+view a class=x").await;
    let out = e.out();
    byo_assert_eq!(out, +view app:a class=x);
    e.app("+button b label=x").await;
    e.expand("app:b", "+view r class=y").await;
    let out = e.out();
    byo_assert_eq!(out, @view ctl:r class=y);
    // Changing the type replaces the object where it was.
    e.app("+text a").await;
    let out = e.out();
    byo_assert_eq!(out, -view app:a @view app:v { +text app:a @view ctl:r });
}

/// The same for what a daemon draws
#[tokio::test]
async fn other_types_stay_in_their_expansion() {
    let mut e = Env::new().await;
    e.app("+view v { +button b +view c }").await;
    e.expand("app:b", "+view r").await;
    e.out();
    send_byo(&mut e.router, pid(2), "+text r").await;
    let out = e.out();
    byo_assert_eq!(out, -view ctl:r @view app:v { +text ctl:r @view app:c });
    e.app("+button b label=x").await;
    e.expand("app:b", "+view other").await;
    let out = e.out();
    assert!(out.contains("-text ctl:r"), "{out}");
}

#[tokio::test]
async fn blocks_insert_and_reorder() {
    let mut e = Env::new().await;
    e.app("+view v { +view a +view b }").await;
    e.out();
    e.app("@view v { @view a +view x }").await;
    let out = e.out();
    byo_assert_eq!(out, @view app:v { @view app:a +view app:x });
    e.app("@view v { @view b @view a }").await;
    let out = e.out();
    byo_assert_eq!(out, @view app:v { @view app:b @view app:x @view app:a });
}

/// An app may set a prop to the value it already has, because the compositor may
/// have changed it since, for example by scrolling.
#[tokio::test]
async fn explicit_props_are_always_sent() {
    let mut e = Env::new().await;
    e.app("+view v y=0").await;
    e.out();
    e.app("@view v y=0").await;
    let out = e.out();
    byo_assert_eq!(out, @view app:v y=0);
}

#[tokio::test]
async fn daemons_hear_about_destroyed_controls() {
    let mut e = Env::new().await;
    e.app("+view v { +dialog d { +button b } }").await;
    e.expand("app:d", "+view dr { ::_ {} }").await;
    e.expand("app:b", "+view br").await;
    e.out();
    e.app("-view v").await;
    let out = e.out();
    byo_assert_eq!(out, -view app:v);
    let notice = recv_byo_raw(&mut e.ctl);
    for id in [
        "-dialog app:d",
        "-button app:b",
        "-view ctl:dr",
        "-view ctl:br",
    ] {
        assert!(notice.contains(id), "{id} not in {notice}");
    }
}

/// The app is done with the control before the daemon has answered.
#[tokio::test]
async fn control_destroyed_while_expanding() {
    let mut e = Env::new().await;
    e.app("+button b -button b").await;
    assert_no_message(&mut e.ctl);
    send_byo(&mut e.router, pid(2), "#unclaim button").await;
    e.app("+button b").await;
    send_byo(&mut e.router, pid(2), "#claim button").await;
    e.app("-button b").await;
    e.expand("app:b", "+view r").await;
    assert_no_message(&mut e.comp);
    let out = recv_byo_raw(&mut e.ctl);
    byo_assert_eq!(out, -button app:b);
}

/// Only the answer to the latest request counts.
#[tokio::test]
async fn outdated_expansion_is_ignored() {
    let mut e = Env::new().await;
    send_byo(&mut e.router, pid(2), "#unclaim button").await;
    e.app("+button b label=1 +button c").await;
    send_byo(&mut e.router, pid(2), "#claim button").await;
    e.app("@button b label=2").await;
    e.expand("app:b", "+text l content=1").await;
    let c = recv_byo_raw(&mut e.ctl);
    assert!(c.contains("app:c"));
    let b = recv_byo_raw(&mut e.ctl);
    byo_assert_eq!(b, ?expand 2 app:b kind=button label=2);
    send_byo(&mut e.router, pid(2), ".expand 2 { +text l content=2 }").await;
    let out = e.out();
    byo_assert_eq!(out, +text ctl:l content=2);
    send_byo(&mut e.router, pid(2), ".expand 1 { +view cr }").await;
    let out = e.out();
    byo_assert_eq!(out, +view ctl:cr);
}
