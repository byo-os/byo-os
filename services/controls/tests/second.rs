//! Labels in a second language. They have a process of their own, as the language counts for all of it.

use std::io::Write;
use std::process::{Command, Stdio};

fn answers(commands: &str) -> String {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_byo-controls"))
        .env("BYO_ASSETS", assets)
        .env("LANG", "en_US.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = daemon.stdin.take().unwrap();
    for line in commands.lines() {
        write!(input, "\x1b_B {line}\x1b\\").unwrap();
    }
    drop(input);
    String::from_utf8(daemon.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn buttons_have_two_languages() {
    let out = answers(
        "+appearance settings:look second-language=ja second-language-for=\"button=none large-button=xs\"\n\
         ?expand 0 app:large kind=button label=Cancel size=lg\n\
         ?expand 1 app:usual kind=button label=Cancel\n\
         ?expand 2 app:own kind=button label=Cancel second=lg\n\
         ?expand 3 app:none kind=button label=Cancel size=lg second=none",
    );
    let of = |id: &str| {
        let start = format!("+text app_-{id}-second ");
        let line = out.lines().find(|l| l.contains(&start));
        line.unwrap_or_default().to_owned()
    };
    // Below the other one if there is space for that, and after it otherwise
    let large = of("large");
    assert!(
        large.contains("キャンセル") && large.contains("text-xs"),
        "{large}"
    );
    assert!(out.contains("skin-button flex-col"), "{out}");
    assert!(!of("usual").contains("キャンセル"));
    let own = of("own");
    assert!(
        own.contains("キャンセル") && own.contains("text-lg"),
        "{own}"
    );
    assert!(!of("none").contains("キャンセル"));
}
