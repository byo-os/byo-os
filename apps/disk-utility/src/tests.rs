use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::model::GIB;
use crate::model::tests::disk;
use crate::plan::Change;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    wished: Receiver<Wish>,
}

fn can() -> Abilities {
    let formats = ["ext4", "exfat"];
    Abilities {
        formats: formats.into_iter().filter_map(model::format_of).collect(),
        is_live: false,
    }
}

/// The disk of the system, and a stick with two volumes, one of which is mounted
fn disks() -> Vec<Disk> {
    let mut system = disk();
    (system.id, system.device) = ("a".into(), "/dev/a".into());
    system.name = "Built In".into();
    system.place = Place::Internal;
    system.is_system = true;
    system.volumes.remove(0);
    (system.volumes[0].id, system.volumes[0].uuid) = ("a1".into(), "part-a1".into());
    system.volumes[0].is_system = true;
    system.volumes[0].mounts.push("/".into());
    let mut stick = disk();
    stick.volumes[1].mounts.push("/media/one".into());
    stick.volumes[1].used = Some(5 * GIB);
    vec![system, stick]
}

#[test]
fn in_a_narrow_window() {
    let mut t = Test::new();
    has(
        &t.send("!resize 1 body width=400 height=700"),
        "panes=sidebar",
    );
    // Without disks, there is only the page that says so.
    let out = t.said(Said::Disks(Ok((Vec::new(), can()))));
    has(&out, "panes=content");
    has(&out, "No Disks");
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (wishes, wished) = mpsc::channel();
        let mut t = Self {
            app: App::new(out, wishes),
            take: Box::new(take),
            wished,
        };
        t.app.open();
        t.said(Said::Disks(Ok((disks(), can()))));
        t.send("!resize 0 body width=900 height=600");
        t.wishes();
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn said(&mut self, said: Said) -> String {
        self.app.said(said);
        (self.take)()
    }

    fn wishes(&self) -> Vec<Wish> {
        self.wished.try_iter().collect()
    }

    /// What was wished for, if it is only one thing
    #[track_caller]
    fn op(&self) -> (u64, Op) {
        let mut wishes = self.wishes();
        match (wishes.pop(), wishes.is_empty()) {
            (Some(Wish::Do(id, op)), true) => (id, *op),
            other => panic!("{other:?}"),
        }
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

// The rows: 0 Internal, 1 the disk of the system, 2 its volume, 3 External, 4 the stick, 5 b1, 6 b2

#[test]
fn a_window() {
    let mut t = Test::new();
    let out = t.send("!select 0 list selected=4");
    has(&out, "content=\"Example Stick\"");
    has(&out, "+share-bar parts");
    has(&out, "gray Free space, ");
    has(&out, "content=\"/dev/b\"");
    let out = t.send("!select 1 list selected=5");
    has(&out, "+share-bar fullness");
    has(&out, "content=\"/media/one\"");
    has(&out, "label=Unmount");
    // Nothing is sent if nothing is new.
    assert_eq!(t.said(Said::Disks(Ok((disks(), can())))), "");
    // It is gone.
    let out = t.said(Said::Disks(Ok((disks()[..1].to_vec(), can()))));
    has(&out, "content=\"Built In\"");
}

#[test]
fn the_system_is_safe() {
    let mut t = Test::new();
    t.send("!select 0 list selected=1");
    for name in ["erase", "restore", "save-image", "eject"] {
        let out = t.send(&format!("!press 0 do-{name}"));
        lacks(&out, "+alert");
        lacks(&out, "+app-window");
        lacks(&out, "+file-dialog");
    }
    t.send("!select 1 list selected=2");
    t.send("!press 1 do-erase !press 2 do-mount !press 3 do-check");
    assert_eq!(t.wishes(), []);
    assert!(t.app.sheet.is_none() && t.app.asking.is_none());
}

#[test]
fn erasing_asks_twice() {
    let mut t = Test::new();
    t.send("!select 0 list selected=4");
    let out = t.send("!press 0 do-erase");
    has(&out, "+app-window sheet");
    // For something that is carried around
    has(&out, "value=exfat");
    has(&out, "+select sheet-scheme");
    t.send("!input 0 sheet-name value=\"far too long a name\"");
    let out = t.send("!press 1 sheet-yes");
    has(&out, "up to 11 characters");
    assert!(t.app.asking.is_none());
    t.send("!input 1 sheet-name value=New");
    // What was typed is still there.
    let out = t.send("!change 0 sheet-format value=ext4");
    has(&out, "+text-field sheet-name value=New");
    let out = t.send("!press 2 sheet-yes");
    has(&out, "-app-window sheet");
    has(&out, "+alert ask title=\"Erase “Example Stick”?\"");
    for part in [
        "107 GB, /dev/b, serial number S1",
        "Name b1",
        "Name b2",
        "danger=yes",
    ] {
        has(&out, part);
    }
    has(&out, "only-people");
    assert_eq!(t.wishes(), []);
    has(&t.send("!press 0 ask button=cancel"), "-alert ask");
    assert_eq!(t.wishes(), []);
    // Once more, and yes
    t.send("!press 3 do-erase !input 2 sheet-name value=New !press 4 sheet-yes");
    let out = t.send("!press 1 ask button=yes");
    has(&out, "+task task-1 title=\"Erasing “Example Stick”\"");
    let (id, op) = t.op();
    assert_eq!((id, op.disk.id.as_str(), &op.volume), (1, "b", &None));
    let Act::Erase { scheme, name, .. } = &op.act else {
        panic!("{op:?}");
    };
    assert_eq!((*scheme, &**name), (Some(Scheme::Gpt), "New"));
    // Nothing else can be done with it until then.
    t.send("!press 5 do-erase");
    assert!(t.app.sheet.is_none());
    let out = t.said(Said::Ended(1, Err("The cable is loose".into())));
    has(&out, "-task task-1");
    has(
        &out,
        "“Example Stick” couldn’t be erased. The cable is loose.",
    );
}

#[test]
fn one_volume_keeps_the_map() {
    let mut t = Test::new();
    t.send("!select 0 list selected=6");
    let out = t.send("!press 0 do-erase");
    lacks(&out, "sheet-scheme");
    has(&out, "value=\"Name b2\"");
    t.send("!press 1 sheet-yes !press 0 ask button=yes");
    let (_, op) = t.op();
    assert_eq!(op.volume.as_deref(), Some("b2"));
    assert!(matches!(op.act, Act::Erase { scheme: None, .. }));
}

#[test]
fn partitions_are_planned() {
    let mut t = Test::new();
    t.send("!select 0 list selected=4 !press 0 do-partition");
    // Free, b1, free, b2, free
    let out = t.send("!change 0 parts value=p3");
    has(&out, "+button do-part-delete");
    let out = t.send("!press 1 do-part-delete");
    has(&out, "1. Delete “Name b2”");
    t.send("!change 1 parts value=p1");
    has(&t.send("!press 2 do-part-resize"), "Resize “Name b1”");
    let out = t.send("!press 0 ask button=yes text=\"1 GB\"");
    has(&out, "This size isn’t possible");
    has(
        &t.send("!press 1 ask button=yes text=\"30 GB\""),
        "2. Resize “Name b1” from 21.5 GB to 30.0 GB",
    );
    t.send("!change 2 parts value=p2");
    has(&t.send("!press 3 do-part-add"), "+text-field sheet-size");
    t.send("!input 0 sheet-size value=\"10 GB\" !input 1 sheet-name value=C");
    has(&t.send("!press 4 sheet-yes"), "3. Add “C” (exFAT, 10.0 GB)");
    assert_eq!(t.wishes(), []);
    // Someone looks elsewhere. The changes stay.
    let out = t.send("!select 1 list selected=1");
    has(&out, "Apply or cancel");
    has(&out, ".select list selected=4");
    let out = t.send("!press 5 do-plan-apply");
    has(&out, "Apply changes to “Example Stick”?");
    has(&out, "All files on deleted partitions will be lost");
    t.send("!press 2 ask button=yes");
    let (_, op) = t.op();
    let Act::Partition(changes) = &op.act else {
        panic!("{op:?}");
    };
    assert!(matches!(
        &changes[..],
        [
            Change::Delete { .. },
            Change::Resize { .. },
            Change::Add { .. }
        ]
    ));
    assert!(t.app.plan.is_none());
}

#[test]
fn a_plan_for_another_disk_is_gone() {
    let mut t = Test::new();
    t.send("!select 0 list selected=4 !press 0 do-partition !change 0 parts value=p3");
    t.send("!press 1 do-part-delete");
    // Only something was mounted.
    let mut now = disks();
    now[1].volumes[0].mounts.push("/media/two".into());
    t.said(Said::Disks(Ok((now.clone(), can()))));
    assert!(t.app.plan.is_some());
    now[1].serial = "S2".into();
    let out = t.said(Said::Disks(Ok((now, can()))));
    has(&out, "discarded");
    assert!(t.app.plan.is_none());
}

#[test]
fn first_aid_offers_to_repair() {
    let mut t = Test::new();
    t.send("!select 0 list selected=5");
    has(&t.send("!press 0 do-check"), "Run First Aid on “Name b1”?");
    t.send("!press 0 ask button=yes");
    let (id, op) = t.op();
    assert_eq!(op.act, Act::Check);
    let out = t.said(Said::Ended(id, Ok(Outcome::Damaged)));
    has(&out, "Repair “Name b1”?");
    t.send("!press 1 ask button=yes");
    let (id, op) = t.op();
    assert_eq!(op.act, Act::Repair);
    has(
        &t.said(Said::Ended(id, Ok(Outcome::Healthy))),
        "was repaired",
    );
}

#[test]
fn images() {
    let mut t = Test::new();
    t.send("!select 0 list selected=4");
    let out = t.send("!press 0 do-restore");
    has(&out, "+file-dialog file-restore");
    let out = t.send("!select 1 file-restore paths=\"/home/ana/a.iso\"");
    has(&out, "Replace everything on “Example Stick” with “a.iso”?");
    assert_eq!(t.wishes(), []);
    t.send("!press 0 ask button=yes");
    let (id, op) = t.op();
    assert_eq!(op.act, Act::Restore("/home/ana/a.iso".into()));
    t.said(Said::Step(id, "Writing".into()));
    let out = t.said(Said::Copied(id, 500, 1000));
    has(&out, "done=500 total=1000 unit=bytes can=cancel");
    has(&out, "value=0.500");
    has(&t.send(&format!("!cancel 0 task-{id}")), "Canceling…");
    assert_eq!(t.wishes(), [Wish::Stop(id)]);
    // It goes on without the window.
    t.send("!close 0 w");
    assert!(!t.app.is_ending);
    has(
        &t.said(Said::Ended(id, Ok(Outcome::Stopped))),
        "+notification note",
    );
    t.send("!close 0 note");
    assert!(t.app.is_ending);
}

#[test]
fn ejecting_from_the_sidebar() {
    let mut t = Test::new();
    t.send("!press 0 side-1");
    // The other one can't be, whoever asks.
    let wishes = t.wishes();
    assert!(wishes.is_empty(), "{wishes:?}");
    t.send("!press 1 side-4");
    let (_, op) = t.op();
    assert_eq!((op.act, op.volume), (Act::Eject, None));
}

#[test]
fn without_the_service() {
    let mut t = Test::new();
    let out = t.said(Said::Disks(Err(Trouble::Missing)));
    has(&out, "UDisks");
    let out = t.said(Said::Disks(Err(Trouble::Failed("No bus".into()))));
    has(&out, "content=\"No bus\"");
    has(&out, "+button do-again");
}

#[test]
fn how_small_a_partition_can_be() {
    let mut t = Test::new();
    // It isn't mounted, so nobody knows how much is in it.
    let at = disks()[1]
        .volumes
        .iter()
        .position(|v| v.mounts.is_empty() && v.can_shrink);
    let id = disks()[1].volumes[at.unwrap()].id.clone();
    let begin = |t: &mut Test| {
        t.app.chosen = Some(Chosen {
            disk: disks()[1].id.clone(),
            volume: None,
        });
        t.app.plan = Some(Plan::new(disks()[1].clone()));
        let parts = t.app.plan.as_ref().unwrap().preview().parts();
        let is_it = |p: &Part| matches!(p, Part::Volume(v) if v.id == id);
        t.app.part = parts.iter().position(is_it);
        t.app.act("part-resize", "");
        t.wishes();
    };
    begin(&mut t);
    assert!(t.app.asking.is_none());
    let task = t.app.next;
    t.said(Said::Ended(task, Ok(Outcome::Done)));
    let mut now = disks();
    let volume = now[1].volumes.iter_mut().find(|v| v.id == id).unwrap();
    volume.mounts.push("/media/other".into());
    volume.used = Some(GIB);
    t.said(Said::Disks(Ok((now, can()))));
    let Some(Ask::Resize { least, size, .. }) = &t.app.asking else {
        panic!("nobody was asked");
    };
    assert!(*least < 2 * GIB && *least < *size, "{least}");

    // Without that, it can only get larger.
    t.app.asking = None;
    t.said(Said::Disks(Ok((disks(), can()))));
    begin(&mut t);
    let task = t.app.next;
    t.said(Said::Ended(task, Err("It is damaged.".into())));
    assert!(t.app.problem.contains("damaged"), "{}", t.app.problem);
    assert!(t.app.measured.is_none());
}

#[test]
fn a_page_of_help() {
    let mut t = Test::new();
    t.send("!select 0 list selected=4");
    lacks(&t.send("!press 0 do-erase"), "+help-button");
    t.send("!press 1 sheet-cancel +opener a:opener");
    has(&t.send("!press 2 do-erase"), "+help-button sheet-help");
    let out = t.send("!press 0 sheet-help url=\"help:disk-utility#erase-a-usb-drive\"");
    has(&out, "a:opener url=\"help:disk-utility#erase-a-usb-drive\"");
    t.send("!press 3 sheet-cancel");
    has(&t.send("!press 4 do-partition"), "+help-button plan-help");
}
