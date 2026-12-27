//! Runs an app, and goes on doing so while there is no connection. It listens on a socket, where whoever comes over
//! the connection finds it again.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

use crate::link::{Frame, Frames, Link};
use crate::{HELLO, encode, folder, is_token};

/// How much of what the app writes is kept. After that, it has to wait.
const KEPT: usize = 8 * 1024 * 1024;

/// How long an app goes on without a connection
const ALONE: Duration = Duration::from_secs(12 * 60 * 60);

/// How long it has to end when it should, before it is ended
const PATIENCE: Duration = Duration::from_secs(4);

/// How long the last frames can take
const GOODBYE: Duration = Duration::from_secs(5);

/// The first byte on the socket: a new connection, or that the app should end.
const JOIN: u8 = b'j';
const STOP: u8 = b's';

fn sockets() -> io::Result<PathBuf> {
    folder::private("byo-remote")
}

fn socket(token: &str) -> io::Result<PathBuf> {
    match is_token(token) {
        true => Ok(sockets()?.join(token)),
        false => Err(io::Error::other("this isn't the name of an app")),
    }
}

// -- For whoever comes over the connection ----------------------------------------------

/// Start an app that stays there without us, with `items` as [`encode`] writes them. Returns once one can join.
pub fn start(token: &str, client: &str, app: &str, items: &[String]) -> io::Result<()> {
    let path = socket(token)?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["keep", token, client, &encode(app)])
        .args(items)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: `setsid` can be called between `fork` and `exec`.
    unsafe {
        command.pre_exec(|| {
            // Otherwise it would end with the connection.
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    for _ in 0..200 {
        if path.exists() {
            return Ok(());
        }
        if child.try_wait()?.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("the app couldn’t be started"))
}

/// Connect stdin and stdout with an app that runs, until either ends.
pub fn join(token: &str) -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(HELLO)?;
    let stream = socket(token).and_then(UnixStream::connect);
    let Ok(mut stream) = stream else {
        stdout.write_all(&Frame::Unknown.write())?;
        return stdout.flush();
    };
    stdout.flush()?;
    stream.write_all(&[JOIN])?;
    let mut to_app = stream.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut to_app);
        let _ = to_app.shutdown(Shutdown::Both);
    });
    copy(&mut stream, &mut stdout)
}

/// `io::copy` could wait until there is more to write.
fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                to.write_all(&buffer[..count])?;
                to.flush()?;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// End an app that nobody shows any more.
pub fn stop(token: &str) -> io::Result<()> {
    UnixStream::connect(socket(token)?)?.write_all(&[STOP])
}

// -- With the app -------------------------------------------------------------------------

enum News {
    Came(UnixStream),
    Lost(u64),
    /// Someone wants the app to end.
    Stop,
    Ended(i32),
}

struct Keeper {
    link: Arc<Link>,
    news: Sender<News>,
    /// What goes to the app. `None` closes its stdin.
    input: Sender<Option<Vec<u8>>>,
}

/// Run an app until it ends, with a socket at `path`.
pub fn keep(path: &Path, mut command: Command) -> io::Result<()> {
    let listener = UnixListener::bind(path)?;
    let result = serve(listener, &mut command);
    let _ = fs::remove_file(path);
    result
}

/// The app of a token, as [`start`] wants it
pub fn keep_app(token: &str, client: &str, mut command: Command) -> io::Result<()> {
    command
        .env("BYO_CLIENT", client)
        .env("BYO_REMOTE", "1")
        // There is nobody in front of these.
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("BYO_SOCKET");
    keep(&socket(token)?, command)
}

fn serve(listener: UnixListener, command: &mut Command) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let group = child.id() as libc::pid_t;
    let link = Arc::new(Link::new(KEPT));
    let (news, told) = channel();
    let (input, inputs) = channel();
    let keeper = Arc::new(Keeper { link, news, input });
    keeper.start(listener, &mut child, inputs);
    {
        let news = keeper.news.clone();
        thread::spawn(move || {
            let status = child
                .wait()
                .map_or(1, |s| s.code().or(s.signal().map(|n| 128 + n)).unwrap_or(1));
            let _ = news.send(News::Ended(status));
        });
    }
    let status = keeper.watch(&told, group);
    // What it has started may still be there.
    signal(group, libc::SIGTERM);
    keeper.say_goodbye(status, &told);
    Ok(())
}

fn signal(group: libc::pid_t, signal: libc::c_int) {
    // SAFETY: This has no requirements. The group was that of the app.
    unsafe { libc::killpg(group, signal) };
}

impl Keeper {
    fn start(
        self: &Arc<Self>,
        listener: UnixListener,
        child: &mut Child,
        inputs: Receiver<Option<Vec<u8>>>,
    ) {
        let mut stdin = child.stdin.take();
        let link = self.link.clone();
        thread::spawn(move || {
            for data in inputs {
                let Some(data) = data else {
                    stdin = None;
                    continue;
                };
                if let Some(pipe) = &mut stdin
                    && pipe.write_all(&data).is_err()
                {
                    stdin = None;
                }
                link.used(data.len());
            }
        });
        let (mut stdout, link) = (child.stdout.take(), self.link.clone());
        thread::spawn(move || {
            if let Some(stdout) = &mut stdout {
                read(stdout, |data| link.send(data));
            }
        });
        let (mut stderr, link) = (child.stderr.take(), self.link.clone());
        thread::spawn(move || {
            if let Some(stderr) = &mut stderr {
                read(stderr, |data| {
                    link.tell(&Frame::Note(data.to_vec()));
                    true
                });
            }
        });
        let news = self.news.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let news = news.clone();
                // Whoever says nothing doesn't hold up others.
                thread::spawn(move || {
                    let mut first = [0];
                    let news = match (stream.read_exact(&mut first), first[0]) {
                        (Ok(()), JOIN) => news.send(News::Came(stream)),
                        (Ok(()), STOP) => news.send(News::Stop),
                        _ => return,
                    };
                    let _ = news;
                });
            }
        });
    }

    /// Returns with what the app ended.
    fn watch(self: &Arc<Self>, told: &Receiver<News>, group: libc::pid_t) -> i32 {
        let current: Mutex<Option<UnixStream>> = Mutex::new(None);
        let mut alone_since = Some(Instant::now());
        let mut stop_at: Option<Instant> = None;
        let mut signals = [libc::SIGTERM, libc::SIGKILL].into_iter();
        loop {
            let news = told.recv_timeout(Duration::from_millis(500));
            match news {
                Ok(News::Came(stream)) => {
                    alone_since = None;
                    self.join(stream, &current);
                }
                Ok(News::Lost(number)) => {
                    if self.link.disconnect(number) {
                        alone_since = Some(Instant::now());
                    }
                }
                Ok(News::Stop) => {
                    // Without its stdin, it ends by itself, and can save what it has.
                    let _ = self.input.send(None);
                    stop_at.get_or_insert_with(|| Instant::now() + PATIENCE);
                }
                Ok(News::Ended(status)) => return status,
                Err(_) => {}
            }
            if alone_since.is_some_and(|since| since.elapsed() > ALONE) {
                stop_at.get_or_insert_with(Instant::now);
            }
            if stop_at.is_some_and(|at| at <= Instant::now()) {
                if let Some(next) = signals.next() {
                    signal(group, next);
                }
                stop_at = Some(Instant::now() + PATIENCE);
            }
        }
    }

    /// There is a new connection. An older one that nobody has noticed the end of is over.
    fn join(self: &Arc<Self>, stream: UnixStream, current: &Mutex<Option<UnixStream>>) {
        let (Ok(mut from), Ok(mut to)) = (stream.try_clone(), stream.try_clone()) else {
            return;
        };
        let old = current
            .lock()
            .expect("nobody panics with it")
            .replace(stream);
        if let Some(old) = old {
            let _ = old.shutdown(Shutdown::Both);
        }
        let (out, written) = channel::<Vec<u8>>();
        let number = self.link.connect(out);
        thread::spawn(move || {
            for data in written {
                if to.write_all(&data).is_err() {
                    break;
                }
            }
            let _ = to.shutdown(Shutdown::Both);
        });
        let keeper = self.clone();
        thread::spawn(move || {
            let mut frames = Frames::new();
            read(&mut from, |data| match frames.feed(data) {
                Ok(all) => all.into_iter().all(|f| keeper.hear(number, f)),
                Err(_) => false,
            });
            let _ = from.shutdown(Shutdown::Both);
            let _ = keeper.news.send(News::Lost(number));
        });
    }

    /// Returns whether to go on.
    fn hear(&self, number: u64, frame: Frame) -> bool {
        match self.link.hear(number, frame) {
            Ok(Some(Frame::Data(data))) => self.input.send(Some(data)).is_ok(),
            Ok(Some(Frame::End(_))) => self.news.send(News::Stop).is_ok(),
            Ok(_) => true,
            Err(_) => false,
        }
    }

    /// The app has ended. Whoever shows it should know, if there is still someone.
    fn say_goodbye(&self, status: i32, told: &Receiver<News>) {
        let until = Instant::now() + GOODBYE;
        // What it has written last may still be on its way to the link.
        thread::sleep(Duration::from_millis(200));
        self.link.tell(&Frame::End(status));
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match told.recv_timeout(left) {
                Ok(News::Lost(number)) if self.link.disconnect(number) => return,
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }
}

/// Read until the end, or until `f` has had enough.
fn read(from: &mut impl Read, mut f: impl FnMut(&[u8]) -> bool) {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) if f(&buffer[..count]) => {}
            Ok(_) => return,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct End {
        link: Arc<Link>,
        stream: UnixStream,
        number: u64,
        frames: Frames,
    }

    impl End {
        fn join(path: &Path, link: &Arc<Link>) -> Self {
            let mut stream = UnixStream::connect(path).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            stream.write_all(&[JOIN]).unwrap();
            let (out, written) = channel::<Vec<u8>>();
            let number = link.connect(out);
            let mut to = stream.try_clone().unwrap();
            thread::spawn(move || {
                for data in written {
                    let _ = to.write_all(&data);
                }
            });
            Self {
                link: link.clone(),
                stream,
                number,
                frames: Frames::new(),
            }
        }

        /// Read until there is as much data as in `wanted`, or the app ends.
        fn read(&mut self, wanted: &str) -> (String, Option<i32>) {
            let mut data = Vec::new();
            let mut buffer = [0; 1000];
            while data.len() < wanted.len() {
                let count = self.stream.read(&mut buffer).unwrap();
                assert!(count > 0, "it has closed the connection after {data:?}");
                for frame in self.frames.feed(&buffer[..count]).unwrap() {
                    match self.link.hear(self.number, frame).unwrap() {
                        Some(Frame::Data(part)) => data.extend(part),
                        Some(Frame::End(status)) => {
                            return (String::from_utf8(data).unwrap(), Some(status));
                        }
                        _ => {}
                    }
                }
            }
            (String::from_utf8(data).unwrap(), None)
        }
    }

    /// `cat` stands for an app.
    #[test]
    fn an_app_survives_a_lost_connection() {
        let path = std::env::temp_dir().join(format!("byo-keeper-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        let keeper = {
            let path = path.clone();
            thread::spawn(move || keep(&path, Command::new("cat")))
        };
        while !path.exists() {
            thread::sleep(Duration::from_millis(5));
        }
        let link = Arc::new(Link::new(KEPT));
        let mut first = End::join(&path, &link);
        link.try_send(b"one");
        assert_eq!(first.read("one"), ("one".into(), None));
        first.stream.shutdown(Shutdown::Both).unwrap();
        link.disconnect(first.number);
        link.try_send(b"two");
        let mut second = End::join(&path, &link);
        assert_eq!(second.read("two"), ("two".into(), None));
        link.tell(&Frame::End(0));
        assert_eq!(second.read("more"), (String::new(), Some(0)));
        drop(second);
        link.disconnect(2);
        keeper.join().unwrap().unwrap();
        assert!(!path.exists());
    }
}
