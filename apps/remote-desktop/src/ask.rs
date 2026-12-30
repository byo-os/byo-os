//! `ssh` runs us once more when it has a question (`SSH_ASKPASS`). That one only passes it on to the app, which shows it in the right
//! window, over a socket that nobody else can open.

use std::fs::DirBuilder;
use std::io::{self, Read, Write};
use std::net::Shutdown;
#[cfg(not(target_os = "wasi"))]
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The variable with the socket
pub const DOOR: &str = "BYO_REMOTE_DESKTOP_ASK";

const LONGEST: u64 = 16 * 1024;

/// What comes before an answer. Nothing at all means that nobody wants to say anything.
const YES: &[u8] = b"y";

/// What `ssh` asks. Dropping it means no.
pub struct Question {
    pub text: String,
    /// `SSH_ASKPASS_PROMPT`
    pub hint: String,
    stream: UnixStream,
}

impl Question {
    pub fn answer(mut self, answer: &str) {
        let data = [YES, answer.as_bytes()].concat();
        if let Err(e) = self.stream.write_all(&data) {
            tracing::warn!("ssh doesn't want to know any more: {e}");
        }
    }
}

/// A folder for these sockets, as long as the app runs
pub fn folder() -> io::Result<PathBuf> {
    let session = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let session = session.filter(|p| p.is_absolute() && p.is_dir());
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = time.map_or(0, |t| t.as_millis());
    let name = format!("byo-rd-{}-{time}", std::process::id());
    let path = session.unwrap_or_else(std::env::temp_dir).join(name);
    // If someone else has made it before, this is an error.
    #[cfg(target_os = "wasi")]
    DirBuilder::new().create(&path)?;
    #[cfg(not(target_os = "wasi"))]
    DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

/// Hear the questions of one connection. It ends when the file is gone and nobody comes any more, with the app at the latest.
pub fn listen(path: &Path, tell: impl Fn(Question) + Send + 'static) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream.and_then(read) {
                Ok(question) => tell(question),
                Err(e) => tracing::warn!("can't read what ssh asks: {e}"),
            }
        }
    });
    Ok(())
}

fn read(stream: UnixStream) -> io::Result<Question> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut data = Vec::new();
    (&stream).take(LONGEST).read_to_end(&mut data)?;
    let data = String::from_utf8_lossy(&data).into_owned();
    let (hint, text) = data.split_once('\0').unwrap_or(("", &data));
    Ok(Question {
        text: text.to_owned(),
        hint: hint.to_owned(),
        stream,
    })
}

/// What `ssh` runs
pub fn run(door: &Path, text: &str) -> ExitCode {
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    match ask(door, text, &hint) {
        Ok(Some(answer)) => {
            let mut out = io::stdout().lock();
            let written = out.write_all(&answer).and_then(|()| out.write_all(b"\n"));
            match written.and_then(|()| out.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        Ok(None) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("can't ask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn ask(door: &Path, text: &str, hint: &str) -> io::Result<Option<Vec<u8>>> {
    let mut stream = UnixStream::connect(door)?;
    let question = [hint.as_bytes(), b"\0", text.as_bytes()].concat();
    stream.write_all(&question)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = Vec::new();
    stream.take(LONGEST).read_to_end(&mut answer)?;
    Ok(answer.strip_prefix(YES).map(<[u8]>::to_vec))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn asked_and_answered() {
        let folder = folder().unwrap();
        let door = folder.join("1");
        let (sender, questions) = mpsc::channel();
        listen(&door, move |q| drop(sender.send(q))).unwrap();
        let there = door.clone();
        let asking = std::thread::spawn(move || {
            let first = ask(&there, "Password:", "").unwrap();
            (first, ask(&there, "Sure?", "confirm").unwrap())
        });
        let question = questions.recv().unwrap();
        assert_eq!((&*question.text, &*question.hint), ("Password:", ""));
        question.answer("ü x");
        let question = questions.recv().unwrap();
        assert_eq!(question.hint, "confirm");
        drop(question);
        let (first, second) = asking.join().unwrap();
        assert_eq!(first.as_deref(), Some("ü x".as_bytes()));
        assert_eq!(second, None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
