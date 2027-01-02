//! Texts of `t` objects, and props that refer to them. See `services/localization/LOCALIZATION.md`.

use crate::{cmds_to_bytes, mock_process, pid, send_byo};
use byo_orchestrator::channel::TrackedUnboundedReceiver;
use byo_orchestrator::process::WriteMsg;
use byo_orchestrator::router::Router;

const COMP: u32 = 1;
const TEXTS: u32 = 2;
const CTL: u32 = 3;
const APP: u32 = 4;

/// All that has come in, as text
fn drain(rx: &mut TrackedUnboundedReceiver<WriteMsg>) -> String {
    let mut all = String::new();
    while let Ok(msg) = rx.try_recv() {
        if let WriteMsg::Byo(commands) = msg {
            all += &String::from_utf8(cmds_to_bytes(&commands)).unwrap();
        }
    }
    all
}

struct Test {
    router: Router,
    comp: TrackedUnboundedReceiver<WriteMsg>,
    texts: TrackedUnboundedReceiver<WriteMsg>,
    ctl: TrackedUnboundedReceiver<WriteMsg>,
}

async fn setup(has_texts: bool) -> Test {
    let mut router = Router::new();
    let (process, comp) = mock_process(COMP, "compositor");
    router.add_process(process);
    let (process, texts) = mock_process(TEXTS, "loc");
    router.add_process(process);
    let (process, ctl) = mock_process(CTL, "controls");
    router.add_process(process);
    let (process, rx) = mock_process(APP, "app");
    router.add_process(process);
    std::mem::forget(rx);
    send_byo(&mut router, pid(COMP), "#observe view,text").await;
    if has_texts {
        send_byo(&mut router, pid(TEXTS), "#claim t").await;
    }
    send_byo(&mut router, pid(CTL), "#claim button").await;
    Test {
        router,
        comp,
        texts,
        ctl,
    }
}

impl Test {
    async fn send(&mut self, from: u32, text: &str) {
        send_byo(&mut self.router, pid(from), text).await;
    }

    async fn translate(&mut self, seq: u32, id: &str, text: &str) {
        let answer = format!(".expand {seq} {{ +text {id} content=\"{text}\" }}");
        self.send(TEXTS, &answer).await;
    }
}

#[tokio::test]
async fn everything_comes_at_once() {
    let mut t = setup(true).await;
    t.send(
        APP,
        "+t a message=Save +view v { +button b label=$t(a) +text s content=$t(a) }",
    )
    .await;
    assert!(drain(&mut t.texts).contains("?expand 0 app:a kind=t message=Save"));
    // It isn't asked before the text is known, and nobody sees anything yet.
    assert_eq!(drain(&mut t.ctl), "");
    t.translate(0, "a-t", "Salvar").await;
    assert_eq!(drain(&mut t.comp), "");
    let asked = drain(&mut t.ctl);
    assert!(
        asked.contains("?expand 0 app:b kind=button label=Salvar"),
        "{asked}"
    );
    t.send(CTL, ".expand 0 { +view b { +text l content=Salvar } }")
        .await;
    let seen = drain(&mut t.comp);
    assert!(seen.contains("+text app:s content=Salvar"), "{seen}");
    assert!(seen.contains("+text controls:l content=Salvar"), "{seen}");
    // What is at the top level is only for others.
    assert!(!seen.contains("loc:") && !seen.contains("$t"), "{seen}");
}

#[tokio::test]
async fn changes_reach_everyone() {
    let mut t = setup(true).await;
    t.send(
        APP,
        "+t a message=Save +view v { +button b label=$t(a) +text s content=$t(a) }",
    )
    .await;
    t.translate(0, "a-t", "Salvar").await;
    t.send(CTL, ".expand 0 { +view b }").await;
    drain(&mut t.comp);
    drain(&mut t.ctl);

    // Another language
    t.send(TEXTS, "@text a-t content=Speichern").await;
    let asked = drain(&mut t.ctl);
    assert!(
        asked.contains("?expand 1 app:b kind=button label=Speichern"),
        "{asked}"
    );
    assert_eq!(drain(&mut t.comp), "");
    t.send(CTL, ".expand 1 { +view b class=p-1 }").await;
    let seen = drain(&mut t.comp);
    assert!(seen.contains("@text app:s content=Speichern"), "{seen}");
    assert!(seen.contains("@view controls:b"), "{seen}");

    // The app changes it, but the text stays the same, so nobody has to do anything.
    t.send(APP, "@t a comment=x").await;
    t.translate(1, "a-t", "Speichern").await;
    assert_eq!(drain(&mut t.ctl), "");

    // Whoever comes later gets the same.
    t.send(COMP, "#unobserve view,text #observe view,text")
        .await;
    let seen = drain(&mut t.comp);
    assert!(seen.contains("+text app:s content=Speichern"), "{seen}");

    t.send(APP, "-t a").await;
    t.send(CTL, ".expand 2 { +view b }").await;
    assert!(drain(&mut t.comp).contains("@text app:s content=\"\""));
}

/// Before the daemon is there, and if it doesn't come
#[tokio::test]
async fn the_source_is_shown_meanwhile() {
    let mut t = setup(false).await;
    t.send(
        APP,
        "+t a message=\"Hi {who}\" arg-who=Ana +button b label=$t(a) +text s content=$t(a)",
    )
    .await;
    assert!(drain(&mut t.ctl).contains("?expand 0 app:b kind=button label=\"Hi Ana\""));
    t.send(CTL, ".expand 0 { +view b }").await;
    assert!(drain(&mut t.comp).contains("+text app:s content=\"Hi Ana\""));
    t.send(TEXTS, "#claim t").await;
    t.translate(0, "a-t", "Oi Ana").await;
    assert!(drain(&mut t.ctl).contains("?expand 1 app:b kind=button label=\"Oi Ana\""));
}

#[tokio::test]
async fn in_a_view_it_is_drawn() {
    let mut t = setup(true).await;
    t.send(APP, "+view v { +t a message=Save class=text-sm }")
        .await;
    t.translate(0, "a-t", "Salvar").await;
    let seen = drain(&mut t.comp);
    assert!(seen.contains("+text loc:a-t content=Salvar"), "{seen}");
}

/// What is checked as it is written can't be something else in the end, and nobody can read texts of others.
#[tokio::test]
async fn references_are_only_for_text() {
    let mut t = setup(true).await;
    t.send(APP, "+t a message=x").await;
    t.translate(0, "a-t", "$view(other:secret)").await;
    t.send(
        APP,
        "+view v background-image=$t(a) class=$t(a) +text s content=$t(loc:a) +text l content=\"$t(a)\"",
    )
    .await;
    let seen = drain(&mut t.comp);
    assert!(!seen.contains("secret"), "{seen}");
    assert!(seen.contains("+text app:s content=\"\""), "{seen}");
    assert!(seen.contains("+text app:l content=\"$t(a)\""), "{seen}");
}

#[tokio::test]
async fn events_have_texts() {
    let mut t = setup(true).await;
    t.send(APP, "+t a message=x").await;
    t.translate(0, "a-t", "Salvar").await;
    t.send(CTL, "+view mine").await;
    t.send(APP, "!org.x.say 0 controls:mine text=$t(a)").await;
    let seen = drain(&mut t.ctl);
    assert!(seen.contains("text=Salvar"), "{seen}");
}

/// A program can ask its own catalog for a text, without a `t`. Nobody else can, as the daemon doesn't know who asks.
#[tokio::test]
async fn a_catalog_can_be_asked() {
    use byo_orchestrator::firewall::{Firewall, Profiles};

    let mut t = setup(true).await;
    t.send(TEXTS, "#claim catalog #handle catalog?text").await;
    let (notes, other) = (10, 11);
    let mut heard = Vec::new();
    for (process, name) in [(notes, "notes"), (other, "other")] {
        let (mut process, rx) = mock_process(process, name);
        let rules = Firewall::built_in();
        process.access = rules.access(name, &[], &Profiles::None).unwrap();
        t.router.add_process(process);
        heard.push(rx);
    }

    // It waits until the catalog was read.
    let ask = "+catalog main ?text 3 main message=Save language=ja";
    t.send(notes, ask).await;
    let first = drain(&mut t.texts);
    assert!(first.contains("?expand 0 notes:main"), "{first}");
    t.send(TEXTS, ".expand 0 {}").await;
    let all = first + &drain(&mut t.texts);
    let asked = "?text 0 notes:main message=Save language=ja";
    assert!(all.contains(asked), "{all}");
    t.send(TEXTS, ".text 0 text=保存 language=ja").await;
    let answer = drain(&mut heard[0]);
    assert!(answer.contains(".text 3 text=保存 language=ja"), "{answer}");

    t.send(other, "?text 0 notes:main message=Save").await;
    assert!(!drain(&mut t.texts).contains("?text"));
    let answer = drain(&mut heard[1]);
    assert!(answer.contains(".text 0 error="), "{answer}");
}
