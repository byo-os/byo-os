//! A source that is slow, asks questions and fails, as the views see it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::Input;
use super::tests::Test;
use crate::ops::Job;
use crate::transfer;
use byo::parser::parse;

/// With a source for archives, and one in the folder: a, b, a.zip, n2.txt, n10.txt
fn with_source(name: &str) -> Test {
    // SAFETY: all tests set it to the same.
    unsafe {
        let cache = std::env::temp_dir().join(format!("byo-files-cache-{}", std::process::id()));
        std::env::set_var("XDG_CACHE_HOME", cache);
    }
    let mut t = Test::new(name);
    std::fs::write(t.folder.join("a.zip"), "PK").unwrap();
    t.send(
        "+file-source s:main scheme=fake mounts=\"application/zip\" nested \
         makes=\"application/zip,application/x-compressed-tar\" \
         can=\"read write make move remove\"",
    );
    t
}

/// What a request says: its number, and one of its props
pub(super) struct Asked(String);

impl Asked {
    fn number(&self) -> &str {
        self.0.split(' ').nth(1).unwrap()
    }

    #[track_caller]
    pub(super) fn prop(&self, name: &str) -> String {
        let start = format!(" {name}=");
        let at = self.0.find(&start);
        let rest = &self.0[at.unwrap_or_else(|| panic!("no {name} in {}", self.0)) + start.len()..];
        match rest.strip_prefix('"') {
            Some(rest) => rest.split('"').next().unwrap().to_owned(),
            None => rest.split([' ', '\n', '\x1b']).next().unwrap().to_owned(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.prop(name).into()
    }
}

impl Test {
    /// Until the source is asked for something. That happens in threads.
    #[track_caller]
    pub(super) fn asked(&mut self, kind: &str) -> Asked {
        let end = Instant::now() + Duration::from_secs(10);
        let start = format!("?{kind} ");
        loop {
            while let Ok(input) = self.inputs.try_recv() {
                self.files.update(input);
            }
            (self.take)();
            // Others may have waited for something else meanwhile.
            let mut log = self.log.borrow_mut();
            // All of it, as others may still be writing it
            if let Some(at) = log.find(&start)
                && let Some(length) = log[at..].find('\x1b')
            {
                let asked = log[at..at + length].to_owned();
                log.replace_range(at..at + length, "");
                return Asked(asked);
            }
            assert!(Instant::now() < end, "no {start} in {log}");
            drop(log);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What comes from that may already be there now, or later, so it is for whoever waits for it.
    fn answer(&mut self, kind: &str, asked: &Asked, props: &str) {
        let answer = format!(".{kind} {} {props}", asked.number());
        self.files.update(Input::Commands(parse(&answer).unwrap()));
    }

    fn browse(&mut self) {
        self.send("!change 0 open-archives value=browse");
    }
}

#[test]
fn an_archive_like_a_folder() {
    let mut t = with_source("inside");
    t.browse();
    let out = t.open("file-browser", "editable multiple");
    assert!(!out.contains("v1-banner"), "{out}");
    let out = t.send("!open 0 files:v1-p1 index=2 seat=c:s");
    assert!(out.contains("!navigate 0 app:f path="), "{out}");
    assert!(out.contains("a.zip"), "{out}");

    // It comes in parts.
    let list = t.asked("list");
    let place = format!("fake:{}", t.path("a.zip"));
    assert_eq!(list.prop("place"), place);
    t.answer(
        "list",
        &list,
        "entries=\"d - - docs\\nf 3 0 x%20y.txt\" next=2",
    );
    let out = t.wait_for("x y.txt");
    assert!(out.contains("count=2") && out.contains("3 bytes"), "{out}");
    let list = t.asked("list");
    assert_eq!(list.prop("next"), "2");

    // The rest needs a password.
    t.answer(
        "list",
        &list,
        "error=login asks=password message=\"It is locked\"",
    );
    let out = t.wait_for("v1-say-password");
    assert!(
        out.contains("It is locked") && out.contains("purpose=password"),
        "{out}"
    );
    t.send("!input 0 files:v1-say-password value=wrong");
    let out = t.send("!press 0 files:v1-say-yes");
    assert!(out.contains("-app-window v1-say"), "{out}");
    let login = t.asked("login");
    assert_eq!(login.prop("password"), "wrong");
    t.answer("login", &login, "error=login");
    t.wait_for("Incorrect password");
    t.send("!change 0 files:v1-say-password value=right entered");
    let login = t.asked("login");
    assert_eq!(login.prop("password"), "right");
    t.answer("login", &login, "");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"f 1 0 z.txt\"");
    t.wait_for("count=3");

    // One sees where one is.
    let mount =
        format!("+file-mount s:m place=\"{place}\" note=\"ZIP archive\" can=read size=5000");
    let out = t.send(&mount);
    assert!(out.contains("ZIP archive · 5.0 KB · read-only"), "{out}");
    let out = t.send("!keydown 0 files:v1-root key=Delete");
    assert!(!out.contains("Delete “"), "nothing is selected: {out}");

    // When it changes, it is read again.
    t.send("@file-mount s:m version=1");
    t.send("@file-mount s:m version=2");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"f 1 0 z.txt\"");
    t.wait_for("count=1");

    let out = t.send("!keydown 1 files:v1-root key=Backspace");
    assert!(
        out.contains("!navigate 1 app:f") && out.contains("-view v1-banner"),
        "{out}"
    );
    assert!(out.contains(".shown s:main"), "{out}");
    let out = t.wait_for("count=5");
    assert!(out.contains("selected=2-2"), "where one was: {out}");
}

#[test]
fn extracting_next_to_it() {
    let mut t = with_source("extract");
    t.open("file-view", "editable");
    t.send("!open 0 files:v1-p1 index=2");
    let read = t.asked("read");
    let place = format!("fake:{}", t.path("a.zip"));
    assert_eq!(read.prop("places"), place);
    let to = read.path("to");
    assert_eq!(to.parent(), Some(&*t.folder));
    std::fs::create_dir(to.join("a.zip")).unwrap();
    for name in ["x", "y"] {
        std::fs::write(to.join("a.zip").join(name), name).unwrap();
    }
    t.answer("read", &read, "left-out=2");
    // There is a folder `a` already.
    let out = t.wait_for("!select");
    assert!(
        out.contains("a 2") && out.contains("2 items skipped"),
        "{out}"
    );
    assert_eq!(std::fs::read(t.folder.join("a 2/y")).unwrap(), b"y");
    assert!(!to.exists());

    // A single thing needs no folder around it.
    t.send("!open 1 files:v1-p1 index=3");
    let read = t.asked("read");
    let to = read.path("to");
    std::fs::create_dir(to.join("a.zip")).unwrap();
    std::fs::write(to.join("a.zip/one.txt"), "1").unwrap();
    t.answer("read", &read, "");
    t.wait_for("!select");
    assert!(t.folder.join("one.txt").exists());

    // Someone stops it.
    t.send("!open 2 files:v1-p1 index=3");
    let read = t.asked("read");
    t.send("!press 0 files:v1-say-stop");
    let cancel = t.asked_message(".cancel s:main");
    assert!(
        cancel.contains(&format!("work={}", read.number())),
        "{cancel}"
    );
    t.answer("read", &read, "error=cancelled");
    let to = read.path("to");
    let end = Instant::now() + Duration::from_secs(10);
    while to.exists() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Test {
    #[track_caller]
    fn asked_message(&mut self, part: &str) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        while !self.log.borrow().contains(part) {
            assert!(Instant::now() < end, "no {part}");
            std::thread::sleep(Duration::from_millis(5));
            (self.take)();
        }
        let log = self.log.borrow();
        log[log.find(part).unwrap()..].to_owned()
    }

    /// A view of an archive with these files
    fn inside(&mut self, entries: &str) -> String {
        let place = format!("fake:{}", self.path("a.zip"));
        self.send(&format!(
            "?expand 0 app:f kind=file-view editable multiple path=\"{place}\""
        ));
        let list = self.asked("list");
        self.answer("list", &list, &format!("entries=\"{entries}\""));
        self.wait_for("count=");
        place
    }
}

#[test]
fn changing_what_is_in_it() {
    let mut t = with_source("changing");
    let place = t.inside("f 3 0 x.txt\\nf 1 0 y.txt");
    t.send("!select 0 files:v1-p1 selected=0");

    // There is no trash, so one is asked.
    let out = t.send("!keydown 0 files:v1-root key=Delete");
    assert!(out.contains("Delete “x.txt”?"), "{out}");
    t.send("!press 0 files:v1-sure button=yes");
    let remove = t.asked("remove");
    assert_eq!(remove.prop("places"), format!("{place}/x.txt"));
    t.answer("remove", &remove, "error=denied");
    t.wait_for("You don’t have permission to do this");
    t.send("!press 1 files:v1-say-no");

    // Another name, which is taken
    t.send("!keydown 1 files:v1-root key=F2");
    t.send("!change 0 files:v1-p1-r0-e value=y.txt");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"f 3 0 x.txt\\nf 1 0 y.txt\"");
    let change = t.asked("move");
    assert_eq!(change.prop("names"), "y 2.txt");
    assert_eq!(change.prop("to"), place);
    t.answer("move", &change, "");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"f 3 0 y%202.txt\\nf 1 0 y.txt\"");
    t.wait_for("y 2.txt");

    // Files from this computer
    t.send("+clipboard x:a seat=c:s types=text/uri-list");
    t.send("!keydown 2 files:v1-root key=v mod-ctrl seat=c:s");
    let file = t.path("n2.txt");
    t.send(&format!(
        ".paste 0 type=text/uri-list text=\"file://{file}\""
    ));
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"\"");
    let write = t.asked("write");
    assert_eq!(
        (write.prop("paths"), write.prop("names")),
        (file, "n2.txt".to_owned())
    );
    t.answer("write", &write, "");
}

/// If something wasn't copied, a move must not delete it.
#[test]
fn moves_keep_what_was_left_out() {
    let mut t = with_source("left-out");
    let from = t.inside("d 0 0 project");
    let to = t.folder.clone();
    let job = Job::Move(vec![format!("{from}/project").into()], to.clone());
    let sources = t.files.sources.clone();
    let working = std::thread::spawn(move || transfer::run(&job, &sources, "v1", &mut |_| true));
    let read = t.asked("read");
    std::fs::create_dir(read.path("to").join("project")).unwrap();
    t.answer("read", &read, "left-out=1");
    let done = working.join().unwrap();
    assert_eq!(done.error, None);
    assert!(done.note.unwrap().contains("originals were kept"));
    assert!(to.join("project").is_dir());

    let file = to.join("project");
    let job = Job::Move(vec![file.clone()], from.into());
    let sources = t.files.sources.clone();
    let working = std::thread::spawn(move || transfer::run(&job, &sources, "v1", &mut |_| true));
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"\"");
    let write = t.asked("write");
    t.answer("write", &write, "left-out=1");
    let done = working.join().unwrap();
    assert!(done.note.unwrap().contains("originals were kept"));
    assert!(file.is_dir());
}

#[test]
fn copies_for_programs() {
    let mut t = with_source("copies");
    let place = t.inside("f 3 0 x.txt");
    t.send("!open 0 files:v1-p1 index=0");
    let read = t.asked("read");
    assert_eq!(read.prop("places"), format!("{place}/x.txt"));
    std::fs::write(read.path("to").join("x.txt"), "abc").unwrap();
    t.answer("read", &read, "");
    let out = t.wait_for("!open 0 app:f");
    assert!(out.contains("This is a copy"), "{out}");
    let copy = read.path("to").join("x.txt");
    assert!(out.contains(copy.to_str().unwrap()), "{out}");
    assert!(copy.metadata().unwrap().permissions().readonly());

    // The same for what is copied to somewhere else
    t.send("!select 0 files:v1-p1 selected=0");
    let out = t.send("!keydown 0 files:v1-root key=c mod-ctrl seat=c:s");
    let id = out.split("+clipboard ").nth(1).unwrap();
    let id = id.split(' ').next().unwrap();
    t.send(&format!("?paste 7 {id} type=text/uri-list"));
    let read = t.asked("read");
    std::fs::write(read.path("to").join("x.txt"), "abc").unwrap();
    t.answer("read", &read, "");
    let out = t.wait_for(".paste 7");
    assert!(out.contains("file:///") && !out.contains("fake:"), "{out}");
}

#[test]
fn making_archives() {
    let mut t = with_source("making");
    t.open("file-view", "editable multiple");
    t.send("!select 0 files:v1-p1 selected=3");
    let press = "!pointerdown 0 files:v1-root button=2 client-x=5 client-y=6 seat=c:s";
    let out = t.send(&format!("{press} target=files:v1-p1-r3-n"));
    assert!(
        out.contains("v1-do-compress ") && !out.contains("v1-do-extract"),
        "{out}"
    );
    t.send("!activate 0 files:v1-do-compress");
    let create = t.asked("create");
    assert_eq!(create.prop("paths"), t.path("n2.txt"));
    assert_eq!(create.prop("type"), "application/zip");
    std::fs::write(create.path("to"), "PK").unwrap();
    t.answer("create", &create, "");
    t.wait_for("!select");
    assert!(t.folder.join("n2.txt.zip").exists());
}

#[test]
fn choosing_where_to_extract() {
    let mut t = with_source("where");
    t.open("file-view", "editable multiple");
    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send("!activate 0 files:v1-do-extract-to");
    let id = out.split("+file-dialog ").nth(1).unwrap();
    let id = id.split(' ').next().unwrap().to_owned();
    let to = t.path("b");
    t.send(&format!(
        "?expand 1 files:{id} kind=file-dialog mode=folder folder=\"{to}\""
    ));
    t.wait_for("count=");
    let out = t.send("!press 0 files:v2-foot-accept");
    assert!(
        out.contains(&format!("-file-dialog {id}")) && !out.contains("!select"),
        "{out}"
    );
    let read = t.asked("read");
    assert_eq!(read.path("to").parent(), Some(Path::new(&to)));
    std::fs::write(read.path("to").join("a.zip"), "one file").unwrap();
    t.answer("read", &read, "");
}

#[test]
fn without_a_connection() {
    let mut t = with_source("offline");
    let place = format!("fake:{}", t.path("a.zip"));
    t.send(&format!("?expand 0 app:f kind=file-view path=\"{place}\""));
    let list = t.asked("list");
    t.answer("list", &list, "error=offline");
    t.wait_for("No connection");
    // Once it is back, the source says that everything is different.
    t.send("+file-source s:main scheme=fake can=read");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"f 3 0 x.txt\"");
    t.wait_for("x.txt");

    t.send("?expand 1 app:g kind=file-view path=\"other://host/x\"");
    t.wait_for("The service for this location isn’t running");
    // If the source ends, so does what waits for it.
    t.send(&format!(
        "?expand 2 app:h kind=file-view path=\"{place}/docs\""
    ));
    t.asked("list");
    t.send("-file-source s:main");
    t.wait_for("The service that provides these files quit");
}

#[test]
fn a_look_into_an_archive() {
    let mut t = with_source("look");
    t.open("file-view", "");
    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send("!keydown 0 files:v1-root key=\" \"");
    assert!(out.contains("+view v1-peek"), "{out}");
    let list = t.asked("list");
    t.answer("list", &list, "entries=\"d - - docs\\nf 3 0 x.txt\"");
    let out = t.wait_for("x.txt");
    assert!(out.contains("2 items"), "{out}");
    // Nothing is shown in place of the folder.
    assert!(!out.contains("!navigate"), "{out}");
}

#[test]
fn dialogs_have_no_archives() {
    let mut t = with_source("dialog");
    t.browse();
    let folder = t.folder.display().to_string();
    t.send(&format!(
        "?expand 0 app:d kind=file-dialog folder=\"{folder}\""
    ));
    t.wait_for("count=5");
    let out = t.send("!open 0 files:v1-p1 index=2");
    assert!(
        out.contains("!select 0 app:d paths=") && out.contains("a.zip"),
        "{out}"
    );
}
