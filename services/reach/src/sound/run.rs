//! Starts PipeWire, and passes on its packets.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::fs::OpenOptionsExt as _;
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use byo_kit::tr;
use byo_kit::{component, folders};
use rustix::process::{Pid, Signal, kill_process};

use super::conf::Config;

const STEP: Duration = Duration::from_millis(100);
/// How long it may take to end by itself
const PATIENCE: Duration = Duration::from_secs(2);
/// If it ends so soon, there is something that it doesn't know, such as the codec.
const SOON: Duration = Duration::from_secs(3);

/// What a program says, with its number
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Packet(u64, Vec<u8>),
    Ended { number: u64, is_soon: bool },
}

pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// A program that runs, for as long as this isn't dropped
pub trait Program: Send {
    /// Sound for one that takes it
    fn give(&self, packet: &[u8]);
}

pub struct Running {
    is_over: Arc<AtomicBool>,
    socket: Option<(UdpSocket, SocketAddr)>,
    thread: Option<JoinHandle<()>>,
}

/// Whether there is anything here that can do this. Otherwise, why not, for people
pub fn problem() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        // Sound of other programs needs an app that was signed, and permission for it, which can't be seen to be missing.
        return Some(tr!(
            "Sound can only be shared between computers with Linux."
        ));
    }
    let is_there = component::program("pipewire").is_some();
    (!is_there).then_some(tr!("Sharing sound needs PipeWire, which isn’t installed."))
}

fn folder() -> io::Result<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let base = base
        .filter(|b| b.is_absolute())
        .unwrap_or_else(folders::cache);
    let folder = base.join("byo-os");
    folders::keep_private(&folder)?;
    Ok(folder)
}

/// Nobody else can read it, or have put something else there.
fn write(path: &Path, text: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}

fn spawn(program: &Path, config: &Path) -> io::Result<Child> {
    let mut command = Command::new(program);
    command
        .arg("-c")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // If we crash, there would be loudspeakers that lead nowhere. The thread that does this waits for it to end.
    #[cfg(target_os = "linux")]
    // SAFETY: It is one system call, which is allowed between `fork` and `exec`.
    unsafe {
        command.pre_exec(|| {
            rustix::process::set_parent_process_death_signal(Some(Signal::TERM))
                .map_err(io::Error::from)
        });
    }
    command.spawn()
}

fn end(mut child: Child) {
    if let Some(id) = Pid::from_raw(child.id().cast_signed()) {
        let _ = kill_process(id, Signal::TERM);
    }
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Running {
    pub fn start(config: &Config, tell: Tell) -> io::Result<Self> {
        let missing = || io::Error::from(io::ErrorKind::NotFound);
        let program = component::program("pipewire").ok_or_else(missing)?;
        let (number, part) = (config.number, config.part);
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let own = socket.local_addr()?;
        let path = folder()?.join(format!("sound-{number}.conf"));
        // One that gives packets sends them to our port. For one that takes them, the system finds a free port.
        let port = match part.gives() {
            true => own.port(),
            false => UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?
                .local_addr()?
                .port(),
        };
        write(&path, &config.text(port))?;
        let is_over = Arc::new(AtomicBool::new(false));
        let (over, from) = (is_over.clone(), part.gives().then(|| socket.try_clone()));
        let from = from.transpose()?;
        if let Some(from) = &from {
            from.set_read_timeout(Some(STEP))?;
        }
        let thread = thread::Builder::new().spawn(move || {
            let began = Instant::now();
            match spawn(&program, &path) {
                Ok(child) => watch(child, from.as_ref(), number, &over, &tell),
                Err(e) => tracing::warn!("can't start PipeWire: {e}"),
            }
            let _ = fs::remove_file(&path);
            if !over.load(Ordering::Relaxed) {
                let is_soon = began.elapsed() < SOON;
                tell(Event::Ended { number, is_soon });
            }
        })?;
        Ok(Self {
            is_over,
            socket: (!part.gives()).then(|| (socket, (Ipv4Addr::LOCALHOST, port).into())),
            thread: Some(thread),
        })
    }
}

/// Pass on its packets until it ends, or should.
fn watch(mut child: Child, from: Option<&UdpSocket>, number: u64, over: &AtomicBool, tell: &Tell) {
    let mut packet = [0; 2048];
    let mut looked = Instant::now();
    while !over.load(Ordering::Relaxed) {
        match from {
            Some(from) => {
                if let Ok((count, sender)) = from.recv_from(&mut packet)
                    && sender.ip().is_loopback()
                {
                    tell(Event::Packet(number, packet[..count].to_vec()));
                }
            }
            None => thread::sleep(STEP),
        }
        if looked.elapsed() >= STEP {
            looked = Instant::now();
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
        }
    }
    end(child);
}

impl Program for Running {
    fn give(&self, packet: &[u8]) {
        if let Some((socket, to)) = &self.socket {
            // Nobody listens until it has started.
            let _ = socket.send_to(packet, to);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take()
            && let Ok(mut all) = ENDING.lock()
        {
            all.retain(|t| !t.is_finished());
            all.push(thread);
        }
    }
}

/// The threads of those that were dropped. They have to end before we do.
static ENDING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Wait until all that were dropped have ended, so nothing of them stays.
pub fn finish() {
    let all = ENDING.lock().map(|mut all| std::mem::take(&mut *all));
    for thread in all.unwrap_or_default() {
        let _ = thread.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Codec;
    use crate::sound::Part;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::mpsc::channel;

    #[test]
    fn files_are_private() {
        let path = std::env::temp_dir().join(format!("byo-reach-{}", std::process::id()));
        fs::write(&path, "old").unwrap();
        write(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_file(path).unwrap();
    }

    /// With PipeWire, but without anyone to play for, it either runs or says that it has ended.
    #[test]
    fn it_ends_when_it_should() {
        if let Some(problem) = problem() {
            eprintln!("skipped: {problem}");
            return;
        }
        let (sender, events) = channel();
        let sender = Mutex::new(sender);
        let tell: Tell = Arc::new(move |event| drop(sender.lock().unwrap().send(event)));
        let config = Config {
            part: Part::Play,
            number: u64::from(std::process::id()),
            device: "test".into(),
            label: "Test".into(),
            codec: Codec::Pcm,
            latency: 60,
        };
        let running = Running::start(&config, tell).unwrap();
        running.give(&[0x80; 100]);
        let first = events.recv_timeout(Duration::from_millis(500));
        if let Ok(event) = first {
            assert!(matches!(event, Event::Ended { is_soon: true, .. }));
        }
        drop(running);
        finish();
        assert!(events.try_recv().is_err());
    }
}
