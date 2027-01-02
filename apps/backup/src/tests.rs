use super::*;
use byo_kit::out::test_out;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
}

const DEVICE: &str = "linked-device devices:laptop name=Laptop kind=laptop own state=online \
                      services=\"send store\" may=\"send store\" backup-recovery=never";

impl Test {
    /// With the service, and nothing set up
    fn new() -> Self {
        let (out, take) = test_out();
        // Only the test with the kit writes into it.
        let folder = std::env::temp_dir().join(format!("byo-backups-{}", std::process::id()));
        let mut test = Self {
            app: App::new(out, folder),
            take: Box::new(take),
        };
        test.app.show();
        test.send("+opener apps:opener +backup backup:backups version=0.20.0 automatic");
        test
    }

    fn with_place(more: &str) -> Self {
        let mut test = Self::new();
        test.place(more);
        (test.take)();
        test
    }

    fn place(&mut self, more: &str) {
        self.send(&format!(
            "+backup-place backup:p-disk place=disk name=Disk kind=disk last=1700000000 first=1600000000 count=12 \
             newest=\"2026-03-01 12.00.00\" home=\"/home/ana\" size=5000000000 {more}"
        ));
    }

    fn send(&mut self, payload: &str) -> bool {
        self.app.commands(byo::parser::parse(payload).unwrap())
    }

    #[track_caller]
    fn has(&self, all: &[&str]) -> String {
        let out = (self.take)();
        for one in all {
            assert!(out.contains(one), "no {one} in {out}");
        }
        out
    }

    /// Say how much space all devices have that were asked for it.
    fn space(&mut self, answer: &str) {
        let asked = self.app.asked.iter();
        let asked = asked.filter(|(_, a)| matches!(a, Asked::Space(_)));
        for seq in asked.map(|(seq, _)| *seq).collect::<Vec<_>>() {
            self.send(&format!(".space {seq} {answer}"));
        }
    }

    /// The number of the last request of a kind
    #[track_caller]
    fn seq(out: &str, kind: &str) -> u64 {
        let start = format!("?{kind} ");
        assert!(out.contains(&start), "no {start} in {out}");
        let rest = out.rsplit(&start).next().unwrap();
        rest.split(' ').next().unwrap().parse().unwrap()
    }
}

#[test]
fn choosing_a_disk() {
    let mut test = Test::new();
    let out = test.has(&["Back up this computer", "?disks "]);
    let seq = Test::seq(&out, "disks");
    test.send(&format!(
        ".disks {seq} paths=\"/media/ana/Blue\" names=\"Blue\" free=900000000000 sizes=1000000000000"
    ));
    test.has(&["Blue", "900 GB of 1.0 TB available"]);
    test.send("!press 0 use-disk-0");
    let out = test.has(&["?add ", "path=\"/media/ana/Blue\"", "Setting up…"]);
    let seq = Test::seq(&out, "add");
    // Only one at a time
    test.send("!press 1 use-disk-0");
    assert!(!(test.take)().contains("?add "));
    test.place("state=ready");
    test.send(&format!(".add {seq} place=disk"));
    assert_eq!(test.app.shown, Shown::Place("disk".into()));
    test.has(&["Back Up Now"]);
}

#[test]
fn why_it_failed() {
    let mut test = Test::new();
    test.send(&format!("+{DEVICE}"));
    test.has(&["?space ", "Checking…"]);
    test.send("!press 0 use-device-laptop");
    assert!(!(test.take)().contains("+app-window setup-sheet"));
    test.space("quota=0 used=0 free=200000000000");
    test.has(&["200 GB available"]);
    test.send("!press 1 use-device-laptop");
    let out = test.has(&["Back Up to “Laptop”", "A strong one is created for you."]);
    assert!(out.contains("+select setup-recovery ") && !out.contains("?add "));
    test.send("!press 2 do-finish-setup");
    let out = test.has(&["-app-window setup-sheet", "?add ", "device=laptop"]);
    let seq = Test::seq(&out, "add");
    test.send(&format!(
        ".add {seq} error=denied message=\"“Laptop” doesn’t offer storage to this device.\""
    ));
    test.has(&["Can’t set up backups", "doesn’t offer storage"]);
    assert!(!test.app.is_adding);
}

#[test]
fn a_device_that_is_full() {
    let mut test = Test::new();
    test.send(&format!("+{DEVICE}"));
    test.has(&["?space "]);
    test.space("quota=0 used=0 free=400000000");
    let out = test.has(&["Not enough free space"]);
    assert!(button(&out, "use-device-laptop").contains("disabled"));
}

/// The button with this ID, as it was drawn last
#[track_caller]
fn button<'a>(out: &'a str, id: &str) -> &'a str {
    let start = format!("+button {id} ");
    let (_, rest) = out
        .rsplit_once(&start)
        .unwrap_or_else(|| panic!("no {id} in {out}"));
    rest.lines().next().unwrap()
}

#[test]
fn which_devices_there_are() {
    let mut test = Test::new();
    (test.take)();
    test.send(&format!(
        "+{DEVICE} +linked-person devices:bob name=Bob state=accepted \
         +linked-device devices:tv name=Television kind=tv own state=online services=\"send mirror\" \
         +linked-device devices:phone name=Handy kind=phone own state=online services=send \
         +linked-device devices:pc name=Tower kind=desktop own state=online services=send \
         +linked-device devices:attic name=Attic kind=server own state=offline services=store \
         +linked-device devices:box name=Box kind=server person=bob state=online services=store may=\"send store\" \
         +linked-device devices:mac name=Notebook kind=laptop person=bob state=online services=send \
         +linked-device devices:nas name=Shelf kind=server person=bob state=online services=store may=send"
    ));
    let out = test.has(&["sf:laptopcomputer", "sf:server.rack"]);
    // Those of others are only there once they have offered something.
    for name in ["Television", "Handy", "Notebook", "Shelf", "Tower", "Box"] {
        assert!(!out.contains(&format!("label={name}")), "{name} in {out}");
    }
    assert!(button(&out, "use-device-attic").contains("disabled"));
    test.space("quota=500000000000 used=0 free=400000000000");
    let out = test.has(&["Bob, 400 GB available", "Offline"]);
    for id in ["laptop", "box"] {
        assert!(!button(&out, &format!("use-device-{id}")).contains("disabled"));
    }
    let at = |id: &str| out.rfind(&format!("+button use-device-{id} ")).unwrap();
    assert!(at("laptop") < at("box") && at("box") < at("attic"));
    // Nobody can press it anyway.
    for id in ["pc", "tv", "attic", "none"] {
        test.send(&format!("!press 0 use-device-{id}"));
    }
    assert!(!(test.take)().contains("?add"));
}

#[test]
fn restic_is_too_old() {
    let mut test = Test::new();
    test.send(&format!("+{DEVICE}"));
    (test.take)();
    test.send("+backup backup:backups version=0.16.4 automatic old");
    let out = test.has(&["needs a newer version of restic"]);
    assert!(
        button(&out, "use-device-laptop").contains("disabled"),
        "{out}"
    );
    let can_get = matches!(test.app.installer.way, component::Way::Download(_));
    assert_eq!(out.contains("+button do-get-component "), can_get);
    test.send("!press 0 use-device-laptop");
    assert!(!(test.take)().contains("?add"));
    test.send("+backup backup:backups version=0.20.0 automatic");
    test.space("quota=5000000000 free=5000000000");
    let out = (test.take)();
    assert!(
        !button(&out, "use-device-laptop").contains("disabled"),
        "{out}"
    );
}

#[test]
fn a_backup_of_another_computer() {
    let mut test = Test::new();
    test.send(&format!("+{DEVICE}"));
    test.send("+linked-device devices:me this own name=Me");
    test.space("quota=5 used=3 free=2 devices=\"old\nme\" names=\"Old PC\nMe\" sizes=\"2000000000\n5\" seen=\"1700000000\n5\"");
    let out = test.has(&["Old PC", "On “Laptop”, 2.0 GB"]);
    assert!(!out.contains("open-stored-1-laptop"), "{out}");
    test.send("!press 1 open-stored-0-laptop");
    let seq = Test::seq(&test.has(&["of=old", "read-only"]), "add");
    test.send(&format!(
        ".add {seq} error=password message=\"It’s wrong.\""
    ));
    test.has(&["This backup has a password", "purpose=password"]);
    test.send("!press 2 ask button=open text=\"secret words\"");
    let seq = Test::seq(&test.has(&["of=old", "password=\"secret words\""]), "add");
    test.send(&format!(
        ".add {seq} error=password message=\"It’s wrong.\""
    ));
    test.has(&["The password is wrong"]);
    // The next try has only the new one.
    test.send("!press 3 ask button=open text=other");
    let out = test.has(&["password=other"]);
    assert!(!out.contains("secret words"), "{out}");
}

#[test]
fn the_state_of_a_place() {
    let mut test =
        Test::with_place("state=waiting metered message=\"Waiting for another network\"");
    assert_eq!(test.app.shown, Shown::Place("disk".into()));
    test.send("!press 0 do-start-metered");
    test.has(&[".start backup:backups place=disk on-metered"]);
    test.place("state=running progress=40");
    test.has(&["Backing up… 40%", "label=Stop"]);
    test.send("!press 1 do-stop");
    test.has(&[".stop backup:backups"]);
    test.place("state=ready");
    test.send("!press 2 do-start");
    test.has(&[".start backup:backups place=disk"]);
    test.send("!press 3 do-remove !press 4 ask button=cancel");
    assert!(!(test.take)().contains(".remove backup:backups"));
    test.send("!press 5 do-remove !press 6 ask button=remove");
    test.has(&[".remove backup:backups place=disk"]);
    test.send("-backup-place backup:p-disk");
    assert_eq!(test.app.shown, Shown::Add);
}

#[test]
fn pausing() {
    let mut test = Test::with_place("state=ready next=1700003600");
    test.send("!press 0 menu-pause");
    test.has(&[".pause backup:backups seconds=86400"]);
    test.send("+backup backup:backups version=0.20.0 automatic paused-until=1700003600");
    test.has(&["Paused until", "label=Resume"]);
    test.send("!press 1 menu-pause");
    test.has(&[".resume backup:backups"]);
}

#[test]
fn going_back_in_time() {
    let mut test = Test::with_place("state=ready");
    test.send("!press 0 do-show");
    let start = "backup:/disk/2026-03-01 12.00.00/home/ana";
    let out = test.has(&[
        "+file-view files",
        start,
        "within=backup:/disk",
        "path=\"/home/ana\" folder",
    ]);
    let seq = Test::seq(&out, "moments");
    let places = "backup:/disk/2026-01-01 12.00.00/home/ana\nbackup:/disk/2026-02-01 12.00.00/home/ana\n\
                  backup:/disk/2026-04-01 12.00.00/home/ana";
    test.send(&format!(
        ".moments {seq} times=\"1\n2\n3\" sizes=\"1\n1\n1\" places=\"{places}\""
    ));
    test.has(&["+slider time", "2 of 3"]);
    test.send("!input 0 time value=0");
    let out = test.has(&["1 of 3"]);
    assert!(!out.contains(".navigate"), "{out}");
    test.send("!change 0 time value=0");
    test.has(&[".navigate files path=\"backup:/disk/2026-01-01 12.00.00/home/ana\""]);
    // That was us, so nobody has to look again.
    test.send("!navigate 0 files path=\"backup:/disk/2026-01-01 12.00.00/home/ana\"");
    assert!(!(test.take)().contains("?moments"));
    test.send("!navigate 1 files path=\"backup:/disk/2026-01-01 12.00.00/home/ana/Notes\"");
    let old = Test::seq(&test.has(&["path=\"/home/ana/Notes\" folder"]), "moments");
    test.send("!navigate 2 files path=\"backup:/disk\"");
    test.send(&format!(
        ".moments {old} times=5 sizes=1 places=\"{start}\""
    ));
    assert!(test.app.look.as_ref().unwrap().moments.is_empty());
    test.send("!press 1 do-done");
    test.has(&["-file-view files"]);
}

#[test]
fn restoring() {
    let mut test = Test::with_place("state=ready");
    test.send("!press 0 do-show !press 1 do-restore");
    assert!(!(test.take)().contains("?restore"));
    let file = "backup:/disk/2026-03-01 12.00.00/home/ana/a.txt";
    test.send(&format!(
        "!select 0 files paths=\"{file}\" !press 2 do-restore"
    ));
    let seq = Test::seq(&test.has(&[file]), "restore");
    test.send(&format!(
        ".restore {seq} path=\"/home/ana\" restored=1 same=0 renamed=1 problems=0"
    ));
    test.has(&["2 files restored", "got another name"]);
    test.send("!press 3 do-restore-to !select 1 choose paths=\"/tmp/there\"");
    test.has(&["+file-dialog choose", "to=\"/tmp/there\""]);
}

#[test]
fn all_files_on_a_new_computer() {
    let mut test = Test::with_place("state=read-only");
    test.send("!press 0 do-start");
    assert!(!(test.take)().contains(".start"));
    test.send("!press 1 do-restore-all !press 2 ask button=restore");
    let seq = Test::seq(&test.has(&["all-of=disk"]), "restore");
    test.send(&format!(".restore {seq} error=cancelled message=Stopped"));
    assert!(!(test.take)().contains("Can’t restore"));
    assert!(!test.app.is_restoring);
}

#[test]
fn what_is_left_out() {
    let mut test = Test::with_place("state=ready");
    test.send(
        "+backup-rule backup:r-games rule=games name=Games bytes=2000000000 files=3 choice \
         +backup-rule backup:r-own rule=own paths=\"/home/ana/Big\" folders=\"/mnt/more\"",
    );
    test.send("!select 0 places selected=2");
    test.has(&[
        ".measure backup:backups",
        "Games",
        "/home/ana/Big",
        "/mnt/more",
    ]);
    test.send("!change 0 rule-0 checked=true");
    test.has(&[".leave-out backup:backups rule=games on=false"]);
    test.send("!change 1 rule-0 checked=false");
    let out = test.has(&[".leave-out backup:backups rule=games"]);
    assert!(!out.contains("on=false"), "{out}");
    test.send("!press 0 path-0 !press 1 folder-0");
    test.has(&[
        "path=\"/home/ana/Big\" on=false",
        "folder=\"/mnt/more\" on=false",
    ]);
    test.send("!press 2 do-leave-out !select 1 choose paths=\"/home/ana/Other\"");
    test.has(&[".leave-out backup:backups path=\"/home/ana/Other\""]);
}

#[test]
fn storing_for_others() {
    let mut test = Test::with_place("state=ready");
    test.send(&format!(
        "+{DEVICE} +linked-person devices:p1 name=Ana state=accepted"
    ));
    let out = test.has(&["+menu-item menu-offer "]);
    assert!(!out.contains("Backups From Others"), "{out}");
    test.send("!press 0 menu-offer");
    test.has(&["+app-window offer-sheet", "own=My Devices", "p1=Ana"]);
    test.send("!change 0 offer-to value=p1 !change 1 offer-size value=250 !press 1 do-make-offer");
    let seq = Test::seq(&test.has(&["to=p1 bytes=250000000000"]), "offer");
    test.send(&format!(
        ".offer {seq} error=short message=\"Not enough space.\""
    ));
    test.has(&["Not enough space."]);
    test.send("!press 2 do-make-offer");
    let seq = Test::seq(&(test.take)(), "offer");
    test.send(&format!(".offer {seq} offer=ana"));
    test.has(&["-app-window offer-sheet"]);
    test.send(
        "+backup-offer backup:o-ana offer=ana to=p1 name=Ana quota=250000000000 used=10 devices=\"d1\nd2\" \
         names=\"PC\" sizes=\"10\n0\" seen=\"1700000000\n1700000000\" deleted=\"d1 20 1700000000 4\nd1 21 1700000000 2\nd1 x\"",
    );
    test.has(&["PC", "Unknown device", "Restore Deleted…"]);
    test.send("!press 3 undo-0-0 !press 4 ask button=undo");
    test.has(&["6 items", ".undo backup:backups offer=ana device=d1 day=20"]);
    test.send("!press 5 undo-0-1 !press 6 undo-9-9");
    assert!(!(test.take)().contains("+alert"));
    test.send("!press 7 quota-0 !press 8 ask button=change text=\"1,000 GB\"");
    test.has(&[".quota backup:backups offer=ana bytes=1000000000000"]);
    test.send("!press 9 withdraw-0 !press 10 ask button=stop");
    test.has(&[".withdraw backup:backups offer=ana"]);
}

#[test]
fn nobody_else_is_there() {
    let test = Test::with_place("state=ready");
    assert!(!test.app.sides().contains(&Shown::Offers));
    let mut test = Test::new();
    let out = (test.take)();
    assert!(!out.contains("Offer Storage…") && out.contains("Add Location…"));
    test.send(&format!("+{DEVICE}"));
    test.has(&["Offer Storage…"]);
}

const PLACE: &str =
    "+backup-place backup:p-laptop place=laptop name=Laptop kind=device device=laptop state=ready";

#[test]
fn after_account_recovery() {
    let mut test = Test::new();
    test.send(&format!("+{DEVICE}"));
    test.space("quota=0 free=200000000000");
    test.send(
        "!press 0 use-device-laptop !change 0 setup-recovery value=3 !press 1 do-finish-setup",
    );
    let seq = Test::seq(&(test.take)(), "add");
    test.send(PLACE);
    test.send(&format!(".add {seq} place=laptop"));
    // Only then, as nothing is there before
    let out = test.has(&["?backup-recovery ", "devices:link days=3 device=laptop"]);
    let seq = Test::seq(&out, "backup-recovery");
    // It shows how it is, not what was wanted.
    test.send(&format!(".backup-recovery {seq} error=cancelled"));
    let out = test.has(&["+select recovery-1-laptop ", "value=never"]);
    assert!(!out.contains("+alert"), "{out}");
    test.send("!change 1 recovery-1-laptop value=7");
    let seq = Test::seq(&test.has(&["days=7 device=laptop"]), "backup-recovery");
    test.send(&format!(".backup-recovery {seq} error=offline"));
    test.has(&["The device is offline."]);
    // Where nobody may decide it from here, it can only be seen.
    test.send(&format!(
        "+{} backup-recovery-fixed reading=\"New PC\"",
        DEVICE.replace("never", "3")
    ));
    let out = test.has(&["Allow After 3 Days", "“New PC” wants to read these backups"]);
    assert!(!out.contains("+select recovery-"), "{out}");
    test.send("!press 2 refuse-laptop");
    test.has(&["?refuse-reading ", "device=laptop"]);
}

#[test]
fn what_is_stored_here_after_account_recovery() {
    let mut test = Test::with_place("state=ready");
    test.send(
        "+linked-device devices:me this own name=Me backup-recovery=0 \
         +backup-offer backup:o-own offer=own to=own name=\"My Devices\" quota=5 used=1",
    );
    test.send("!select 0 places selected=3");
    test.has(&["+select recovery-0-here ", "value=0"]);
    test.send("!change 0 recovery-0-here value=never");
    let out = test.has(&["?backup-recovery ", "days=never"]);
    assert!(!out.contains("days=never device"), "{out}");
    // Without an offer, there is no page for it.
    test.send("-backup-offer backup:o-own");
    assert_eq!(test.app.shown, Shown::Place("disk".into()));
}

#[test]
fn backups_from_before_the_recovery() {
    let mut test = Test::new();
    let source = |more: &str| {
        format!("+backup-source devices:source-pc device=pc name=Tower state=online {more}")
    };
    test.send(&source("reading=never"));
    test.has(&["Someone has to confirm this computer there first."]);
    test.send(&source("reading=possible days=3"));
    test.has(&["That takes 3 days."]);
    test.send("!press 0 read-pc");
    test.has(&["?read-backups ", "devices:link device=pc"]);
    test.send(&source("reading=waiting until=1700000000"));
    let out = test.has(&["Available from "]);
    assert!(!out.contains("+button read-pc") && !out.contains("?space "));
    test.send(&source("reading=ready"));
    test.has(&["?space ", "device=pc"]);
    test.space("quota=5 devices=old names=Old sizes=2000000000 seen=1700000000");
    test.has(&["On “Tower”, 2.0 GB"]);
    test.send("!press 1 open-stored-0-pc");
    test.has(&["?add ", "device=pc of=old name=Old read-only"]);
    test.send(&source("reading=refused"));
    test.has(&["One of your devices has refused this."]);
    assert!(test.app.sources.is_empty());
}

#[test]
fn the_backup_key() {
    let mut test = Test::with_place("state=ready");
    test.send("!press 0 do-kit");
    let seq = Test::seq(&(test.take)(), "kit");
    test.send(&format!(".kit {seq} text=\"abcd-efgh\" code=\"byo1:abcd\""));
    test.has(&["+app-window kit-sheet", "abcd-efgh", "$img("]);
    test.send("!press 1 do-print-kit");
    let page = test.app.folder.join("backup-key.pdf");
    test.has(&["+print-dialog print"]);
    assert!(page.exists());
    test.send("!close 0 kit-sheet");
    test.has(&["-print-dialog print", "-app-window kit-sheet"]);
    assert!(!page.exists());
    let _ = std::fs::remove_dir(&test.app.folder);
}

#[test]
fn without_restic() {
    let mut test = Test::new();
    (test.take)();
    test.send("+backup backup:backups missing");
    test.has(&["restic"]);
    test.send("!press 0 do-password");
    assert!(!(test.take)().contains("+alert"));
}

#[test]
fn closing_ends_the_app() {
    let mut test = Test::with_place("state=ready");
    test.send("!press 0 do-show");
    assert!(!test.send("!close 0 w"));
    test.has(&["-file-view files", "-app-window w"]);
}

#[test]
fn a_page_of_help() {
    let mut test = Test::new();
    test.has(&["+help-button"]);
    test.send("!press 0 page-help url=\"help:backup#set-up-backups\"");
    test.has(&["?open ", "apps:opener url=\"help:backup#set-up-backups\""]);
    test.send("-opener apps:opener");
    test.has(&["-view page-help-line"]);
}
