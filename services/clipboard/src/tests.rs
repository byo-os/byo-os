use std::cell::RefCell;
use std::rc::Rc;

use super::*;

#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Test(Keeper, Output);

impl Test {
    fn new() -> Self {
        let output = Output::default();
        Self(Keeper::new(output.clone(), "clipboard".into()), output)
    }
    /// Returns the answer.
    fn send(&mut self, payload: &str) -> String {
        self.0.on_byo(payload.as_bytes());
        String::from_utf8(self.1.0.take()).unwrap()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

const COPY: &str =
    "+clipboard app:c seat=s types=\"image/png,TEXT,text/plain,image/x-png,TARGETS\"";

#[test]
fn text_stays_if_the_owner_ends() {
    let mut t = Test::new();
    has(&t.send(COPY), "?paste 0 app:c type=text/plain");
    assert_eq!(t.send(".paste 0 text=hi"), "", "nobody needs ours yet");
    assert_eq!(t.send("-clipboard app:c"), "");
    let out = t.send("-process orchestrator:app");
    has(&out, "+clipboard kept1 types=text/plain seat=s");
    has(
        &t.send("?paste 7 clipboard:kept1 type=UTF8_STRING"),
        ".paste 7 type=text/plain text=hi",
    );
    has(
        &t.send("?paste 8 clipboard:kept1 type=image/png"),
        "error=no-such-type",
    );
    has(
        &t.send("+clipboard b:c seat=s types=image/png"),
        "-clipboard kept1",
    );
}

#[test]
fn what_was_cleared_stays_so() {
    let mut t = Test::new();
    t.send(COPY);
    t.send(".paste 0 text=hi");
    t.send("-clipboard app:c");
    assert_eq!(t.send("-process orchestrator:other"), "");
    std::thread::sleep(ENDING);
    assert_eq!(t.send("-process orchestrator:app"), "");
    assert_eq!(t.send(&format!("{COPY} secret")), "");
    assert_eq!(
        t.send("+clipboard app:p seat=s types=text/plain primary"),
        ""
    );
}

#[test]
fn everything_is_taken_from_who_leaves() {
    let mut t = Test::new();
    t.send(
        "+clipboard app:c seat=s types=text/uri-list {
           +clipboard-item app:a name=\"a b.glb\" types=\"model/stl,application/sla,image/png\" }",
    );
    let out = t.send("@clipboard app:c leaving");
    has(&out, "?paste 0 app:c type=text/uri-list");
    has(&out, "?paste 1 app:a type=model/stl");
    has(&out, "?paste 2 app:a type=image/png");
    assert_eq!(out.matches("?paste").count(), 3);
    assert_eq!(t.send("@clipboard app:c leaving"), "");
    t.send(".paste 0 text=\"file:///a\"");
    t.send(".paste 2 error=failed");
    // It can't be opened from here.
    has(
        &t.send(".paste 1 path=/nonexistent"),
        "?paste 3 app:a type=model/stl inline",
    );
    let out = t.send(".paste 3 data=AAEC");
    has(&out, "+clipboard kept4 types=text/uri-list seat=s {");
    has(
        &out,
        "+clipboard-item kept4-1 types=model/stl name=\"a b.glb\"",
    );
    assert_eq!(t.send("-clipboard app:c"), "");
    has(
        &t.send("?paste 0 clipboard:kept4-1 type=\"model/*\" inline"),
        "data=AAEC",
    );
    let out = t.send("?paste 0 clipboard:kept4-1 type=\"*/*\"");
    let path = out.split("path=").nth(1).unwrap();
    let path = path.trim_matches(['"', '\n', '\x1b', '\\']).to_owned();
    assert_eq!(memory::read(&path, 3).unwrap(), [0, 1, 2]);
}

/// It has at least what was there until then.
#[test]
fn who_leaves_doesnt_always_answer() {
    let mut t = Test::new();
    t.send(COPY);
    t.send(".paste 0 text=hi");
    has(&t.send("@clipboard app:c leaving"), "type=image/png");
    has(&t.send("-clipboard app:c"), "types=text/plain");
}
