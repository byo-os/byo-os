//! Opens the bar of `byo-capture`, for those who look for an app instead of a key.
//!
//! It can't see the screen itself, and ends as soon as the bar is there.

use std::io;
use std::sync::mpsc;
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::tr;

const APP: &str = "org.byo.Screenshot";

const MODES: [&str; 5] = ["screen", "window", "area", "record-screen", "record-area"];

// Not translated, as it is for the terminal
const HELP: &str = "byo-screenshot [screen | window | area | record-screen | record-area]

Opens the bar for pictures and videos of the screen, with what was used last if nothing is said.";

/// The orchestrator says what there is right after the start.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long people have to read that something is missing
const READING: Duration = Duration::from_secs(10);

/// Ask for the bar, if this says who has it.
fn show(command: &Command, mode: Option<&str>, out: &SharedOut) -> bool {
    let Command::Upsert { kind, id, .. } = command else {
        return false;
    };
    if kind != "capture-tool" {
        return false;
    }
    let props: Vec<Prop> = mode.map(|m| val("mode", m)).into_iter().collect();
    out.batch(|em| em.message("show", id, &props));
    true
}

fn missing(out: &SharedOut) {
    let props = [
        val("app", tr!("Screenshot")),
        val("app-id", APP),
        val("icon", "dialog-warning"),
        val("summary", tr!("Screenshots aren’t available")),
        val("body", tr!("byo-capture isn’t running.")),
    ];
    out.batch(|em| em.upsert("notification", "missing", &props));
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mode = std::env::args().nth(1);
    if mode.as_deref().is_some_and(|m| !MODES.contains(&m)) {
        eprintln!("{HELP}");
        std::process::exit(2);
    }
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    out.batch(|em| em.observe("capture-tool"));
    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || byo_kit::input::read(|all| drop(sender.send(all))));
    while let Ok(all) = commands.recv_timeout(PATIENCE) {
        if all.iter().any(|c| show(c, mode.as_deref(), &out)) {
            return;
        }
    }
    missing(&out);
    // It is gone with us.
    std::thread::sleep(READING);
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo_kit::out::test_out;

    use super::*;

    #[test]
    fn it_asks_whoever_has_the_bar() {
        let (out, take) = test_out();
        let ask = |text: &str, mode| show(&parse(text).unwrap()[0], mode, &out);
        assert!(!ask("+view capture:x", None));
        assert!(ask("+capture-tool capture:capture", Some("area")));
        assert!(take().contains(".show capture:capture mode=area"));
        assert!(ask("+capture-tool capture:capture", None));
        assert!(!take().contains("mode="));
    }

    #[test]
    fn the_file_for_launchers_has_all_modes() {
        let file = include_str!("../byo-screenshot.desktop");
        for mode in MODES {
            assert!(
                file.contains(&format!("Exec=byo-screenshot {mode}\n")),
                "{mode}"
            );
        }
    }
}
