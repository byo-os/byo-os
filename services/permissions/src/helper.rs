//! The program of polkit that finds out whether a password is right. It runs with all rights, talks to PAM, and tells polkit
//! itself who it was. We only pass on what PAM asks, and the answers.
//!
//! What it says is one line for each thing, such as `PAM_PROMPT_ECHO_OFF Password: `. It gets the cookie, which says what this
//! is about, and then each answer on a line of its own, never as arguments, which others could see.

use byo_kit::tr;
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;

/// Newer versions of polkit have it started by systemd.
const SOCKET: &str = "/run/polkit/agent-helper.socket";

/// Where it is in the distributions that we know
const PROGRAMS: [&str; 6] = [
    "/usr/lib/polkit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-agent-helper-1",
    "/usr/libexec/polkit-1/polkit-agent-helper-1",
    "/usr/lib/policykit-1/polkit-agent-helper-1",
    // NixOS
    "/run/wrappers/bin/polkit-agent-helper-1",
    "/usr/local/libexec/polkit-agent-helper-1",
];

/// It takes no more than this. The rest would count for the next question.
const LONGEST: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    /// It waits for an answer.
    Ask {
        text: String,
        is_secret: bool,
    },
    Tell {
        text: String,
        is_wrong: bool,
    },
    /// Nothing follows it.
    End(End),
}

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Right,
    Wrong,
    /// It didn't get as far as that.
    Broken(String),
}

/// What has to end if nobody waits for it any more
enum Running {
    Program(Arc<Mutex<Child>>),
    Socket(UnixStream),
}

/// Our side of a conversation. If this is dropped, it ends.
pub struct Talk {
    answers: Sender<Secret>,
    /// Always, except in tests
    running: Option<Running>,
}

impl Talk {
    /// Ask someone for their password. `say` is called from another thread.
    pub fn start(
        user: &str,
        cookie: &Secret,
        say: impl Fn(Say) + Send + 'static,
    ) -> io::Result<Self> {
        if Path::new(SOCKET).exists() {
            match UnixStream::connect(SOCKET) {
                Ok(stream) => {
                    let first = Zeroizing::new(format!("{user}\n{}\n", cookie.as_str()));
                    return Self::over(stream, first, say);
                }
                Err(e) => tracing::info!("the socket of polkit doesn't answer: {e}"),
            }
        }
        let program = PROGRAMS.iter().map(Path::new).find(|p| is_of_root(p));
        let program = program.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                tr!("polkit-agent-helper-1 isn’t installed, which belongs to polkit."),
            )
        })?;
        let mut command = Command::new(program);
        command.arg(user).env_clear();
        // Only for the language of what PAM asks
        for name in ["LANG", "LANGUAGE", "LC_MESSAGES"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        Self::with(command, cookie, say)
    }

    /// One where the test is the other side
    #[cfg(test)]
    pub fn fake() -> (Self, Receiver<Secret>) {
        let (answers, answered) = channel();
        let running = None;
        (Self { answers, running }, answered)
    }

    fn over(
        stream: UnixStream,
        first: Secret,
        say: impl Fn(Say) + Send + 'static,
    ) -> io::Result<Self> {
        let (from, to) = (stream.try_clone()?, stream.try_clone()?);
        let (answers, answered) = channel();
        std::thread::spawn(move || say(Say::End(converse(from, to, &first, &answered, &say))));
        Ok(Self {
            answers,
            running: Some(Running::Socket(stream)),
        })
    }

    fn with(
        mut command: Command,
        cookie: &Secret,
        say: impl Fn(Say) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Nobody knows what modules of PAM write there, and ours goes to a log.
            .stderr(Stdio::null())
            .spawn()?;
        let (to, from) = (child.stdin.take(), child.stdout.take());
        let (Some(to), Some(from)) = (to, from) else {
            return Err(io::Error::other("it can’t be talked to"));
        };
        let first = Zeroizing::new(format!("{}\n", cookie.as_str()));
        let child = Arc::new(Mutex::new(child));
        let running = Some(Running::Program(child.clone()));
        let (answers, answered) = channel();
        std::thread::spawn(move || {
            let end = converse(from, to, &first, &answered, &say);
            // It has told polkit already, so there is nothing left for it to do.
            finish(&child);
            say(Say::End(end));
            wait_for_end(&child);
        });
        Ok(Self { answers, running })
    }

    pub fn answer(&self, text: Secret) {
        // Nobody listens any more if it has just ended, which is said, too.
        drop(self.answers.send(text));
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        match self.running.take() {
            Some(Running::Program(child)) => finish(&child),
            Some(Running::Socket(stream)) => drop(stream.shutdown(Shutdown::Both)),
            None => {}
        }
    }
}

/// End it, if it hasn't ended by itself. It can be called more than once.
fn finish(child: &Mutex<Child>) {
    let mut child = child.lock().expect("nobody panics with it");
    // It may have more rights than we do. Then it ends by itself, as nobody talks to it any more.
    if let Err(e) = child.kill() {
        tracing::debug!("the program of polkit can't be ended: {e}");
    }
}

/// Nothing is left of a program only after someone has waited for it. This never has the lock for long, as `finish` wants
/// it, too.
fn wait_for_end(child: &Mutex<Child>) {
    loop {
        match child.lock().expect("nobody panics with it").try_wait() {
            Ok(None) => {}
            Ok(Some(_)) => return,
            Err(e) => return tracing::warn!("can't wait for the program of polkit: {e}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether nobody else could have put it there
fn is_of_root(path: &Path) -> bool {
    let found = std::fs::metadata(path);
    found.is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0)
}

fn converse(
    from: impl Read,
    mut to: impl Write,
    first: &Secret,
    answers: &Receiver<Secret>,
    say: &impl Fn(Say),
) -> End {
    let mut send = |text: &str| to.write_all(text.as_bytes()).and_then(|()| to.flush());
    if let Err(e) = send(first) {
        return End::Broken(e.to_string());
    }
    for line in BufReader::new(from).split(b'\n') {
        let line = match line {
            Ok(line) => plain(&line),
            Err(e) => return End::Broken(e.to_string()),
        };
        let (kind, text) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let text = text.to_owned();
        match kind {
            "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => {
                let is_secret = kind == "PAM_PROMPT_ECHO_OFF";
                say(Say::Ask { text, is_secret });
                let Ok(answer) = answers.recv() else {
                    return End::Wrong;
                };
                // It would take the rest for the answer to something else.
                if answer.len() > LONGEST || answer.contains(['\n', '\0']) {
                    return End::Wrong;
                }
                if let Err(e) = send(&answer).and_then(|()| send("\n")) {
                    return End::Broken(e.to_string());
                }
            }
            "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => {
                let is_wrong = kind == "PAM_ERROR_MSG";
                say(Say::Tell { text, is_wrong });
            }
            "SUCCESS" => return End::Right,
            "FAILURE" => return End::Wrong,
            _ => {
                return End::Broken(
                    tr!("Authentication failed: unexpected response from polkit").to_owned(),
                );
            }
        }
    }
    End::Broken(tr!("Authentication failed: polkit quit unexpectedly").to_owned())
}

/// What a line means, in which some characters are written as `\n`, `\"` or `\303`
fn plain(line: &[u8]) -> String {
    let mut out = Vec::with_capacity(line.len());
    let mut rest = line;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let digits = rest
            .iter()
            .take(3)
            .take_while(|b| (b'0'..=b'7').contains(b));
        let digits = digits.count();
        if digits > 0 {
            let value = rest[..digits]
                .iter()
                .fold(0u32, |all, b| all * 8 + u32::from(b - b'0'));
            out.push((value & 0xff) as u8);
            rest = &rest[digits..];
        } else if let Some((&byte, after)) = rest.split_first() {
            out.push(match byte {
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                other => other,
            });
            rest = after;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn secret(text: &str) -> Secret {
        Zeroizing::new(text.to_owned())
    }

    /// Something that does what the program of polkit does, but isn't as strict
    const FAKE: &str = r#"
        read -r cookie; [ "$cookie" = 7-cookie ] || { echo FAILURE; exit 1; }
        echo 'PAM_TEXT_INFO F\303\274r "root"'
        printf 'PAM_PROMPT_ECHO_OFF Password: \n'
        read -r answer
        [ "$answer" = geheim ] && echo SUCCESS || echo FAILURE
        exec sleep 60
    "#;

    fn talk(script: &str) -> (Talk, mpsc::Receiver<Say>) {
        let (sender, said) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let say = move |s| drop(sender.send(s));
        let talk = Talk::with(command, &secret("7-cookie"), say).unwrap();
        (talk, said)
    }

    fn next(said: &mpsc::Receiver<Say>) -> Say {
        said.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    #[test]
    fn right_and_wrong_passwords() {
        for (password, end) in [("geheim", End::Right), ("x", End::Wrong)] {
            let (talk, said) = talk(FAKE);
            let text = "Für \"root\"".to_owned();
            let is_wrong = false;
            assert_eq!(next(&said), Say::Tell { text, is_wrong });
            let text = "Password: ".to_owned();
            let is_secret = true;
            assert_eq!(next(&said), Say::Ask { text, is_secret });
            talk.answer(secret(password));
            assert_eq!(next(&said), Say::End(end));
        }
    }

    #[test]
    fn it_ends_with_us() {
        let (talk, said) = talk(FAKE);
        next(&said);
        next(&said);
        drop(talk);
        assert!(matches!(next(&said), Say::End(e) if e != End::Right));
        // Nor does it wait for ever if there is nobody at the other end.
        let (_talk, said) = self::talk("exit 1");
        assert!(matches!(next(&said), Say::End(End::Broken(_))));
        let (_talk, said) = self::talk("echo hello; exec sleep 60");
        assert!(matches!(next(&said), Say::End(End::Broken(_))));
    }

    #[test]
    fn an_answer_is_one_line() {
        for answer in ["geheim\nmore".to_owned(), "x".repeat(600)] {
            let (talk, said) = talk(FAKE);
            next(&said);
            next(&said);
            talk.answer(secret(&answer));
            assert_eq!(next(&said), Say::End(End::Wrong));
        }
    }

    #[test]
    fn over_a_socket() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (sender, said) = mpsc::channel();
        let say = move |s| drop(sender.send(s));
        let talk = Talk::over(ours, secret("ana\n7-cookie\n"), say).unwrap();
        let mut lines = BufReader::new(theirs.try_clone().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "ana");
        assert_eq!(lines.next().unwrap().unwrap(), "7-cookie");
        (&theirs)
            .write_all(b"PAM_PROMPT_ECHO_ON Code\\t\n")
            .unwrap();
        let text = "Code\t".to_owned();
        let is_secret = false;
        assert_eq!(next(&said), Say::Ask { text, is_secret });
        talk.answer(secret("12"));
        assert_eq!(lines.next().unwrap().unwrap(), "12");
        drop(talk);
        assert!(lines.next().is_none());
    }

    #[test]
    fn what_lines_mean() {
        assert_eq!(plain(br#"a \"b\" \\ \303\274 \n"#), "a \"b\" \\ ü \n");
        assert_eq!(plain(br"\"), "");
        assert_eq!(plain(b""), "");
        assert!(!is_of_root(Path::new("/nowhere")));
    }
}
