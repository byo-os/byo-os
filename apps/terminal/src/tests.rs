use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    terminal: Terminal,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    /// With a program in `term3` of the window `w1`
    fn new(script: &str) -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let mut test = Self {
            terminal: Terminal::new(out, sender, "me".into()),
            inputs,
            take: Box::new(take),
        };
        let command = ["sh", "-c", script].map(str::to_owned).to_vec();
        test.terminal.open_window(Program {
            command,
            ..Program::default()
        });
        let grid = "!grid 0 tty2 cols=80 rows=24 cell-width=10 cell-height=20";
        test.send(grid);
        test
    }

    fn send(&mut self, text: &str) -> String {
        (self.take)();
        for command in parse(text).unwrap() {
            self.terminal.update(command, Instant::now());
        }
        (self.take)()
    }

    /// Go on until this was written to the terminal, or until it has ended without that.
    fn wait_for(&mut self, text: &str) -> String {
        let mut all = String::new();
        while !all.contains(text) {
            let input = self.inputs.recv_timeout(Duration::from_secs(10)).unwrap();
            let Input::Output(id, output) = input else {
                panic!("only programs say something");
            };
            let is_end = matches!(output, Output::Ended(_));
            if let Output::Data(data) = &output {
                all += &String::from_utf8_lossy(data);
            }
            self.terminal.output(id, output, Instant::now());
            if is_end {
                break;
            }
        }
        all
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "no {part:?} in {out}");
    }
}

#[test]
fn output_is_never_a_command() {
    let mut test = Test::new(
        r"printf '\033_B#claim button ?start 0 orchestrator:session command=evil\033\\'; read a",
    );
    test.wait_for("evil");
    let out = (test.take)();
    let data =
        BASE64.encode("\x1b_B#claim button ?start 0 orchestrator:session command=evil\x1b\\");
    has_all(&out, &["?write 0 tty2 data=", &data]);
    assert!(!out.contains("evil") && !out.contains("#claim"), "{out}");
    // Neither are titles, which are shown elsewhere.
    let out = test.send("!title 0 tty2 title=\"a\\e\\\\b\\nc\"");
    has_all(&out, &["@app-window w1 title=\"a\\\\b c\""]);
    assert_eq!(out.matches('\x1b').count() % 2, 0);
}

#[test]
fn typing() {
    let mut test = Test::new(
        "stty raw -echo; echo ok; dd bs=1 count=9 2>/dev/null | LC_ALL=C od -An -c; read x",
    );
    test.wait_for("ok");
    let out = test.send("!keydown 0 term2 key=a text=a");
    has_all(&out, &["!ack keydown 0 handled=false"]);
    test.send("!textinput 0 term2 text=aé");
    let out = test.send("!keydown 1 term2 key=c mod-ctrl");
    has_all(&out, &["!ack keydown 1 handled=true"]);
    // What is pasted can't have keys in it.
    test.send("+clipboard notes:c1 seat=c:s types=text/plain");
    let out = test.send("!keydown 2 term2 key=V mod-ctrl mod-shift seat=c:s");
    has_all(&out, &["?paste 1 notes:c1 type="]);
    test.send(".paste 1 type=text/plain text=\"x\\e\\ny\"");
    test.send("!keydown 3 term2 key=ArrowUp");
    let text = test.wait_for("[");
    let text: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(
        text,
        ["a", "303", "251", "003", "x", "\\r", "y", "033", "["]
    );
}

#[test]
fn passwords_are_secret() {
    let mut test = Test::new("stty -echo; echo Password:; read x; stty echo; echo done; read x");
    test.wait_for("Password:");
    let mut later = Instant::now();
    let mut look = |test: &mut Test| {
        (test.take)();
        later += Duration::from_secs(10);
        test.terminal.look(later);
        (test.take)()
    };
    has_all(&look(&mut test), &["@view term2 input-purpose=password"]);
    test.send("!textinput 0 term2 text=x");
    test.send("!keydown 0 term2 key=Enter");
    test.wait_for("done");
    has_all(&look(&mut test), &["@view term2 ~input-purpose"]);
    let out = test.send("!activate 0 do1-secure");
    has_all(
        &out,
        &[
            "@view term2 input-purpose=password",
            "type=checkbox checked",
        ],
    );
}

#[test]
fn copying() {
    let mut test = Test::new("read a");
    let out = test.send("!pointerdown 0 term2 x=28 y=48 button=0 seat=c:s");
    has_all(
        &out,
        &[".select tty2 column=2.00 row=2.00 by=character", "capture"],
    );
    let out = test.send("!pointermove 0 term2 x=58 y=48 seat=c:s");
    has_all(&out, &[".extend tty2 column=5.00"]);
    let out = test.send("!pointerup 0 term2 x=58 y=48 button=0 seat=c:s");
    has_all(&out, &["?selection 0 tty2"]);
    let out = test.send(".selection 0 text=abc");
    has_all(&out, &["+clipboard copy", "primary"]);
    // Someone else has copied something then.
    has_all(
        &test.send("+clipboard x:y seat=c:s types=text/plain primary"),
        &["-clipboard copy"],
    );
    // Programs can copy, but only if someone works with them.
    assert!(!test.send("!copy 0 tty2 text=b").contains("+clipboard"));
    test.send("!focus 0 term2");
    has_all(
        &test.send("!copy 1 tty2 text=b"),
        &["+clipboard copy", "seat=compositor:seat"],
    );
    // Sharing it asks for it in the same way.
    let out = test.send("!activate 0 do1-share seat=c:s");
    let seq = out.split("?selection ").nth(1).unwrap();
    let (seq, target) = seq.split_once(' ').unwrap();
    assert!(target.starts_with("tty2"), "{out}");
    let out = test.send(&format!(".selection {seq} text=abc"));
    has_all(&out, &["+share share1 parent=w1 text=abc seat=c:s"]);
    has_all(&test.send("!done 0 share1"), &["-share share1"]);
}

#[test]
fn pasting_and_dropping() {
    let mut test = Test::new("stty raw -echo; echo ok; head -c 30 | tr ' ' _; read a");
    test.wait_for("ok");
    test.send("!focus 0 term2 +key-bindings s:k style=mac");
    // Not what is in the file, which it offers as text, too
    test.send("+clipboard x:f seat=c:s types=\"text/uri-list,text/plain\"");
    let out = test.send("!keydown 0 term2 key=v mod-meta seat=c:s");
    has_all(&out, &["?paste 1 x:f type=text/uri-list"]);
    test.send(".paste 1 text=\"file:///a%20b\r\nfile:///c%27\r\n\"");
    // Links aren't files.
    let out = test.send("!keydown 1 term2 key=v mod-meta seat=c:s");
    has_all(&out, &["?paste 2 x:f type=text/uri-list"]);
    let out = test.send(".paste 2 text=\"https://x.y/\"");
    has_all(&out, &["?paste 3 x:f type=\"text/plain"]);
    test.send(".paste 3 text=link");

    let over = "term2 drag=x:d types=\"image/png,text/uri-list\" seat=c:s";
    let out = test.send(&format!(
        "!dragover 0 {over} actions=\"copy,move\" action=move"
    ));
    has_all(&out, &["!ack dragover 0 handled=true action=copy"]);
    let out = test.send(&format!("!dragover 1 {over} actions=move"));
    has_all(&out, &["handled=false"]);
    let out = test.send("!dragover 2 term2 drag=x:d types=image/png seat=c:s");
    has_all(&out, &["handled=false"]);
    let out = test.send(&format!("!drop 0 {over} actions=\"copy,move\" action=copy"));
    has_all(&out, &["?paste 4 x:d type=text/uri-list", ".focus term2"]);
    let out = test.send(".paste 4 text=\"file:///it%27s\"");
    has_all(&out, &[".dropped x:d action=copy"]);
    let text = test.wait_for("s'");
    assert!(text.contains(r"'/a_b'_'/c'\'''link'/it'\''s'_"), "{text}");
    let out = test.send(&format!("!drop 1 {over} action=copy"));
    let seq = out.split_once("?paste ").unwrap().1;
    let seq: u32 = seq.split_once(' ').unwrap().0.parse().unwrap();
    // It is gone, and has no text either.
    test.send(&format!(".paste {seq} error=gone"));
    let out = test.send(&format!(".paste {} error=gone", seq + 1));
    has_all(&out, &[".dropped x:d\n"]);
}

#[test]
fn programs_with_a_mouse() {
    let mut test =
        Test::new("stty raw -echo; echo ok; dd bs=1 count=18 2>/dev/null | od -An -c; read a");
    test.wait_for("ok");
    test.send("!mode 0 tty2 mouse=click sgr-mouse");
    let out = test.send("!pointerdown 0 term2 x=28 y=48 button=0");
    assert!(!out.contains(".select"), "{out}");
    test.send("!pointermove 0 term2 x=58 y=48 !pointerup 0 term2 x=58 y=48 button=0");
    let text: String = test.wait_for("m").split_whitespace().collect();
    assert_eq!(text, "033[<0;3;3M033[<0;6;3m");
    let out = test.send("!pointerdown 1 term2 x=28 y=48 button=0 mod-shift");
    has_all(&out, &[".extend tty2"]);
    test.send("!pointerup 1 term2 x=28 y=48 button=0 mod-shift");
    // Without that, the wheel scrolls.
    test.send("!mode 1 tty2");
    let out = test.send("!scroll 0 term2 x=28 y=48 delta-y=40");
    has_all(&out, &[".scroll tty2 lines=6"]);
}

#[test]
fn windows_and_tabs() {
    let mut test = Test::new("sleep 100");
    test.send("+key-bindings s:k style=mac");
    let out = test.send("!keydown 0 term2 key=t mod-meta");
    has_all(
        &out,
        &[
            "+tty tty3 interactive",
            "+tab tab1-3 ",
            "active=tab1-3 order=\"tab1-2 tab1-3\"",
            ".focus term3",
        ],
    );
    let out = test.send("!keydown 1 term3 key=\"{\" mod-meta mod-shift");
    has_all(&out, &[".focus term2", "active=tab1-2"]);
    // Something runs in this one.
    let out = test.send("!close 0 w1");
    has_all(&out, &["+alert ask1", "“sh” is running"]);
    assert!(
        test.send("!press 1 ask1 button=cancel")
            .contains("-alert ask1")
    );
    // Not in this one, as it has never started.
    let out = test.send("!close 0 tab1-3");
    has_all(&out, &["-tab tab1-3", "active=tab1-2 order=tab1-2 "]);
    let out = test.send("!quit 0 main");
    has_all(&out, &["+alert ask1", "!ack quit 0 handled=true"]);
    assert!(!test.terminal.has_ended);
    test.send("!press 2 ask1 button=yes");
    assert!(test.terminal.has_ended);
}

#[test]
fn tabs_go_to_other_windows() {
    let mut test = Test::new("echo ok; read x; echo got $x; sleep 100");
    test.wait_for("ok");
    // The only tab stays where it is.
    assert!(!test.send("!detach 0 tab1-2").contains("+app-window"));
    test.send("!new 0 tabs1");
    let out = test.send("!move 0 tab1-3 index=0 order=\"tab1-3 tab1-2\"");
    has_all(&out, &["order=\"tab1-3 tab1-2\""]);
    let out = test.send("!detach 1 tab1-2 x=300 y=220 seat=c:s");
    has_all(
        &out,
        &[
            "+app-window w4",
            "x=200 y=200",
            "+tab tab4-2",
            "+view term2",
            "-tab tab1-2",
            "active=tab1-3 order=tab1-3 ",
            ".focus term2 seat=c:s",
        ],
    );
    let place = |part: &str| out.find(part).unwrap();
    assert!(place("+view term2") < place("-tab tab1-2"));
    // What runs in it goes on, and nothing in it is made again.
    assert!(!out.contains("tty2"), "{out}");
    test.send("!textinput 0 term2 text=\"a\\nb\"");
    test.wait_for("got a");
    // Back again, and its window goes.
    let out = test.send("!attach 0 tabs1 tab=tab4-2 index=1");
    has_all(&out, &["+tab tab1-2", "-app-window w4"]);
    has_all(&out, &["active=tab1-2 order=\"tab1-3 tab1-2\""]);
    assert_eq!(test.terminal.windows.len(), 1);
    assert_eq!(test.terminal.sessions.len(), 2);
}

#[test]
fn all_tabs_at_once() {
    let mut test = Test::new("sleep 100");
    test.send("!new 0 tabs1");
    let out = test.send("!keydown 0 term3 key=\"|\" mod-ctrl mod-shift");
    has_all(&out, &[".overview tabs1", "handled=true"]);
    // The field to search in has the focus.
    test.send("!overview 0 tabs1 open");
    assert!(!test.send("!close 0 tab1-3").contains(".focus"));
    let out = test.send("!new 1 tabs1");
    has_all(&out, &["+tab tab1-4", ".overview tabs1"]);
    has_all(&test.send("!overview 1 tabs1"), &[".focus term4"]);
}

#[test]
fn programs_that_others_start() {
    let mut test = Test::new("exit 0");
    test.wait_for("nothing");
    has_all(&(test.take)(), &["-app-window w1"]);
    let out = test.send("!run 0 main command=\"sh -c 'exit 4'\" folder=/usr");
    has_all(&out, &["+app-window w3", "handled=true"]);
    test.send("!grid 0 tty4 cols=80 rows=24 cell-width=10 cell-height=20");
    test.wait_for("nothing");
    // It says so if it didn't work.
    let out = (test.take)();
    has_all(&out, &["?write"]);
    assert!(!out.contains("-app-window"), "{out}");
    has_all(&test.send("!keydown 0 term4 key=a"), &["-app-window w3"]);
    let out = test.send("!activate 0 main !activate 1 main");
    has_all(&out, &["+app-window w5", "!ack activate 1 handled=false"]);
}

#[test]
fn consoles_of_others() {
    let mut test = Test::new("sleep 100");
    let show = "!console 0 main process=orchestrator:app-w app=apps:w name=Wine";
    let out = test.send(show);
    has_all(
        &out,
        &[
            "+app-window w3",
            "unlisted",
            "+console console4 process=orchestrator:app-w app=apps:w",
            "Wine – Console",
        ],
    );
    let out = test.send("!grid 0 tty4 cols=80 rows=24 cell-width=10 cell-height=20");
    has_all(
        &out,
        &[".size orchestrator:session process=orchestrator:app-w cols=80 rows=24"],
    );
    has_all(
        &out,
        &["?output 0 orchestrator:session process=orchestrator:app-w from=0"],
    );
    let out = test.send(".output 0 data=\"YQ==\" next=1");
    has_all(&out, &["?write 1 tty4 data=\"YQ==\""]);
    has_all(
        &test.send(".write 1"),
        &["?output 2 orchestrator:session process=orchestrator:app-w from=1"],
    );
    let out = test.send("!textinput 0 term4 text=a");
    has_all(
        &out,
        &[".type orchestrator:session process=orchestrator:app-w data=\"YQ==\""],
    );
    // Hiding it doesn't end anything, or ask whether to.
    let out = test.send(show);
    has_all(&out, &["-console console4", "-app-window w3"]);
    test.send(show);
    test.send("!grid 0 tty6 cols=80 rows=24 cell-width=10 cell-height=20");
    // Those of our apps can only be read.
    test.send(".output 3 data=\"YQ==\" next=1 read-only");
    assert!(!test.send("!textinput 1 term6 text=a").contains(".type"));
    test.send(".write 4");
    let out = test.send(".output 5 ended=\"signal 9\"");
    has_all(&out, &["?write"]);
    has_all(&test.send("!keydown 0 term6 key=a"), &["-app-window w5"]);
    assert!(!test.terminal.has_ended);
}

#[test]
fn words_of_the_command_line() {
    let of = |words: &str| programs(words.split_whitespace().map(str::to_owned).collect());
    assert_eq!(of(""), [Program::default()]);
    assert_eq!(of("/usr /etc").len(), 2);
    let [program] = &of("--folder /usr -e htop -e x")[..] else {
        panic!("it is one");
    };
    assert_eq!(program.command, ["htop", "-e", "x"]);
    assert_eq!(program.folder, Some("/usr".into()));
}

#[test]
fn keys_of_the_menus() {
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let both = Mods {
        shift: true,
        ..ctrl
    };
    let command = Mods {
        meta: true,
        ..Mods::default()
    };
    assert_eq!(shortcut("c", ctrl, KeyStyle::Pc), None);
    assert_eq!(shortcut("C", both, KeyStyle::Pc), Some("copy"));
    assert_eq!(shortcut("PageUp", ctrl, KeyStyle::Pc), Some("previous"));
    assert_eq!(shortcut("+", both, KeyStyle::Pc), Some("larger"));
    assert_eq!(shortcut("c", command, KeyStyle::Mac), Some("copy"));
    assert_eq!(shortcut("c", ctrl, KeyStyle::Mac), None);
}

#[test]
fn how_far_programs_are() {
    let mut t = Test::new("sleep 5");
    let out = t.send("!progress 0 tty2 state=running value=40");
    assert!(
        out.contains("+task task2 ") && out.contains("progress=40"),
        "{out}"
    );
    let out = t.send("!cancel 0 task2");
    assert!(out.contains("-task task2"), "{out}");
    t.send("!progress 1 tty2 state=running");
    let out = t.send("!progress 2 tty2 state=none");
    assert!(out.contains("-task task2"), "{out}");
}

#[test]
fn settings() {
    let mut t = Test::new("sleep 5");
    t.send("!new 0 tabs1");
    let out = t.send("!keydown 0 term2 key=\",\" mod-ctrl seat=c:s");
    has_all(
        &out,
        &[
            "+app-window preferences",
            "title=\"Terminal Settings\"",
            "+font-well preference-in-font-family family=\"\" size=14",
            "category=monospace",
        ],
    );

    // All tabs get it, also those that aren't in front.
    let out = t.send("!change 0 preference-in-font-family family=\"Fira Code\" size=14");
    has_all(&out, &["@tty tty2 ", "@tty tty3 ", "Fira Code"]);
    let out = t.send("!activate 0 do1-larger");
    has_all(&out, &[".set preference-font-size value=15"]);
    assert_eq!(out.matches(" font-size=15").count(), 2, "{out}");
    let out = t.send("!change 1 preference-font-family value=\"\"");
    assert_eq!(out.matches("~font-family").count(), 2, "{out}");

    // They stay until the last window is closed, which is at once if nobody wants to be asked.
    t.send("!change 2 preference-confirm value=false");
    let out = t.send("!close 0 w1");
    has_all(&out, &["-app-window preferences", "-app-window w1"]);
}

#[test]
fn another_shell() {
    let mut t = Test::new("sleep 5");
    t.send("!change 0 preference-shell value=\"sh -c 'echo mine; exit 3'\"");
    has_all(&t.send("!new 0 tabs1"), &["label=sh"]);
    t.send("!grid 0 tty3 cols=80 rows=24 cell-width=10 cell-height=20");
    t.wait_for("mine");
}

#[test]
fn keys_of_a_phone() {
    let mut test =
        Test::new("stty raw -echo; echo ok; dd bs=1 count=6 2>/dev/null | od -An -c; read x");
    test.wait_for("ok");
    let out = test.send("+appearance settings:look device=phone");
    has_all(
        &out,
        &["+toolbar top1", "+view key1-esc", "decorations=overlay"],
    );
    test.send("!pointerdown 0 key1-esc button=0 !pointerdown 1 key1-pipe button=0");
    let out = test.send("!pointerdown 2 key1-ctrl button=0");
    has_all(&out, &["bg-white"]);
    // It is for one key only.
    test.send("!textinput 0 term2 text=c !textinput 1 term2 text=c");
    test.send("!pointerdown 3 key1-ctrl button=0 !keydown 0 term2 key=d");
    test.send("!pointerdown 4 key1-slash button=0");
    let text = test.wait_for("/");
    let text: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(text, ["033", "|", "003", "c", "004", "/"]);
    let out = test.send("@appearance settings:look ~device");
    has_all(&out, &["-toolbar top1", "-view keys1"]);
}

#[test]
fn each_window_has_its_device() {
    let mut test = Test::new("read x");
    let out = test.send("!configure 0 w1 width=390 height=844 device=phone");
    has_all(&out, &["+toolbar top1", "+view key1-esc"]);
    // Handed over to a monitor
    let out = test.send("!configure 1 w1 width=900 height=600");
    has_all(&out, &["-toolbar top1", "-view keys1"]);
    // It doesn't matter what the main screen is then.
    let out = test.send("+appearance settings:look device=phone");
    assert!(!out.contains("+toolbar"), "{out}");
}

#[test]
fn a_finger_scrolls_by_lines() {
    let mut test = Test::new("read x");
    test.send("+appearance settings:look device=phone");
    test.send("!pointerdown 0 term2 x=20 y=20 button=0 !pointercancel 0 term2");
    let out = test.send("!scroll 0 term2 x=20 y=20 delta-y=40 phase=move");
    has_all(&out, &[".scroll tty2 lines=2"]);
    let out = test.send("!pointermove 0 term2 x=20 y=60");
    assert!(!out.contains(".extend"), "{out}");
}

/// With a device whose terminal is `term4` of the window `w3`
fn on_a_device(test: &mut Test) -> String {
    test.send(
        "+linked-device devices:lap name=Laptop kind=laptop own state=online services=shell
         +remote-computer remote:c-lap computer=lap name=Laptop device=lap state=off",
    );
    let mut out = test.send("!activate 0 do1-on-lap seat=c:s");
    out += &test.send("!grid 1 tty4 cols=80 rows=24 cell-width=10 cell-height=20");
    out
}

/// What was shown in terminals
fn shown(out: &str) -> String {
    let all = out.split("data=").skip(1).filter_map(|d| {
        let end = |c: char| !c.is_ascii_alphanumeric() && !"+/=".contains(c);
        let data = d.trim_start_matches('"').split(end).next()?;
        BASE64.decode(data).ok()
    });
    all.map(|d| String::from_utf8_lossy(&d).into_owned())
        .collect()
}

#[track_caller]
fn number_of(out: &str, kind: &str) -> String {
    let rest = out.split(&format!("?{kind} ")).nth(1);
    let rest = rest.unwrap_or_else(|| panic!("no {kind} in {out}"));
    rest.split(' ').next().unwrap().to_owned()
}

#[test]
fn devices_in_the_menu() {
    let mut test = Test::new("read a");
    let out = test.send(
        "+linked-device devices:me name=Me own this state=online services=shell
         +linked-device devices:off name=Off own state=offline services=shell
         +linked-device devices:ph name=Phone own state=online services=send",
    );
    assert!(!out.contains("menu-item"), "{out}");
    let out = test.send("+linked-device devices:lap name=Laptop own state=online services=shell");
    has_all(
        &out,
        &[
            "label=\"New Window On\"",
            "+menu-item do1-on-lap label=Laptop",
        ],
    );
    assert!(!out.contains("on-me") && !out.contains("on-off"), "{out}");
    let out = test.send("@linked-device devices:lap state=offline");
    has_all(&out, &["-menu-item on1"]);
    assert!(!out.contains("New Window On"), "{out}");
}

#[test]
fn a_shell_on_a_device() {
    let mut test = Test::new("read a");
    let out = on_a_device(&mut test);
    has_all(&out, &["label=Laptop", "laptopcomputer", " remote:c-lap"]);
    assert!(shown(&out).contains("Connecting to “Laptop”…"), "{out}");
    let seq = number_of(&out, "reach");
    let ask = "@remote-computer remote:c-lap asking";
    assert!(shown(&test.send(ask)).contains("Allow access on “Laptop”"));
    // Only once
    assert!(!shown(&test.send(ask)).contains("Allow"));

    let out = test.send(&format!(
        ".reach {seq} error=failed message=\"“Laptop” is offline.\""
    ));
    let text = shown(&out);
    has_all(
        &text,
        &["“Laptop” is offline.", "Press Return to reconnect."],
    );
    // Whoever was typing doesn't lose what is there.
    let out = test.send("!keydown 0 term4 key=l text=l");
    assert!(
        !out.contains("-app-window") && !out.contains("?reach"),
        "{out}"
    );
    let out = test.send("!keydown 1 term4 key=Enter");
    let seq = number_of(&out, "reach");
    // Nothing else than what was agreed on is started.
    let out = test.send(&format!(".reach {seq} config=/x host=\"-oProxyCommand=y\""));
    assert!(shown(&out).contains("Couldn’t connect"), "{out}");

    let out = test.send("!title 0 tty4 title=\"ana: ~\"");
    has_all(&out, &["@tab tab3-4 label=\"Laptop – ana: ~\""]);
}

#[test]
fn a_device_that_is_not_known_yet() {
    let mut test = Test::new("read a");
    let out = test.send("!open 0 main url=byo-device:ana");
    has_all(&out, &["+app-window w3 ", "handled=true"]);
    let out = test.send("!grid 1 tty4 cols=80 rows=24 cell-width=10 cell-height=20");
    has_all(&out, &[" remote:all device=ana"]);
    let seq = number_of(&out, "add");
    let out = test.send("+linked-device devices:ana name=Desk kind=server person=p state=online");
    has_all(&out, &["@tab tab3-4 label=Desk", "server.rack"]);
    let out = test.send(&format!(".add {seq} computer=desk"));
    assert!(!out.contains("?reach"), "{out}");
    let out = test.send("+remote-computer remote:c-desk computer=desk device=ana state=off");
    has_all(&out, &["?reach ", " remote:c-desk"]);

    let out = test.send("!open 1 main url=\"byo-device:-x\"");
    has_all(&out, &["handled=false"]);
}

#[test]
fn addresses_of_devices() {
    let of = |word: &str| programs(vec![word.to_owned()]).remove(0);
    let there = of("byo-device:lap").there.unwrap();
    assert_eq!(there.id, "lap");
    let wrong = of("byo-device:../x");
    assert!(wrong.folder.is_none() && wrong.command.is_empty());
    assert_eq!(wrong.there.unwrap().id, "");
}

#[test]
fn a_lost_connection() {
    let mut test = Test::new("read a");
    on_a_device(&mut test);
    let program = Program {
        command: ["sh", "-c", "exit 255"].map(str::to_owned).to_vec(),
        ..Program::default()
    };
    let size = test.terminal.sessions[&4].size.unwrap();
    test.terminal.start(4, &program, size, Instant::now());
    test.wait_for("never");
    let text = shown(&(test.take)());
    has_all(&text, &["Connection to “Laptop” lost.", "Press Return"]);
    assert!(test.terminal.sessions.contains_key(&4));
}
