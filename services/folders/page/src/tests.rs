use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use byo::parser::parse;

use super::*;
use byo_kit::page::{Page, Parts};

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Test {
    page: SharedFolders,
    written: Written,
}

const OBJECTS: &str = "+folders folders:folders
    +linked-device devices:me name=Laptop own this +linked-device devices:office name=Office own
    +linked-device devices:anas name=\"Ana’s Phone\" person=ana
    +linked-person devices:ana name=Ana state=accepted +linked-person devices:tom name=Tom state=asks
    +linked-group devices:fam name=Family kind=family shared state=member
    +linked-group devices:club name=Club kind=team shared state=invited
    +shared-folder folders:f-1 kind=mine name=Photos path=\"/home/me/Photos\" with=\"group:fam=change\\ngroup:fam/child=view\"
      state=current text=\"Up to date\" conflicts=1
    +shared-folder folders:a-1 kind=afar name=Trip place=shared://anas/Trip device=anas may=add keepable state=shared
    +shared-folder evil:f-9 kind=mine name=Evil path=\"/etc\" with=\"own=change\"
    +web-link transfer:link-1 name=“Plan.pdf” kind=send state=ready";

impl Test {
    fn new() -> Self {
        let written = Written::default();
        let mut test = Self {
            page: SharedFolders::new(SharedOut::new(written.clone()), "w"),
            written,
        };
        test.hear(OBJECTS);
        test
    }

    fn hear(&mut self, commands: &str) -> String {
        self.written.0.lock().unwrap().clear();
        for command in parse(commands).unwrap() {
            self.page.hear(&command);
        }
        String::from_utf8(self.written.0.lock().unwrap().clone()).unwrap()
    }

    fn drawn(&self) -> String {
        let mut page = Page::new(());
        Parts::default().update("all", self.page.parts(), &mut page);
        String::from_utf8(page.commands).unwrap()
    }
}

/// The number of the last request
fn seq(test: &Test) -> u64 {
    test.page.next
}

#[test]
fn all_folders() {
    let mut test = Test::new();
    let out = test.drawn();
    for part in [
        "Photos",
        "With Family and Family (children)",
        "Up to date",
        "1 conflict",
        "Trip",
        "Ana’s Phone",
        "Plan.pdf",
        "fp-copy-link-1",
        "Ask for Files…",
    ] {
        assert!(out.contains(part), "{part} in {out}");
    }
    assert!(!out.contains("Evil") && !out.contains("LocalSend"), "{out}");
    test.hear("!change 1 fp-localsend value=false");
    assert!(test.drawn().contains("Receive from LocalSend"));
    let out = test.hear("!change 2 fp-local checked=true");
    assert!(out.contains(".set fp-localsend value=true"), "{out}");
    test.hear("-folders folders:folders");
    assert!(test.drawn().contains("isn’t running"));
}

#[test]
fn who_has_it() {
    let mut test = Test::new();
    test.hear("!press 1 fp-more-f-1");
    let out = test.drawn();
    // Neither those who haven't agreed yet, nor this device, nor who has it already
    for part in ["own=Your devices", "person:ana=Ana", "device:office=Office"] {
        assert!(out.contains(part), "{part} in {out}");
    }
    for part in ["Tom", "Club", "Laptop", "group:fam="] {
        assert!(!out.contains(part), "{part} in {out}");
    }
    let out =
        test.hear("!change 2 fp-to value=person:ana !change 3 fp-may value=change !press 4 fp-add");
    assert!(
        out.contains("path=\"/home/me/Photos\" to=person:ana may=change"),
        "{out}"
    );
    let out = test.hear("!change 5 fp-may-1 value=add");
    assert!(out.contains("to=group:fam/child may=add"), "{out}");
    let out = test.hear("!press 6 fp-off-1");
    assert!(
        out.contains("?unshare ") && out.contains("folder=folders:f-1 to=group:fam/child"),
        "{out}"
    );
    // Nobody is left after the last one, so that is a question.
    test.hear("@shared-folder folders:f-1 with=\"own=view\"");
    let out = test.hear("!press 7 fp-off-0");
    assert!(
        out.contains("+alert fp-ask") && !out.contains("?unshare"),
        "{out}"
    );
    let out = test.hear("!press 8 fp-ask button=cancel");
    assert!(
        out.contains("-alert fp-ask") && !out.contains("?unshare"),
        "{out}"
    );
    let out = test.hear("!press 9 fp-end !press 10 fp-ask button=yes");
    assert!(out.contains("?unshare ") && !out.contains("to="), "{out}");
    // Once it is gone, all others are there again.
    test.hear("-shared-folder folders:f-1");
    assert_eq!(test.page.place, Place::All);
    for wrong in [
        "fp-off-0",
        "fp-off-99999999999999999999",
        "fp-end",
        "fp-more-x",
        "fp-open-x",
        "fp-",
    ] {
        assert!(
            !test.hear(&format!("!press 11 {wrong}")).contains('?'),
            "{wrong}"
        );
    }
}

#[test]
fn a_new_one() {
    let mut test = Test::new();
    let out = test.hear("!press 1 fp-new");
    assert!(out.contains("+file-dialog fp-dialog mode=folder"), "{out}");
    let out = test.hear("!select 2 fp-dialog paths=\"/home/me/Music\"");
    assert!(
        out.contains("-file-dialog fp-dialog") && !out.contains("?share"),
        "{out}"
    );
    assert!(test.drawn().contains("Not shared yet"));
    let out = test.hear("!press 3 fp-add");
    assert!(
        out.contains("path=\"/home/me/Music\" to=own may=change"),
        "{out}"
    );
    let n = seq(&test);
    let out = test.hear(&format!(
        ".share {n} error=failed text=\"This is a system folder.\""
    ));
    assert!(
        out.contains("+alert fp-ask") && out.contains("This is a system folder."),
        "{out}"
    );
    test.hear("!press 4 fp-ask button=ok !press 5 fp-add");
    let n = seq(&test);
    test.hear("+shared-folder folders:f-2 kind=mine name=Music path=\"/home/me/Music\" with=\"own=view\" state=shared");
    test.hear(&format!(".share {n} folder=folders:f-2"));
    assert_eq!(test.page.place, Place::Folder("f-2".into()));
}

#[test]
fn files_of_one() {
    let mut test = Test::new();
    test.hear("!press 1 fp-more-f-1");
    let out = test.hear("!press 2 fp-conflicts");
    assert!(out.contains("?conflicts "), "{out}");
    let n = seq(&test);
    test.hear(&format!(
        ".conflicts {n} paths=\"/home/me/Photos/In/a.jpg\\nb\""
    ));
    let out = test.drawn();
    assert!(out.contains("a.jpg") && !out.contains("fp-file-1"), "{out}");
    let out = test.hear("!press 3 fp-file-0");
    assert!(
        out.contains("apps:opener") && out.contains("paths=\"/home/me/Photos/In\""),
        "{out}"
    );
    let out = test.hear("!press 4 fp-store");
    assert!(
        out.contains("?store ") && out.contains("device=anas"),
        "{out}"
    );
}

#[test]
fn only_its_own() {
    let mut test = Test::new();
    test.page.has_changed();
    for others in [
        "!press 1 go-add",
        ".share 5 folder=x",
        "?paste 1 clip",
        "+shared-folder folders:f-1",
    ] {
        let command = parse(others).unwrap().remove(0);
        assert!(!test.page.hear(&command), "{others}");
    }
    assert!(
        test.page
            .hear(&parse("!press 1 fp-back").unwrap().remove(0))
    );
}
