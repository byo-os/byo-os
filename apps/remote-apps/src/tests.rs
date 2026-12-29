use super::*;
use byo_kit::out::test_out;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut test = Self {
            app: App::new(out),
            take: Box::new(take),
        };
        test.app.show();
        test.send("+opener apps:opener +remote remote:all");
        test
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

    /// The number of the last request of a kind
    fn seq(out: &str, kind: &str) -> u64 {
        let start = format!("?{kind} ");
        let rest = out.rsplit(&start).next().unwrap();
        rest.split(' ').next().unwrap().parse().unwrap()
    }

    fn office(&mut self, more: &str) {
        self.send(&format!(
            "+remote-computer remote:c-office computer=office name=Office address=\"ana@office\" {more}"
        ));
    }
}

#[test]
fn without_computers() {
    let mut test = Test::new();
    test.has(&["No Computers", "Add Computer…"]);
    test.send("!press 0 do-add");
    test.has(&[
        "+app-window add",
        "+text-field add-address",
        ".focus add-address",
    ]);
    test.send("!input 0 add-address value=\"-x\" !press 1 add-yes");
    let out = test.has(&["?add ", "address=-x"]);
    let seq = Test::seq(&out, "add");
    test.send(&format!(
        ".add {seq} error=failed message=\"Enter an address.\""
    ));
    test.has(&["Enter an address."]);
    test.send("!press 2 add-yes");
    let seq = Test::seq(&(test.take)(), "add");
    test.send(&format!(".add {seq} computer=office"));
    test.has(&["-app-window add"]);
    assert_eq!(test.app.shown.as_deref(), Some("office"));
}

#[test]
fn opened_for_a_device() {
    let mut test = Test::new();
    test.office("state=connected added");
    test.send("!open 0 main url=byo-device:tv");
    assert_eq!(test.app.shown.as_deref(), Some("office"));
    // It comes later, and stays as it is once someone has chosen another one.
    let tv = "+remote-computer remote:c-tv computer=tv name=TV device=tv state=off";
    test.send(tv);
    assert_eq!(test.app.shown.as_deref(), Some("tv"));
    test.send("!select 0 computers selected=0");
    test.send(tv);
    assert_eq!(test.app.shown.as_deref(), Some("office"));
}

#[test]
fn connecting() {
    let mut test = Test::new();
    test.office("state=off helper=unknown added");
    test.has(&["label=Office", "Not connected", "label=Connect"]);
    test.send("!press 0 do-connect");
    test.has(&["?connect ", " remote:c-office"]);
    test.office(
        "state=connected latency=12 helper=missing files home=\"remote://office/home/ana\"",
    );
    test.has(&[
        "Connected, 12 ms",
        "label=Disconnect",
        "The helper isn’t installed",
    ]);
    test.send("!press 1 do-files");
    test.has(&[
        "?open ",
        " apps:opener paths=remote://office/home/ana type=inode/directory",
    ]);
    test.office("state=lost trying helper=missing");
    test.has(&["Reconnecting…", "label=Reconnect"]);
}

#[test]
fn installing_the_helper() {
    let mut test = Test::new();
    test.office("state=connected helper=missing");
    (test.take)();
    test.send("!press 0 do-install");
    test.has(&["Install the helper on “Office”?"]);
    test.send("!press 1 ask button=cancel");
    assert!(!(test.take)().contains("?install"));
    test.send("!press 2 do-install !press 3 ask button=install");
    let out = test.has(&["?install ", "Installing the helper…"]);
    let seq = Test::seq(&out, "install");
    test.send(&format!(
        ".install {seq} error=failed message=\"No space.\""
    ));
    test.has(&["Can’t install the helper on “Office”", "No space."]);
}

#[test]
fn how_far_the_helper_is() {
    let mut test = Test::new();
    test.office("state=connected helper=missing");
    (test.take)();
    test.send("!press 0 do-install !press 1 ask button=install");
    let seq = Test::seq(&(test.take)(), "install");
    test.office("state=connected helper=missing installing=\"Building for Linux on 64-bit ARM…\"");
    test.has(&["Building for Linux on 64-bit ARM…", "label=Stop"]);
    test.send("!press 2 do-stop-install");
    test.has(&["?stop-install ", " remote:c-office"]);
    test.office("state=connected helper=missing");
    test.send(&format!(".install {seq} error=cancelled"));
    let out = test.has(&["The helper isn’t installed"]);
    assert!(!out.contains("+alert"), "{out}");
    // What programs have written is only there for those who want to see it.
    test.send("!press 3 do-install !press 4 ask button=install");
    let seq = Test::seq(&(test.take)(), "install");
    test.send(&format!(
        ".install {seq} error=failed message=\"No Rust.\" details=\"error: a\\nb\""
    ));
    let out = test.has(&["No Rust.", "more=More Info"]);
    assert!(!out.contains("error: a"), "{out}");
    test.send("!press 5 ask button=more");
    test.has(&["+app-window log", r"error: a\nb"]);
    test.send("!press 6 log-done");
    test.has(&["-app-window log"]);
}

#[test]
fn apps_of_a_computer() {
    let mut test = Test::new();
    test.office("state=connected helper=installed others=3");
    let seq = Test::seq(&(test.take)(), "apps");
    let apps = r"-\tnotes\tNotes\tWrite%20it%20down\torg.byo.Notes\nkept\tb\tAlbum\t\t/usr/b.png";
    test.send(&format!(".apps {seq} apps=\"{apps}\""));
    test.has(&[
        "label=Album",
        "Write it down",
        "Remove from Launcher",
        "3 other apps don’t work with BYO/OS.",
    ]);
    test.send("!press 0 open-1");
    test.has(&["?launch ", " remote:c-office app=notes"]);
    test.send("!press 1 keep-0");
    test.has(&["?keep ", "app=b to=off"]);
    test.send(
        "+remote-app remote:s1 computer=office app-id=remote.office.notes state=gone can-wait",
    );
    test.has(&["Open apps", "No longer running", "Open Again"]);
    test.send("!press 2 again-0");
    test.has(&[".reopen remote:s1"]);
    test.send("!press 3 quit-0");
    test.has(&[".end remote:s1"]);
}

#[test]
fn in_a_narrow_window() {
    let mut test = Test::new();
    test.office("state=off added");
    test.send("!resize 0 body width=400 height=700");
    test.has(&["toolbar=bar-top title=Office sidebar-title=\"Remote Apps\""]);
    test.send("!back 0 nav");
    test.has(&["showing=sidebar"]);
}

#[test]
fn commands_and_removing() {
    let mut test = Test::new();
    test.office("state=off added");
    (test.take)();
    test.send("!press 0 do-run");
    test.has(&["Run a command on “Office”"]);
    test.send("!press 1 ask button=run text=\"byo-notes --new\"");
    test.has(&["?launch ", "command=\"byo-notes --new\""]);
    test.send("!activate 0 menu-remove");
    test.has(&["Remove “Office”?", "danger=remove"]);
    test.send("!press 2 ask button=remove");
    test.has(&["?remove ", " remote:c-office"]);
    // One from the configuration of SSH can't be removed here.
    test.office("state=off");
    test.send("!activate 1 menu-remove");
    assert!(!(test.take)().contains("Remove “"));
}

#[test]
fn linked_devices() {
    let mut test = Test::new();
    test.send(
        "+linked-device devices:d2 name=\"Ben’s PC\" services=\"send,shell\" may=\"send,shell\"",
    );
    test.send("+linked-device devices:d3 name=\"Eve’s PC\" services=\"send,shell\" may=send");
    test.send("+linked-device devices:d1 name=Laptop own services=shell");
    test.send("@remote remote:all linked");
    test.send(
        "+remote-computer remote:c-laptop computer=laptop name=Laptop device=d1 state=connected latency=3 silent",
    );
    test.has(&["Linked device", "Not responding", "label=Reconnect"]);
    test.send("!press 0 do-connect");
    test.has(&["?connect ", " remote:c-laptop"]);
    // Nothing in the configuration of SSH changes before someone agrees.
    test.send("!activate 0 menu-terminals");
    let out = test.has(&["Use linked devices in terminals?"]);
    assert!(!out.contains("?ssh-config"), "{out}");
    test.send("!press 1 ask button=on");
    test.has(&["?ssh-config ", " remote:all to=on"]);
    test.send("@remote remote:all ssh-config");
    test.send("!activate 1 menu-terminals");
    test.has(&["?ssh-config ", " remote:all to=off"]);
    test.send("!press 2 do-add");
    let out = test.has(&["Devices of other people", "Ben’s PC", "add-device-0"]);
    assert!(!out.contains("Eve"), "{out}");
    test.send("!press 3 add-device-0");
    test.has(&["?add ", " remote:all device=d2"]);
}

#[test]
fn closing_ends_it() {
    let mut test = Test::new();
    assert!(!test.send("!close 0 w"));
    test.has(&["-app-window w"]);
}
