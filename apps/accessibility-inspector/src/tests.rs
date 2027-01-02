use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    app: Inspector,
    take: Box<dyn Fn() -> String>,
}

const WINDOWS: &str =
    r#"[{"id":"app-notes:w","title":"Notes","app":"Notes"},{"id":"app-x:w","title":"","app":"X"}]"#;
const NODES: &str = r#"[
    {"id":"a:list","depth":0,"role":"list","kind":"list","name":"Folders","said":"Folders, list","problems":[]},
    {"id":"a:one","depth":1,"role":"button","kind":"button","name":"Save","said":"Save, button","from":"text","problems":[],"props":["role=button"]},
    {"id":"a:two","depth":1,"role":"button","kind":"button","name":"","said":"button","problems":["no-name","from-the-future"]},
    {"id":"v#7","depth":0,"role":"heading","kind":"heading 4","name":"News","said":"News, heading","problems":["skipped-level"]}]"#;

fn start() -> Test {
    let (out, take) = test_out();
    let mut app = Inspector::new(out);
    app.open();
    let mut test = Test {
        app,
        take: Box::new(take),
    };
    let out = test.send("!resize 0 body width=1000 height=600");
    has(&out, "+accessibility-inspector look");
    test.send(&format!("!outline 0 look window='' windows='{WINDOWS}'"));
    test
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.app.update(command);
        }
        (self.take)()
    }

    fn nodes(&mut self) -> String {
        self.send(&format!(
            "!outline 1 look window=app-notes:w windows='{WINDOWS}' nodes='{NODES}'"
        ))
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn windows_and_what_is_in_them() {
    let mut t = start();
    // The one in front
    assert_eq!(t.app.window, "app-notes:w");
    let out = t.nodes();
    has(&out, "+list-view nodes");
    has(&out, "2 problems");
    has(&out, "aria-label=\"No name\"");
    let out = t.send("!select 0 nodes selected=1 seat=c:s");
    has(&out, "window=app-notes:w shown=a:one");
    has(&out, "+text said-text content=\"Save, button\"");
    let out = t.send("!select 0 windows selected=1 seat=c:s");
    has(&out, "+accessibility-inspector look window=app-x:w");
    has(&out, "Loading…");
    // An answer about another one that comes too late
    t.nodes();
    assert!(t.app.nodes.is_empty());
}

#[test]
fn problems_are_found() {
    let mut t = start();
    t.nodes();
    let out = t.send("!activate 0 menu-next seat=c:s");
    has(&out, "shown=a:two");
    has(&out, "People only hear what kind of control it is.");
    t.send("!activate 1 menu-next seat=c:s");
    assert_eq!(t.app.chosen, "v#7");
    t.send("!activate 2 menu-previous seat=c:s");
    assert_eq!(t.app.chosen, "a:two");
    t.send("!change 0 filter value=problems");
    assert_eq!((t.app.shown().len(), t.app.row()), (2, Some(0)));
    t.send("!change 1 filter value=controls");
    assert_eq!(t.app.shown().len(), 2);
    let out = t.send("!activate 3 menu-report seat=c:s");
    has(&out, "+clipboard");
    let report = t.app.report().unwrap();
    assert!(
        report.contains("- `a:two`: button\n  - No name. "),
        "{report}"
    );
    assert!(!report.contains("future") && !report.contains("a:one"));
}

#[test]
fn something_is_chosen_on_the_screen() {
    let mut t = start();
    t.nodes();
    let out = t.send("!press 0 do-pick seat=c:s");
    has(&out, "picking");
    t.send("!pick 0 look window=app-notes:w id=a:one");
    assert!(t.app.chosen.is_empty() && t.app.is_picking);
    let out = t.send("!pick 1 look window=app-notes:w id=v final");
    assert_eq!(t.app.chosen, "v#7");
    has(
        &out,
        "+accessibility-inspector look window=app-notes:w shown=\"v#7\"",
    );
    has(&out, ".activate w");
    // In another window, whose contents come later
    t.send("!press 1 do-pick seat=c:s");
    t.send("!pick 2 look window=app-x:w id=b:ok final");
    assert_eq!((&*t.app.window, &*t.app.chosen), ("app-x:w", "b:ok"));
    // Escape
    t.send("!press 2 do-pick seat=c:s");
    t.send("!pick 3 look final");
    assert!(!t.app.is_picking && t.app.chosen == "b:ok");
}

#[test]
fn nobody_answers() {
    let (out, take) = test_out();
    let mut app = Inspector::new(out);
    app.open();
    has(&take(), "Loading…");
    app.is_alone = true;
    app.draw();
    has(&take(), "The accessibility service isn’t running.");
    assert!(!app.update(parse("!close 0 w").unwrap().remove(0)));
}
