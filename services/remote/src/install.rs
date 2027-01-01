//! Puts the helper on another computer. It is one from next to our programs, or built here, or built there, whatever works first.
//!
//! What runs there are the scripts below, which have nothing in them that isn't from us. What the other computer says is only
//! compared with what we know, or shown to people.

use std::process::Command;
use std::time::Duration;

use byo_remote_helper::VERSION;

use crate::connection::{self, Helper};
use crate::making::{Here, LONG, PROGRAM, SOURCE};
use crate::ssh::{self, PATHS};
use crate::target::Target;
use crate::work::{Ask, End, Input, Said, Step, Work};
use byo_kit::tr;

/// Where it goes, and where its source is while it is built there
const TO: &str = "${HOME:?}/.local/bin";
const SOURCE_THERE: &str = "${HOME:?}/.cache/byo-remote-helper";

/// How long the other computer has for an answer, and for a copy of the helper
const SHORT: Duration = Duration::from_secs(60);
const COPY: Duration = Duration::from_secs(20 * 60);

/// What our scripts end with
const NO_FOLDER: i32 = 3;
/// What `ssh` ends with if it is its own fault
const LOST: i32 = 255;

const HAS_CARGO: &str = "byo-remote-cargo";

/// What people have allowed so far
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Agreed {
    /// Getting what Rust needs for another system
    pub to_add: bool,
    /// Building it on the other computer
    pub to_build_there: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done(Helper),
    /// Someone has to agree first. Then it begins again, with that.
    Ask(Ask),
    Stopped,
    /// Why, for people, and what programs have written
    Failed(String, String),
}

/// Another computer: how to run a line for its shell
pub struct There<'a> {
    pub run: &'a dyn Fn(&str) -> Command,
    pub work: &'a Work<'a>,
}

pub fn install(here: &Here, there: &There, agreed: Agreed) -> Outcome {
    let outcome = match there.install(here, agreed) {
        Ok(helper) => return Outcome::Done(helper),
        Err(End::Ask(ask)) => Outcome::Ask(ask),
        Err(End::Stopped) => Outcome::Stopped,
        Err(End::Failed(why)) => Outcome::Failed(why, there.work.log()),
    };
    // Nothing stays there that isn't of use.
    let rest = format!("rm -f \"{TO}/{PROGRAM}.new\"");
    there.work.clean_up(there.command(&rest));
    outcome
}

impl There<'_> {
    fn command(&self, script: &str) -> Command {
        (self.run)(&ssh::script(script))
    }

    fn ask(&self, script: &str, input: Input, limit: Duration) -> Result<Said, End> {
        let said = self.work.run(self.command(script), input, limit)?;
        match said.code {
            Some(LOST) => Err(End::Failed(tr!("The connection was lost.").into())),
            None => Err(End::Failed(
                tr!("The other computer isn’t responding.").into(),
            )),
            Some(_) => Ok(said),
        }
    }

    fn install(&self, here: &Here, agreed: Agreed) -> Result<Helper, End> {
        self.work.step(Step::Looking);
        let mut why = String::new();
        // Whoever has agreed to that has heard why it doesn't work here.
        if !agreed.to_build_there {
            let system = self.ask(ssh::SYSTEM, Input::Nothing, SHORT)?.text;
            match Target::of(&system) {
                Some(target) => {
                    if self.from_here(here, target, agreed.to_add, &mut why)? {
                        return self.see();
                    }
                }
                None => {
                    let system = system.lines().last().unwrap_or_default().trim();
                    let system = byo_kit::out::clean(system, 60);
                    why = match system.is_empty() {
                        true => tr!("The other computer doesn’t say which system it has.").into(),
                        false => tr!("The helper can’t be built here for “{system}”.", system),
                    };
                }
            }
        }
        if !self.has_cargo()? {
            return Err(End::Failed(tr!(
                "{why} It can’t be built on the other computer either, as Rust isn’t installed there.",
                why
            )));
        }
        if !agreed.to_build_there {
            return Err(End::Ask(Ask::BuildThere(why)));
        }
        let result = self.build();
        let rest = format!("rm -rf \"{SOURCE_THERE}\"");
        self.work.clean_up(self.command(&rest));
        result?;
        match self.accept()? {
            true => self.see(),
            false => Err(End::Failed(
                tr!("The helper was built on the other computer, but it doesn’t run there.").into(),
            )),
        }
    }

    /// Take one that is on this computer, or that can be built here. If there is none that runs there, `why` says so.
    fn from_here(
        &self,
        here: &Here,
        target: &'static Target,
        may_add: bool,
        why: &mut String,
    ) -> Result<bool, End> {
        // These have been tried before someone was asked.
        if !may_add {
            for path in here.next_to_us(target) {
                if let Ok(data) = std::fs::read(&path)
                    && self.put(data)?
                {
                    return Ok(true);
                }
                self.work
                    .note(&format!("{} doesn’t run there.", path.display()));
            }
        }
        let path = match here.make(target, may_add, self.work) {
            Ok(path) => path,
            Err(End::Failed(text)) => {
                self.work.note(&text);
                *why = text;
                return Ok(false);
            }
            Err(end) => return Err(end),
        };
        let data = std::fs::read(path);
        let data =
            data.map_err(|e| End::Failed(tr!("The helper couldn’t be read: {error}.", error = e)))?;
        let runs = self.put(data)?;
        if !runs {
            *why = tr!(
                "The helper for {system} doesn’t run on the other computer.",
                system = target.shown()
            );
        }
        Ok(runs)
    }

    /// Copy a program there, and take it if it is right.
    fn put(&self, data: Vec<u8>) -> Result<bool, End> {
        let size = data.len();
        let new = format!("{TO}/{PROGRAM}.new");
        // An older one that is left there could be running, and couldn't be written to.
        let script = format!(
            "mkdir -p \"{TO}\" && rm -f \"{new}\" || exit {NO_FOLDER}; \
             cat >\"{new}\" && chmod 755 \"{new}\" && wc -c <\"{new}\""
        );
        self.work.step(Step::Copying(0, size as u64));
        let said = self.ask(&script, Input::Data(data), COPY)?;
        if said.code == Some(NO_FOLDER) {
            return Err(no_folder());
        }
        let count = said.text.split_whitespace().last();
        if !said.is_fine() || count != Some(&*size.to_string()) {
            return Err(End::Failed(
                tr!("The helper couldn’t be copied. Make sure that there is enough space on the other computer.").into(),
            ));
        }
        self.accept()
    }

    /// Run the new one, and have it take the place of an older one only if it answers as it should.
    fn accept(&self) -> Result<bool, End> {
        let script = format!("\"{TO}/{PROGRAM}.new\" --version");
        let said = self.ask(&script, Input::Nothing, SHORT)?;
        let wanted = format!("{PROGRAM} {VERSION}");
        if !said.text.lines().any(|l| l == wanted) {
            return Ok(false);
        }
        // One that is running stays as it is until it ends.
        let script = format!("mv -f \"{TO}/{PROGRAM}.new\" \"{TO}/{PROGRAM}\"");
        match self.ask(&script, Input::Nothing, SHORT)?.is_fine() {
            true => Ok(true),
            false => Err(no_folder()),
        }
    }

    /// Ask it for the apps, as from now on.
    fn see(&self) -> Result<Helper, End> {
        match connection::ask_helper((self.run)(&ssh::helper(&["apps"]))) {
            Helper::There(listed) => Ok(Helper::There(listed)),
            _ => Err(End::Failed(
                tr!("The helper was copied to ~/.local/bin, but it doesn’t run there.").into(),
            )),
        }
    }

    fn has_cargo(&self) -> Result<bool, End> {
        let script = format!(
            "PATH=\"{PATHS}\"; export PATH; \
             if command -v cargo >/dev/null 2>&1; then echo {HAS_CARGO}; fi"
        );
        let said = self.ask(&script, Input::Nothing, SHORT)?;
        Ok(said.text.lines().any(|l| l == HAS_CARGO))
    }

    /// Copy the source there, and have the cargo of that computer build it for that.
    fn build(&self) -> Result<(), End> {
        self.work.step(Step::BuildingThere);
        let script = format!("rm -rf \"{SOURCE_THERE}\"; mkdir -p \"{SOURCE_THERE}/src\"");
        let said = self.ask(&script, Input::Nothing, SHORT)?;
        let not_copied =
            || End::Failed(tr!("The source couldn’t be copied to the other computer.").into());
        if !said.is_fine() {
            return Err(not_copied());
        }
        for (name, content) in SOURCE {
            let script = format!("cat >\"{SOURCE_THERE}/{name}\"");
            let copy = self.command(&script);
            // It is so small that nobody has to hear how far it is.
            let quiet = Work::new(self.work.stop.clone(), &|_| ());
            let said = quiet.run(copy, Input::Data(content.into()), SHORT)?;
            if !said.is_fine() {
                self.work.note(&quiet.log());
                return Err(not_copied());
            }
        }
        let said = self.ask(&build_script(), Input::Open, LONG)?;
        match said.code {
            Some(0) => Ok(()),
            Some(NO_FOLDER) => Err(no_folder()),
            _ => Err(End::Failed(
                tr!("The helper couldn’t be built on the other computer.").into(),
            )),
        }
    }
}

fn no_folder() -> End {
    End::Failed(tr!("The other computer doesn’t allow files in ~/.local/bin.").into())
}

/// Builds the helper there. Nobody tells it to stop if the connection ends, so it waits for the end of its input meanwhile.
fn build_script() -> String {
    format!(
        "PATH=\"{PATHS}\"; export PATH; \
         cd \"{SOURCE_THERE}\" || exit 1; \
         unset RUSTFLAGS CARGO_TARGET_DIR CARGO_BUILD_TARGET; \
         CARGO_TERM_COLOR=never RUSTUP_AUTO_INSTALL=0; export CARGO_TERM_COLOR RUSTUP_AUTO_INSTALL; \
         if command -v nice >/dev/null 2>&1; then low=\"nice -n 19\"; else low=; fi; \
         exec 3<&0; \
         $low cargo build --release --offline --target-dir target </dev/null 3<&- 2>&1 & \
         build=$!; \
         {{ cat <&3; kill \"$build\"; }} >/dev/null 2>&1 & \
         watch=$!; \
         wait \"$build\" || exit 1; \
         kill \"$watch\" 2>/dev/null; \
         mkdir -p \"{TO}\" && rm -f \"{TO}/{PROGRAM}.new\" || exit {NO_FOLDER}; \
         for file in target/release/{PROGRAM} target/*/release/{PROGRAM}; do \
         if [ -f \"$file\" ]; then \
         cp \"$file\" \"{TO}/{PROGRAM}.new\" && chmod 755 \"{TO}/{PROGRAM}.new\" || exit {NO_FOLDER}; \
         exit 0; \
         fi; \
         done; \
         exit 1"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::making::tests::{self as making, helper, program};
    use crate::work::Stop;
    use std::cell::RefCell;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    /// Two computers in one folder. `ssh` is a shell of this one, with another home folder and only a few programs.
    struct Test {
        root: PathBuf,
        here: Here,
        steps: RefCell<Vec<Step>>,
        stop: Stop,
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    impl Test {
        /// `uname` is what the other computer says about itself.
        fn new(name: &str, uname: &str) -> Self {
            let (root, here) = making::here(&format!("install-{name}"));
            let bin = root.join("there/bin");
            program(&bin.join("uname"), &format!("#!/bin/sh\necho '{uname}'\n"));
            for name in [
                "sh", "cat", "chmod", "cp", "env", "grep", "mkdir", "mv", "nice", "rm", "sleep",
                "wc",
            ] {
                let folders = ["/bin", "/usr/bin"].map(|f| Path::new(f).join(name));
                let found = folders.iter().find(|p| p.exists()).unwrap();
                symlink(found, bin.join(name)).unwrap();
            }
            fs::create_dir_all(root.join("there/home")).unwrap();
            Self {
                root,
                here,
                steps: RefCell::default(),
                stop: Stop::default(),
            }
        }

        fn home(&self, path: &str) -> PathBuf {
            self.root.join("there/home").join(path)
        }

        fn install(&self, agreed: Agreed) -> Outcome {
            let run = |line: &str| {
                // What this computer has in its own folders doesn't count.
                let line = line.replace(":/usr/local/bin:/opt/homebrew/bin:/usr/lib/byo-os", "");
                let mut command = Command::new("/bin/sh");
                command
                    .args(["-c", &line])
                    .env_clear()
                    .env("HOME", self.home(""))
                    .env("PATH", self.root.join("there/bin"));
                command
            };
            let tell = |step| self.steps.borrow_mut().push(step);
            let work = Work::new(self.stop.clone(), &tell);
            let there = There {
                run: &run,
                work: &work,
            };
            install(&self.here, &there, agreed)
        }

        fn installed(&self) -> Option<String> {
            fs::read_to_string(self.home(".local/bin/byo-remote-helper")).ok()
        }

        #[track_caller]
        fn has_only_the_helper(&self) {
            let files = fs::read_dir(self.home(".local/bin")).unwrap().flatten();
            let names: Vec<_> = files.map(|f| f.file_name()).collect();
            assert_eq!(names, [PROGRAM]);
            assert!(!self.home(".cache/byo-remote-helper").exists());
        }
    }

    const ARM: &str = "Linux aarch64";
    const TRIPLE: &str = "aarch64-unknown-linux-musl";
    const NOTHING: Agreed = Agreed {
        to_add: false,
        to_build_there: false,
    };

    fn is_done(outcome: &Outcome) -> bool {
        matches!(outcome, Outcome::Done(Helper::There(_)))
    }

    #[track_caller]
    fn why(outcome: Outcome) -> (String, String) {
        match outcome {
            Outcome::Failed(why, log) => (why, log),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn one_next_to_our_programs() {
        let test = Test::new("next", ARM);
        let ours = format!("{}# ours\n", helper(VERSION));
        program(
            &test.here.programs.join("byo-remote-helper-linux-aarch64"),
            &ours,
        );
        // One of another version is there already.
        program(
            &test.home(".local/bin/byo-remote-helper"),
            &helper(VERSION + 1),
        );
        let outcome = test.install(NOTHING);
        assert!(is_done(&outcome), "{outcome:?}");
        assert_eq!(test.installed(), Some(ours.clone()));
        test.has_only_the_helper();
        let size = ours.len() as u64;
        assert!(test.steps.borrow().contains(&Step::Copying(size, size)));
    }

    #[test]
    fn one_that_is_built_here() {
        let test = Test::new("here", ARM);
        // This one is too old, so it isn't taken.
        program(
            &test.here.programs.join("byo-remote-helper-linux-aarch64"),
            &helper(VERSION + 1),
        );
        making::with_rust(&test.root, &[], true, &helper(VERSION));
        let Outcome::Ask(Ask::AddTarget(target)) = test.install(NOTHING) else {
            panic!("nobody was asked");
        };
        assert_eq!(target.triple, TRIPLE);
        assert_eq!(test.installed(), None);
        let agreed = Agreed {
            to_add: true,
            ..NOTHING
        };
        let outcome = test.install(agreed);
        assert!(is_done(&outcome), "{outcome:?}");
        assert_eq!(test.installed(), Some(helper(VERSION)));
        test.has_only_the_helper();
        for step in [Step::Adding(target), Step::Building(target)] {
            assert!(test.steps.borrow().contains(&step), "no {step:?}");
        }
    }

    #[test]
    fn one_that_is_built_there() {
        let test = Test::new("there", "FreeBSD amd64");
        making::cargo(&test.home(".cargo/bin"), &helper(VERSION));
        let Outcome::Ask(Ask::BuildThere(why)) = test.install(NOTHING) else {
            panic!("nobody was asked");
        };
        assert!(why.contains("FreeBSD amd64"), "{why}");
        assert!(!test.home(".cargo/bin/cargo.log").exists());
        let agreed = Agreed {
            to_build_there: true,
            ..NOTHING
        };
        let outcome = test.install(agreed);
        assert!(is_done(&outcome), "{outcome:?}");
        assert_eq!(test.installed(), Some(helper(VERSION)));
        test.has_only_the_helper();
    }

    #[test]
    fn an_old_one_stays_if_the_new_one_does_not_run() {
        let test = Test::new("stays", "FreeBSD amd64");
        let old = helper(VERSION + 1);
        program(&test.home(".local/bin/byo-remote-helper"), &old);
        making::cargo(&test.home(".cargo/bin"), "#!/bin/sh\nexit 1\n");
        let agreed = Agreed {
            to_build_there: true,
            ..NOTHING
        };
        let (text, _) = why(test.install(agreed));
        assert!(text.contains("doesn’t run there"), "{text}");
        assert_eq!(test.installed(), Some(old));
        test.has_only_the_helper();
        program(
            &test.home(".cargo/bin/cargo"),
            "#!/bin/sh\necho 'error: too old'\nexit 101\n",
        );
        let (text, log) = why(test.install(agreed));
        assert!(text.contains("couldn’t be built"), "{text}");
        assert!(log.contains("error: too old"), "{log}");
        test.has_only_the_helper();
    }

    #[test]
    fn what_is_missing() {
        let test = Test::new("missing", ARM);
        let (text, _) = why(test.install(NOTHING));
        assert!(
            text.contains("isn’t installed on this computer")
                && text.contains("isn’t installed there"),
            "{text}"
        );
        assert_eq!(test.installed(), None);
        // `.local` isn't a folder.
        fs::write(test.home(".local"), "").unwrap();
        making::with_rust(&test.root, &[TRIPLE], true, &helper(VERSION));
        let (text, _) = why(test.install(NOTHING));
        assert!(text.contains("doesn’t allow files"), "{text}");
    }

    #[test]
    fn stopping_ends_what_runs_there() {
        let test = Test::new("stop", "FreeBSD amd64");
        let mark = test.root.join("mark");
        // `exec` keeps the process that the script knows, and `sleep` ends with its signal.
        let script = format!("#!/bin/sh\necho $$ >'{}'\nexec sleep 30\n", mark.display());
        program(&test.home(".cargo/bin/cargo"), &script);
        let stop = test.stop.clone();
        let seen = mark.clone();
        let stopper = std::thread::spawn(move || {
            while !fs::read_to_string(&seen).is_ok_and(|t| t.ends_with('\n')) {
                std::thread::sleep(Duration::from_millis(10));
            }
            stop.set();
        });
        let agreed = Agreed {
            to_build_there: true,
            ..NOTHING
        };
        assert_eq!(test.install(agreed), Outcome::Stopped);
        stopper.join().unwrap();
        assert!(!test.home(".cache/byo-remote-helper").exists());
    }

    /// Without `ssh`, all would end with the shell. Here, only the end of the input says that nobody waits any more.
    #[test]
    fn a_build_ends_with_the_connection() {
        let test = Test::new("ends", "FreeBSD amd64");
        program(&test.home(".cargo/bin/cargo"), "#!/bin/sh\nexec sleep 30\n");
        fs::create_dir_all(test.home(".cache/byo-remote-helper")).unwrap();
        let start = std::time::Instant::now();
        let mut command = Command::new("/bin/sh");
        let status = command
            .args(["-c", &build_script()])
            .env("HOME", test.home(""))
            .env(
                "PATH",
                test.home(".cargo/bin").display().to_string() + ":/bin:/usr/bin",
            )
            .stdin(std::process::Stdio::null())
            .status();
        assert_eq!(status.unwrap().code(), Some(1));
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn nothing_of_others_is_in_a_command() {
        let test = Test::new("odd", "Linux $(touch \"$HOME/odd\") ;`touch \"$HOME/odd\"`");
        let (text, _) = why(test.install(NOTHING));
        assert!(text.contains("can’t be built here for"), "{text}");
        assert!(!test.home("odd").exists());
        // Some shells can't have a line break in quotes.
        assert!(!build_script().contains(['\'', '\n']));
    }
}
