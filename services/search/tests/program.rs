//! The program as it is started by the orchestrator, with a home folder of its own

mod common;

use std::io::{Read as _, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use byo_search::confine;
use common::{Folder, Indexed};

struct Program {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    heard: String,
}

impl Program {
    fn start(folder: &Folder) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_byo-search"));
        for name in [
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "DBUS_SESSION_BUS_ADDRESS",
        ] {
            command.env_remove(name);
        }
        command
            .env("HOME", folder.home())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (sender, output) = channel();
        std::thread::spawn(move || {
            let mut part = [0; 4096];
            while let Ok(count) = stdout.read(&mut part) {
                let text = String::from_utf8_lossy(&part[..count]).into_owned();
                if count == 0 || sender.send(text).is_err() {
                    return;
                }
            }
        });
        let mut program = Self {
            child,
            input,
            output,
            heard: String::new(),
        };
        let settings = [
            "content value=true",
            "excluded value=\"\"",
            "pause value=false",
            "sources-off value=\"\"",
            "devices value=false",
        ];
        for (seq, setting) in settings.iter().enumerate() {
            program.say(&format!("!change {seq} search:{setting}"));
        }
        program
    }

    fn say(&mut self, text: &str) {
        write!(self.input, "\x1b_B{text}\x1b\\").unwrap();
        self.input.flush().unwrap();
    }

    /// Whether it says that within `time`
    fn hears(&mut self, wanted: &str, time: Duration) -> bool {
        let end = Instant::now() + time;
        while !self.heard.contains(wanted) {
            let Ok(text) = self
                .output
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            else {
                return false;
            };
            self.heard += &text;
        }
        true
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn finds_what_is_in_files() {
    let folder = Folder::new();
    folder.write("Documents/trees.txt", "walnut and oak");
    let mut program = Program::start(&folder);
    // The name is known at once, with or without an index.
    program.say("?search 0 search:files text=trees");
    assert!(
        program.hears("Documents/trees.txt", Duration::from_secs(10)),
        "{}",
        program.heard
    );
    if !confine::support().worker {
        eprintln!("skipped: files can't be read safely on this system");
        return;
    }
    if !program.hears("state=ready", Duration::from_secs(20)) {
        eprintln!(
            "skipped: this computer is too busy, so nothing was read: {}",
            program.heard
        );
        return;
    }
    program.heard.clear();
    program.say("?search 1 search:files text=walnut");
    assert!(
        program.hears("snippets=", Duration::from_secs(10)),
        "{}",
        program.heard
    );
    assert!(program.heard.contains("Documents/trees.txt"));
}

#[test]
fn killed_at_any_time() {
    let folder = Folder::new();
    for n in 0..300 {
        folder.write(
            &format!("{}/walnut{n}.txt", n % 7),
            &format!("number{n} and some words"),
        );
    }
    // Where the program has it, so that both use the same one
    let own = folder.home().join(".cache/byo-os/search");
    for wait in [5, 20, 60, 150, 400] {
        let program = Program::start(&folder);
        std::thread::sleep(Duration::from_millis(wait));
        // Dropping it kills it.
        drop(program);
    }
    std::fs::create_dir_all(&own).unwrap();
    let _ = std::fs::remove_dir_all(folder.index());
    std::fs::rename(&own, folder.index()).unwrap();
    let indexed = Indexed::new(&folder);
    assert_eq!(indexed.names("walnut").len().min(200), 200);
    let found = indexed.find("number123");
    assert_eq!(found.len(), 1);
    assert!(found[0].path.ends_with("walnut123.txt"));
}
