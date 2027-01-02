//! `byo-remote-run <computer> <app> [files…]` stands for an app of another computer: the orchestrator talks to it as to any
//! app, and it passes that on over SSH. It goes on while the connection is lost, so the windows stay.
//!
//! It only does this as a process that has the profile `remote`, see `FIREWALL.md`.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::scanner::{Handler, Scanner};
use byo::{Command, kitty_gfx};
use byo_buffer_feeds::feeds::Feeds;
use byo_kit::opening;
use byo_kit::tr;
use byo_remote_helper::link::{Frame, Frames, Link};
use byo_remote_helper::{HELLO, HELLO_START, new_token};

use crate::entries::What;
use crate::translate::{Translator, Wish, answer_pings};
use crate::{catalogs, connection, door, entries, hosts, ssh};

/// What the names of processes begin with that have the profile `remote`
pub const PROCESS: &str = "app-remote_";

/// How much can wait for the app while there is no connection
const KEPT: usize = 32 * 1024 * 1024;

/// If the connection ends so soon and so often, something else is wrong.
const SOON: Duration = Duration::from_secs(10);
const OFTEN: u32 = 4;
/// How long to wait then, if the app was there before
const PAUSE: Duration = Duration::from_secs(5);

/// How long to wait for the object that says which language people have chosen
const REGION_WAIT: Duration = Duration::from_secs(2);

/// How long the app has to hear that it should end
const GOODBYE: Duration = Duration::from_secs(2);

/// How the app is reached
enum Way {
    /// Through the helper, which keeps the app while the connection is lost
    Link(Link),
    /// A command of its own, which ends with the connection
    Plain(Mutex<Option<ChildStdin>>),
}

struct Runner {
    computer: String,
    what: What,
    items: Vec<String>,
    client: String,
    token: String,
    way: Way,
    translator: Mutex<Translator>,
    out: Mutex<io::Stdout>,
    door: Mutex<Option<UnixStream>>,
    /// The connection that the app is reached with now
    child: Mutex<Option<Child>>,
    /// The app runs there, so it is only joined again.
    has_started: Mutex<bool>,
    /// The address and the socket of the connection that everything goes through
    place: Mutex<Option<(String, PathBuf)>>,
    /// What its buffers show
    feeds: OnceLock<Feeds>,
    /// Held while what the app says is passed on, so translations that were read meanwhile come before or after that
    order: Mutex<()>,
    /// Tells the thread that reads translations to look whether something is missing.
    reading: Mutex<Option<Sender<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

/// What a connection has ended with
#[derive(Debug, PartialEq)]
enum End {
    /// The app has ended with this status.
    App(i32),
    /// Only the connection, and the app may still be there
    Lost,
    /// The app isn't there any more, for this reason.
    Gone(String),
    /// There is no helper, or with `true` one of another version.
    NoHelper(bool),
}

/// Never returns if there is something to run.
pub fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    // Tokens of windows stay here, as nobody there knows them.
    opening::read_environment();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let client = std::env::var("BYO_CLIENT").unwrap_or_default();
    let wanted = words
        .split_first()
        .filter(|(computer, _)| hosts::is_id(computer))
        .and_then(|(computer, rest)| Some((computer, What::read(rest)?)));
    let Some((computer, (what, items))) = wanted else {
        eprintln!("Usage: byo-remote-run <computer> <app> [files…]");
        eprintln!("Remote Apps starts it for apps of other computers.");
        return std::process::ExitCode::from(2);
    };
    // Under another name, the app could do more than it should.
    if !client.starts_with(PROCESS) {
        eprintln!(
            "byo-remote-run: apps of other computers can only be started from Remote Apps or the launcher"
        );
        return std::process::ExitCode::from(2);
    }
    let token = match new_token() {
        Ok(token) => token,
        Err(e) => {
            eprintln!("byo-remote-run: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let id = match &what {
        What::App(id) => id.clone(),
        What::Command(line) => entries::of_command(line).map_or("run".into(), |a| a.id),
    };
    let way = match &what {
        What::App(_) => Way::Link(Link::new(KEPT)),
        What::Command(_) => Way::Plain(Mutex::new(None)),
    };
    let runner = Arc::new(Runner {
        computer: computer.clone(),
        translator: Mutex::new(Translator::new(computer, &id, &client)),
        what,
        items: items.to_vec(),
        client,
        token,
        way,
        out: Mutex::new(io::stdout()),
        door: Mutex::new(None),
        child: Mutex::new(None),
        has_started: Mutex::new(false),
        place: Mutex::new(None),
        feeds: OnceLock::new(),
        order: Mutex::new(()),
        reading: Mutex::new(None),
    });
    let (says, opens) = (runner.clone(), runner.clone());
    let feeds = Feeds::new(move |c| says.say(c), move || opens.connect_feeds());
    let _ = runner.feeds.set(feeds);
    runner.run()
}

impl Runner {
    fn run(self: Arc<Self>) -> ! {
        let (go, gone) = channel();
        {
            let runner = self.clone();
            thread::spawn(move || runner.keep_door(&go));
        }
        {
            let runner = self.clone();
            thread::spawn(move || {
                runner.listen();
                runner.leave(0);
            });
        }
        let (mut last, mut times) = (Instant::now(), 0);
        for (address, control, home) in gone {
            lock(&self.translator).home = home;
            last = if last.elapsed() > SOON || times == 0 {
                times = 0;
                Instant::now()
            } else {
                last
            };
            times += 1;
            if times > OFTEN && *lock(&self.has_started) && matches!(self.way, Way::Link(_)) {
                // It still runs there. The other computer may only have too many connections for a moment.
                thread::sleep(PAUSE);
                times = 1;
            }
            let end = match times > OFTEN {
                true => End::Gone(tr!("the connection ends at once").into()),
                false => self.connect(&address, &control),
            };
            match end {
                End::App(status) => self.leave(status),
                End::Lost if self.can_wait() => self.tell_door(&["lost"]),
                End::Lost => self.tell_door(&["gone"]),
                End::Gone(why) => {
                    if !*lock(&self.has_started) {
                        eprintln!("The app can’t be opened: {why}");
                        self.tell_door(&["failed", &why]);
                        self.leave(1);
                    }
                    eprintln!("The app isn’t running on the other computer any more: {why}");
                    self.tell_door(&["gone"]);
                }
                End::NoHelper(is_other) => {
                    let (why, what) = match is_other {
                        true => (tr!("The helper there is a different version."), "old"),
                        false => (tr!("The helper isn’t installed there."), "missing"),
                    };
                    eprintln!("The app can’t be shown: {why}");
                    if !*lock(&self.has_started) {
                        self.tell_door(&["failed", why, what]);
                        self.leave(1);
                    }
                    self.tell_door(&["gone"]);
                }
            }
        }
        self.leave(1)
    }

    /// The app is still there after the connection is lost.
    fn can_wait(&self) -> bool {
        matches!(self.way, Way::Link(_)) || !*lock(&self.has_started)
    }

    /// End, and tell the app to do the same if it can still hear that.
    fn leave(&self, status: i32) -> ! {
        if let Way::Link(link) = &self.way {
            if link.is_connected() {
                link.tell(&Frame::End(0));
                thread::sleep(if status == 0 {
                    GOODBYE / 4
                } else {
                    Duration::ZERO
                });
            }
            self.tell_door(&["stop", &self.token]);
        }
        if let Some(child) = &mut *lock(&self.child) {
            let _ = child.kill();
        }
        std::process::exit(status)
    }

    // -- byo-remote ---------------------------------------------------------------------

    fn tell_door(&self, words: &[&str]) {
        if let Some(door) = &mut *lock(&self.door) {
            let _ = door::write(door, words);
        }
    }

    /// Hear from `byo-remote` whether there is a connection. It may be started again meanwhile.
    fn keep_door(&self, go: &Sender<(String, PathBuf, String)>) {
        let is_plain = matches!(self.way, Way::Plain(_));
        loop {
            let stream = door::socket().and_then(UnixStream::connect);
            let both = stream.and_then(|s| Ok((s.try_clone()?, s)));
            if let Ok((ours, stream)) = both {
                *lock(&self.door) = Some(ours);
                let app = match &self.what {
                    What::App(id) => id.clone(),
                    What::Command(line) => {
                        entries::of_command(line).map_or(String::new(), |a| a.id)
                    }
                };
                let kept = if is_plain { "no" } else { "yes" };
                self.tell_door(&["app", &self.client, &self.computer, &app, kept]);
                door::read(&stream, |words| {
                    let words: Vec<&str> = words.iter().map(|w| &**w).collect();
                    match words[..] {
                        ["go", address, control, home] => {
                            // The one that is there still works.
                            let is_busy = lock(&self.child).is_some();
                            is_busy
                                || go
                                    .send((address.into(), control.into(), home.into()))
                                    .is_ok()
                        }
                        ["quit"] => self.leave(0),
                        _ => true,
                    }
                });
                *lock(&self.door) = None;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }

    // -- The orchestrator ---------------------------------------------------------------

    /// Pass on what the orchestrator says, until it ends.
    fn listen(self: &Arc<Self>) {
        struct Listener<'a>(&'a Arc<Runner>);
        impl Handler for Listener<'_> {
            fn on_byo(&mut self, payload: &[u8]) {
                let text = std::str::from_utf8(payload).ok();
                if let Some(commands) = text.and_then(|t| byo::parser::parse(t).ok()) {
                    self.0.pass_on(commands);
                }
            }
        }
        let mut scanner = Scanner::new();
        byo_read(&mut io::stdin(), |data| {
            scanner.feed(data, &mut Listener(self));
            true
        });
    }

    fn pass_on(self: &Arc<Self>, commands: Vec<Command>) {
        opening::hear(&commands);
        let commands = lock(&self.translator).to_app(commands);
        self.read_catalogs();
        let commands = match self.feeds.get() {
            Some(feeds) => feeds.to_app(commands),
            None => commands,
        };
        let is_there = match &self.way {
            Way::Link(link) => link.is_connected(),
            Way::Plain(stdin) => lock(stdin).is_some(),
        };
        let rest = match is_there {
            true => commands,
            false => {
                let (pongs, rest) = answer_pings(commands);
                self.say(&pongs);
                rest
            }
        };
        self.send(&rest);
    }

    /// Write to the app.
    fn send(&self, commands: &[Command]) {
        if commands.is_empty() {
            return;
        }
        let mut data = Vec::new();
        let written = Emitter::new(&mut data).frame(|em| em.commands(commands));
        written.expect("there is memory");
        match &self.way {
            Way::Link(link) => {
                if !link.try_send(&data) {
                    tracing::error!("too much is waiting for the app");
                    self.leave(1);
                }
            }
            Way::Plain(stdin) => {
                let mut stdin = lock(stdin);
                let result = stdin
                    .as_mut()
                    .map(|s| s.write_all(&data).and_then(|()| s.flush()));
                if result.is_some_and(|r| r.is_err()) {
                    *stdin = None;
                }
            }
        }
    }

    /// Write to the orchestrator.
    fn say(&self, commands: &[Command]) {
        if commands.is_empty() {
            return;
        }
        let mut data = Vec::new();
        let written = Emitter::new(&mut data).frame(|em| em.commands(commands));
        written.expect("there is memory");
        if opening::is_waiting() {
            data = opening::add_to(&data);
        }
        let mut out = lock(&self.out);
        let written = out.write_all(&data);
        if written.and_then(|()| out.flush()).is_err() {
            std::process::exit(1);
        }
    }

    // -- The app --------------------------------------------------------------------------

    /// Another way to the app, for the pictures that it shows
    fn connect_feeds(&self) -> io::Result<Child> {
        let is_there = matches!(&self.way, Way::Link(link) if link.is_connected());
        let place = lock(&self.place).clone().filter(|_| is_there);
        let (address, control) = place.ok_or(io::ErrorKind::NotConnected)?;
        ssh::run(&address, &control, &ssh::helper(&["feeds", &self.token])).spawn()
    }

    /// Pass on what the app or we for it have to say.
    fn hand_on(&self, commands: Vec<Command>) {
        match self.feeds.get() {
            Some(feeds) => feeds.from_app(commands),
            None => self.say(&commands),
        }
    }

    /// Have the translations read that are missing, if there are any.
    fn read_catalogs(self: &Arc<Self>) {
        if !lock(&self.translator).catalogs.is_waiting() {
            return;
        }
        let mut reading = lock(&self.reading);
        let sender = reading.get_or_insert_with(|| {
            let (sender, asked) = channel();
            let runner = self.clone();
            thread::spawn(move || runner.keep_reading(&asked));
            sender
        });
        let _ = sender.send(());
    }

    fn keep_reading(&self, asked: &Receiver<()>) {
        while asked.recv().is_ok() {
            let start = Instant::now();
            while !lock(&self.translator).catalogs.knows_languages() {
                let left = REGION_WAIT.saturating_sub(start.elapsed());
                if left.is_zero() || asked.recv_timeout(left).is_err() {
                    lock(&self.translator).catalogs.assume();
                }
            }
            // It ends after that, as servers only allow a few at once for each connection.
            let mut sftp = None;
            loop {
                let Some(job) = lock(&self.translator).catalogs.next() else {
                    break;
                };
                if sftp.is_none() {
                    let place = lock(&self.place).clone();
                    sftp = place.and_then(|(address, control)| {
                        connection::start_sftp(ssh::sftp(&address, &control))
                    });
                }
                let found = sftp.as_ref().and_then(|s| catalogs::read(s, &job).ok());
                let order = lock(&self.order);
                let commands = lock(&self.translator).catalogs.done(job, found);
                self.hand_on(commands);
                drop(order);
            }
        }
    }

    /// Run the app over a connection that is there, or go on with it, until that ends.
    fn connect(self: &Arc<Self>, address: &str, control: &Path) -> End {
        *lock(&self.place) = Some((address.to_owned(), control.to_owned()));
        let has_started = *lock(&self.has_started);
        let line = match &self.what {
            _ if has_started && matches!(self.way, Way::Plain(_)) => {
                return End::Gone(tr!("it has ended with the connection").into());
            }
            What::Command(line) => line.clone(),
            What::App(_) if has_started => ssh::helper(&["join", &self.token]),
            What::App(id) => {
                let items: Vec<String> = {
                    let items = self.items.iter().filter_map(|i| crate::place::split(i));
                    let items = items.filter(|(computer, _)| *computer == self.computer);
                    items.map(|(_, path)| path.to_owned()).collect()
                };
                let mut words = vec!["app", &*self.token, &*self.client, &**id];
                words.extend(items.iter().map(|i| &**i));
                ssh::helper(&words)
            }
        };
        lock(&self.translator).catalogs.retry();
        self.read_catalogs();
        let mut child = match ssh::run(address, control, &line).spawn() {
            Ok(child) => child,
            Err(e) => return End::Gone(e.to_string()),
        };
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(mut stdout), Some(mut stderr)) = pipes else {
            return End::Lost;
        };
        thread::spawn(move || {
            // What the app writes for people is in its console.
            byo_read(&mut stderr, |data| io::stderr().write_all(data).is_ok());
        });
        *lock(&self.child) = Some(child);
        let mut end = match &self.way {
            Way::Link(link) => self.follow_link(link, stdin, &mut stdout),
            Way::Plain(place) => {
                *lock(place) = Some(stdin);
                *lock(&self.has_started) = true;
                self.tell_door(&["up"]);
                let mut reader = Reader::new(self);
                byo_read(&mut stdout, |data| {
                    reader.feed(data);
                    true
                });
                *lock(place) = None;
                End::Lost
            }
        };
        let status = {
            let child = lock(&self.child).take();
            child.and_then(|mut child| {
                // If it went on, there would be two that read what the app writes.
                if matches!(self.way, Way::Link(_)) {
                    let _ = child.kill();
                }
                child.wait().ok()?.code()
            })
        };
        if matches!(self.way, Way::Plain(_)) {
            // `ssh` ends with 255 itself if the connection does.
            end = match status {
                Some(255) | None => End::Lost,
                Some(status) => End::App(status),
            };
        }
        end
    }

    fn follow_link(
        self: &Arc<Self>,
        link: &Link,
        mut stdin: ChildStdin,
        stdout: &mut impl Read,
    ) -> End {
        let (out, written) = channel::<Vec<u8>>();
        let number = link.connect(out);
        thread::spawn(move || {
            for data in written {
                if stdin.write_all(&data).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        let mut frames = Frames::after(HELLO);
        let mut before = Vec::new();
        let mut reader = Reader::new(self);
        let mut end = End::Lost;
        byo_read(stdout, |data| {
            if !frames.has_begun() && before.len() < 4096 {
                before.extend_from_slice(data);
            }
            let Ok(all) = frames.feed(data) else {
                return false;
            };
            // It would wait for something that we never say.
            if !frames.has_begun() && is_other_version(&before) {
                end = End::NoHelper(true);
                return false;
            }
            for frame in all {
                match link.hear(number, frame) {
                    Ok(Some(Frame::Hello(_))) => {
                        *lock(&self.has_started) = true;
                        self.tell_door(&["up"]);
                        if let Some(feeds) = self.feeds.get() {
                            feeds.retry();
                        }
                    }
                    Ok(Some(Frame::Data(data))) => {
                        reader.feed(&data);
                        link.used(data.len());
                    }
                    Ok(Some(Frame::Note(data))) => {
                        let _ = io::stderr().write_all(&data);
                    }
                    Ok(Some(Frame::End(status))) => {
                        end = End::App(status);
                        return false;
                    }
                    Ok(Some(Frame::Unknown)) => {
                        end = End::Gone("it has quit".into());
                        return false;
                    }
                    Ok(_) => {}
                    Err(_) => {
                        end =
                            End::Gone(tr!("the two computers don’t agree on what was sent").into());
                        return false;
                    }
                }
            }
            true
        });
        link.disconnect(number);
        if String::from_utf8_lossy(&before).contains(ssh::NO_HELPER) {
            return End::NoHelper(false);
        }
        end
    }
}

/// Whether a helper has said hello in what is there, but not as ours does
fn is_other_version(said: &[u8]) -> bool {
    let said = String::from_utf8_lossy(said);
    // The last line may not be all there yet.
    let whole = said.rfind('\n').map_or("", |end| &said[..end]);
    whole.lines().any(|l| l.starts_with(HELLO_START))
}

/// Finds commands in what the app writes, and passes them on.
struct Reader<'a> {
    scanner: Scanner,
    to: Speaker<'a>,
}

struct Speaker<'a> {
    runner: &'a Arc<Runner>,
    /// It has written a command. Before that, it could be the shell.
    has_begun: bool,
}

impl<'a> Reader<'a> {
    fn new(runner: &'a Arc<Runner>) -> Self {
        Self {
            scanner: Scanner::new(),
            to: Speaker {
                runner,
                has_begun: false,
            },
        }
    }

    fn feed(&mut self, data: &[u8]) {
        self.scanner.feed(data, &mut self.to);
    }
}

impl Handler for Speaker<'_> {
    fn on_byo(&mut self, payload: &[u8]) {
        self.has_begun = true;
        let runner = self.runner;
        let text = std::str::from_utf8(payload).ok();
        let Some(commands) = text.and_then(|t| byo::parser::parse(t).ok()) else {
            tracing::warn!("the app has written something that isn't a command");
            return;
        };
        let order = lock(&runner.order);
        let said = lock(&runner.translator).from_app(commands);
        runner.hand_on(said.on);
        drop(order);
        runner.read_catalogs();
        runner.send(&said.back);
        for wish in said.wishes {
            match wish {
                Wish::Open(paths) => {
                    let mut words = vec!["open"];
                    words.extend(paths.iter().map(|p| &**p));
                    runner.tell_door(&words);
                }
                Wish::Link(url) => runner.tell_door(&["link", &url]),
            }
        }
    }

    fn on_kitty_gfx(&mut self, payload: &[u8]) {
        // Only the data itself, and never a file of this computer
        let control = payload.split(|b| *b == b';').next().unwrap_or_default();
        let is_here = kitty_gfx::parse(control)
            .is_ok_and(|c| c.transmission == kitty_gfx::Transmission::Direct);
        if !is_here {
            return;
        }
        let mut out = lock(&self.runner.out);
        let written = Emitter::new(&mut *out).kitty_gfx_frame(payload);
        if written.and_then(|()| out.flush()).is_err() {
            std::process::exit(1);
        }
    }

    fn on_passthrough(&mut self, data: &[u8]) {
        if self.has_begun {
            let mut out = lock(&self.runner.out);
            let _ = out.write_all(data).and_then(|()| out.flush());
        }
    }
}

/// Read until the end, or until `f` has had enough.
fn byo_read(from: &mut impl Read, mut f: impl FnMut(&[u8]) -> bool) {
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

    #[test]
    fn a_helper_of_another_version() {
        assert!(is_other_version(b"Welcome\n\nbyo-remote-link 99\n"));
        assert!(!is_other_version(b"Welcome\n\nbyo-remote-link 9"));
        assert!(!is_other_version(b"Welcome\n"));
        // Ours has begun by then.
        let mut frames = Frames::after(HELLO);
        frames.feed(HELLO).unwrap();
        assert!(frames.has_begun());
    }
}
