//! Linked devices at the side, as `byo-devices` and `byo-remote` say it.

use super::tests::Test;

const LAPTOP: &str =
    "+linked-device devices:lap name=Laptop kind=laptop own state=online services=\"shell,send\"";
const COMPUTER: &str = "+remote-computer remote:c-laptop computer=laptop name=Laptop device=lap";
const HOME: &str = "home=\"remote://laptop/home/ana\" files";
const SOURCE: &str = "+file-source remote:files scheme=remote can=\"read write\"";

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "no {part:?} in {out}");
    }
}

/// The number of the last item at the side with this label
#[track_caller]
fn index_of(out: &str, label: &str) -> usize {
    let lines = out.split("+source-item ").skip(1);
    let line = lines
        .filter(|l| l.contains(&format!("label={label}")))
        .last();
    let line = line.unwrap_or_else(|| panic!("no {label} in {out}"));
    let index = line.split("index=").nth(1).unwrap();
    let digits = index.trim_start_matches('"').chars();
    let digits: String = digits.take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap()
}

/// The number of the last request of a kind
#[track_caller]
fn asked(out: &str, kind: &str) -> String {
    let start = format!("?{kind} ");
    let rest = out.rsplit_once(&start);
    let rest = rest.unwrap_or_else(|| panic!("no {kind} in {out}")).1;
    rest.split(' ').next().unwrap().to_owned()
}

/// The ID of the last button with this end
#[track_caller]
fn button(out: &str, end: &str) -> String {
    let ids = out.split("+button ").skip(1);
    let ids = ids.filter_map(|p| p.split_whitespace().next());
    let id = ids.filter(|id| id.ends_with(end)).last();
    id.unwrap_or_else(|| panic!("no {end} in {out}")).to_owned()
}

#[test]
fn nothing_without_devices() {
    let mut t = Test::new("no-devices");
    let out = t.open("file-browser", "editable");
    assert!(!out.contains("label=Locations"), "{out}");
    let out = t.send(
        "+linked-device devices:me name=Me own this state=online services=shell
         +linked-device devices:ph name=Phone kind=phone own state=online services=send
         +linked-device devices:ana name=Theirs person=ana state=online services=shell may=send",
    );
    assert!(!out.contains("source-item"), "{out}");
}

#[test]
fn devices_are_at_the_side() {
    let mut t = Test::new("side-devices");
    t.open("file-browser", "editable");
    t.send(LAPTOP);
    let out = t.send(
        "+linked-device devices:ana name=Desk kind=desktop person=ana state=online services=shell may=shell
         +linked-device devices:old name=Server kind=server own state=offline services=shell",
    );
    // Own ones are first.
    let heading = index_of(&out, "Locations");
    assert_eq!(index_of(&out, "Laptop"), heading + 1);
    assert_eq!(index_of(&out, "Server"), heading + 2);
    assert_eq!(index_of(&out, "Desk"), heading + 3);
    has(
        &out,
        &["heading", "laptopcomputer", "detail=Offline", "disabled"],
    );
    assert!(!out.contains("?connect") && !out.contains("?add"), "{out}");

    // Neither the heading nor one that is away leads anywhere.
    for index in [heading, heading + 2] {
        let out = t.send(&format!(
            "!select 0 files:v1-list selected={index} seat=c:s"
        ));
        assert!(
            !out.contains("!navigate") && !out.contains("?connect"),
            "{out}"
        );
    }
    let out =
        t.send("-linked-device devices:lap -linked-device devices:ana -linked-device devices:old");
    let last = out.rsplit("-view v1-places").next().unwrap();
    assert!(!last.contains("label=Locations"), "{out}");
}

#[test]
fn a_device_is_there_once() {
    let mut t = Test::new("once");
    t.open("file-browser", "editable");
    t.send(SOURCE);
    t.send(LAPTOP);
    t.send(
        "+file-mount remote:home-laptop place=\"remote://laptop/home/ana\" name=Laptop sidebar
         +file-mount remote:home-nas place=\"remote://nas/home\" name=Nas sidebar",
    );
    let out = t.send(&format!("{COMPUTER} state=connected {HOME}"));
    let last = out.rsplit("-view v1-places").next().unwrap();
    assert_eq!(last.matches("label=Laptop").count(), 1, "{out}");
    // One that was added with an address is a location, too.
    assert_eq!(
        index_of(last, "Nas"),
        index_of(last, "Locations") + 1,
        "{out}"
    );
}

#[test]
fn opening_a_device_connects() {
    let mut t = Test::new("connects");
    t.open("file-browser", "editable");
    t.send(SOURCE);
    let out = t.send(&format!("{COMPUTER} state=off {LAPTOP}"));
    assert!(!out.contains("?connect"), "{out}");
    let at = index_of(&out, "Laptop");
    let out = t.send(&format!("!select 0 files:v1-list selected={at} seat=c:s"));
    has(
        &out,
        &["?connect ", " remote:c-laptop", "Connecting to “Laptop”…"],
    );
    assert_eq!(out.matches("?connect").count(), 1, "{out}");
    let seq = asked(&out, "connect");
    t.send(&format!(".connect {seq}"));

    let out = t.send(
        "@remote-computer remote:c-laptop state=connecting trying asking note=\"Waiting for confirmation…\"",
    );
    has(
        &out,
        &[
            "Waiting for “Laptop”",
            "Allow access on “Laptop” to see its files.",
            "label=Cancel",
        ],
    );
    let out = t.send(
        "@remote-computer remote:c-laptop state=failed ~trying ~asking note=\"“Laptop” isn’t responding.\"",
    );
    has(
        &out,
        &["isn’t responding.", "-note-again label=\"Try Again\""],
    );
    let again = button(&out, "-note-again");

    // What was said about the time before doesn't count any more.
    let out = t.send(&format!("!press 0 files:{again} seat=c:s"));
    has(
        &out,
        &["?connect ", "Connecting to", &format!("-button {again}")],
    );
    t.send("@remote-computer remote:c-laptop state=connecting trying ~note");
    let out = t.send(&format!(
        "@remote-computer remote:c-laptop state=connected ~trying {HOME}"
    ));
    has(&out, &["!navigate ", "remote://laptop/home/ana"]);
    // The way back leads to where one was before, and not to the time without a connection.
    let out = t.send(".back app:f");
    assert!(!out.contains("device://"), "{out}");
    has(&out, &["!navigate ", &t.folder.display().to_string()]);
}

#[test]
fn not_waiting_any_longer() {
    let mut t = Test::new("stops");
    t.open("file-browser", "editable");
    t.send(SOURCE);
    let out = t.send(&format!("{COMPUTER} state=off {LAPTOP}"));
    let at = index_of(&out, "Laptop");
    let out = t.send(&format!("!select 0 files:v1-list selected={at} seat=c:s"));
    let button = button(&out, "-note-cancel");
    let out = t.send(&format!("!press 0 files:{button} seat=c:s"));
    has(
        &out,
        &[
            "?disconnect ",
            " remote:c-laptop",
            "Not connected to “Laptop”.",
            "Try Again",
        ],
    );
    let out = t.send("@remote-computer remote:c-laptop state=off");
    assert!(!out.contains("?connect"), "{out}");
}

#[test]
fn the_device_of_someone_else() {
    let mut t = Test::new("someone");
    t.open("file-browser", "");
    t.send("+linked-device devices:ana name=Desk person=p state=online services=shell may=shell");
    // Other programs only know its ID.
    let out = t.send(".navigate app:f path=\"remote://ana/\"");
    has(
        &out,
        &["?add ", " remote:all device=ana", "Connecting to “Desk”…"],
    );
    let seq = asked(&out, "add");
    let out = t.send(&format!(".add {seq} computer=desk"));
    assert!(!out.contains("?add") && !out.contains("?connect"), "{out}");
    let out = t.send("+remote-computer remote:c-desk computer=desk name=Desk device=ana state=off");
    has(&out, &["?connect ", " remote:c-desk"]);

    t.send(".navigate app:f path=/");
    t.send("-remote-computer remote:c-desk");
    let out = t.send(".navigate app:f path=\"remote://ana\"");
    let seq = asked(&out, "add");
    let out = t.send(&format!(".add {seq} error=unhandled"));
    has(&out, &["isn’t running", "Try Again"]);
}

#[test]
fn dropping_files_on_devices() {
    let mut t = Test::new("drops");
    t.open("file-browser", "editable multiple");
    t.send(SOURCE);
    let out = t.send(&format!("{COMPUTER} state=off {LAPTOP}"));
    let at = index_of(&out, "Laptop");
    t.send("!select 0 files:v1-p1 selected=2");
    let drag = |t: &mut Test| {
        let out = t.send("!dragstart 0 files:v1-p1 index=2 seat=c:s");
        let id = out
            .split("+drag ")
            .nth(1)
            .unwrap_or_else(|| panic!("{out}"));
        id.split(' ').next().unwrap().to_owned()
    };
    let over = |id: &str| {
        format!(
            "0 files:v1-places drag=files:{id} target=files:v1-place{at} types=text/uri-list action=copy seat=c:s"
        )
    };
    let id = drag(&mut t);
    let out = t.send(&format!("!dragover {}", over(&id)));
    has(&out, &["handled=true action=copy"]);
    // Holding it there isn't enough.
    std::thread::sleep(std::time::Duration::from_millis(950));
    let out = t.send(&format!("!dragover {}", over(&id)));
    assert!(
        !out.contains("?connect") && !out.contains("!navigate"),
        "{out}"
    );
    let out = t.send(&format!("!drop {}", over(&id)));
    has(&out, &["?connect ", "Connecting to “Laptop”…"]);
    assert!(!out.contains("!navigate"), "{out}");
    t.send(&format!(
        "@remote-computer remote:c-laptop state=connected {HOME}"
    ));
    let list = t.asked("list");
    assert_eq!(list.prop("place"), "remote://laptop/home/ana");

    // While it is away, they are sent.
    t.send(
        "@remote-computer remote:c-laptop state=off ~files ~home
         @linked-device devices:lap state=offline",
    );
    let id = drag(&mut t);
    t.send(&format!("!dragover {}", over(&id)));
    let out = t.send(&format!("!drop {}", over(&id)));
    has(&out, &["?send ", " transfer:files to=device:lap"]);
}

#[test]
fn drags_of_others_and_the_heading() {
    let mut t = Test::new("other-drags");
    t.open("file-browser", "editable");
    let out = t.send(LAPTOP);
    for label in ["Locations", "Laptop"] {
        let at = index_of(&out, label);
        let over = format!(
            "!dragover 0 files:v1-places drag=web:d target=files:v1-place{at} types=text/uri-list seat=c:s"
        );
        has(&t.send(&over), &["handled=false"]);
    }
}

#[test]
fn what_else_a_device_is_good_for() {
    let mut t = Test::new("device-menu");
    t.open("file-browser", "editable");
    t.send(&LAPTOP.replace("shell,send", "shell,screen"));
    let out = t.send("+linked-device devices:old name=Server own state=offline services=shell");
    let (laptop, server) = (index_of(&out, "Laptop"), index_of(&out, "Server"));
    let out = t.send(&format!(
        "!pointerdown 0 files:v1-place{laptop}-in button=2 seat=c:s"
    ));
    has(
        &out,
        &[
            "label=Open",
            "Open Terminal",
            "Show Screen",
            "Device Settings…",
        ],
    );
    assert!(
        !out.contains("Remove from Sidebar") && !out.contains("disabled"),
        "{out}"
    );
    let out = t.send(&format!(
        "!activate 0 files:v1-do-use-screen-{laptop} seat=c:s"
    ));
    has(
        &out,
        &["?launch", "apps:byo-remote-desktop", "url=byo-device:lap"],
    );
    let out = t.send(&format!(
        "!pointerdown 1 files:v1-place{server}-in button=2 seat=c:s"
    ));
    has(&out, &["label=\"Open Terminal\" disabled"]);
    assert!(!out.contains("Show Screen"), "{out}");
    let out = t.send(&format!(
        "!activate 1 files:v1-do-use-settings-{server} seat=c:s"
    ));
    has(&out, &["apps:byo-device-center", "url=byo-devices:old"]);
}
