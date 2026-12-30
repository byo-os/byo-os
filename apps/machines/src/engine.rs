//! Everything that takes a moment: files, `qemu-img`, and starting QEMU. A thread gets wishes, and says what came of them.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::unix::net::UnixStream;
#[cfg(not(target_os = "wasi"))]
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::trash;
use serde_json::Value;

use crate::disk::{self, Info, Tool};
use crate::display::{Display, Vnc};
use crate::machine::{self, FIRMWARE, Machine};
use crate::qemu::{self, CONTROL, Found, LOG, Program, SCREEN};
use crate::qmp::{Heard, Qmp};
use crate::system;

/// How often to look for machines that others have added or changed
const BETWEEN: Duration = Duration::from_secs(2);

/// QEMU listens almost at once.
const STARTING: Duration = Duration::from_secs(20);

/// More can only be a mistake, such as a folder that is something else.
const MOST: usize = 500;

/// A machine that is about to be made
#[derive(Debug)]
pub struct New {
    pub machine: Machine,
    /// The folder that its folder goes into
    pub place: PathBuf,
    pub from: Source,
    pub is_cancelled: Arc<AtomicBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// With so many gigabytes
    Empty(u32),
    /// A copy of another disk
    Image(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Take(String),
    Restore(String),
    /// By its name
    Delete(String),
    Grow(u32),
}

/// Machines are called by their folders.
#[derive(Debug)]
pub enum Wish {
    /// See which QEMU there is.
    Find,
    /// Machines are in this folder.
    Look(PathBuf),
    Save(PathBuf, Box<Machine>),
    Create(Box<New>, PathBuf),
    Start(PathBuf, Box<Machine>, Box<Program>),
    /// End QEMU, whatever it does.
    Kill(PathBuf),
    /// See what there is to know about a disk, after something was changed about it, if that is wanted. The last one is
    /// `qemu-img`.
    Disk(PathBuf, Option<Change>, PathBuf),
    Trash(PathBuf),
}

pub type List = Vec<(PathBuf, Result<Machine, String>)>;

/// How to talk to a machine that runs
pub struct Link {
    pub control: Box<dyn Control>,
    pub display: Option<Box<dyn Display>>,
}

pub trait Control: Send {
    /// `id` is what the answer is called.
    fn send(&self, id: &str, command: &str, arguments: Value);
}

impl Control for Qmp {
    fn send(&self, id: &str, command: &str, arguments: Value) {
        Self::send(self, id, command, arguments);
    }
}

pub enum Said {
    Found(Box<Found>),
    Machines(List),
    /// One was saved, or not, with the reason.
    Saved(Result<(), String>),
    /// How far a copy is, in percent
    Progress(f64),
    /// With its folder
    Created(Result<PathBuf, String>),
    Started(PathBuf, Link),
    /// It didn't start, or ended by a mistake.
    Failed(PathBuf, String),
    Heard(PathBuf, Heard),
    Screen(PathBuf, byo_rfb::Event),
    /// About the disk of a machine
    Disk(PathBuf, Box<Result<Info, String>>),
    Error(String),
}

type Say = Arc<dyn Fn(Said) + Send + Sync>;

/// Those that run, with the programs that we have started ourselves
type Running = Arc<Mutex<HashMap<PathBuf, Option<Arc<Mutex<Child>>>>>>;

#[derive(Clone)]
struct Engine {
    say: Say,
    running: Running,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(wished: &Receiver<Wish>, say: impl Fn(Said) + Send + Sync + 'static) {
    let engine = Engine {
        say: Arc::new(say),
        running: Running::default(),
    };
    let mut place = None;
    let mut known = None;
    loop {
        match wished.recv_timeout(BETWEEN) {
            Ok(Wish::Look(folder)) => place = Some(folder),
            Ok(Wish::Save(folder, machine)) => (engine.say)(Said::Saved(machine.save(&folder))),
            Ok(Wish::Trash(folder)) => {
                if let Err(e) = trash::put(&folder) {
                    let name = machine::name_of(&folder);
                    engine.error(format!("Couldn’t move “{name}” to the trash: {e}"));
                }
            }
            Ok(wish) => {
                engine.other(wish);
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(place) = &place else {
                    continue;
                };
                let all = list(place);
                engine.attach_all(&all);
                if known.as_ref() != Some(&all) {
                    known = Some(all.clone());
                    (engine.say)(Said::Machines(all));
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Something is different, or was asked for, so say it also if it isn't new.
        if let Some(place) = &place {
            let all = list(place);
            engine.attach_all(&all);
            known = Some(all.clone());
            (engine.say)(Said::Machines(all));
        }
    }
}

/// All folders with a machine in them, by name
fn list(place: &Path) -> List {
    let folders = fs::read_dir(place).into_iter().flatten().flatten();
    let folders = folders.map(|entry| entry.path());
    let mut all: List = folders
        .filter(|folder| folder.join(machine::FILE).is_file())
        .take(MOST)
        .map(|folder| (folder.clone(), Machine::load(&folder)))
        .collect();
    let name = |(folder, machine): &(PathBuf, Result<Machine, String>)| match machine {
        Ok(machine) => machine.name.to_lowercase(),
        Err(_) => machine::name_of(folder).to_lowercase(),
    };
    all.sort_by_cached_key(|one| (name(one), one.0.clone()));
    all
}

/// A short name for a folder that is always the same
pub fn key(folder: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = folder.as_os_str().as_bytes().iter();
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

impl Engine {
    fn error(&self, why: String) {
        (self.say)(Said::Error(why));
    }

    /// What takes longer has a thread of its own.
    fn other(&self, wish: Wish) {
        let engine = self.clone();
        thread::spawn(move || match wish {
            Wish::Find => (engine.say)(Said::Found(Box::new(Found::look()))),
            Wish::Create(new, tool) => {
                let result = engine.create(&new, &Tool(tool));
                (engine.say)(Said::Created(result));
            }
            Wish::Start(folder, machine, program) => {
                if let Err(why) = engine.start(&folder, &machine, &program) {
                    (engine.say)(Said::Failed(folder, why));
                }
            }
            Wish::Kill(folder) => {
                let child = lock(&engine.running).get(&folder).cloned().flatten();
                match child {
                    Some(child) => drop(lock(&child).kill()),
                    // It was started by one of us that is gone.
                    None => kill_other(&folder),
                }
            }
            Wish::Disk(folder, change, tool) => {
                let tool = Tool(tool);
                if let Some(change) = &change
                    && let Err(why) = change_disk(&folder, change, &tool)
                {
                    engine.error(why);
                }
                let info = look_at_disk(&folder, &tool);
                (engine.say)(Said::Disk(folder, Box::new(info)));
            }
            Wish::Look(_) | Wish::Save(..) | Wish::Trash(_) => {}
        });
    }

    fn create(&self, new: &New, tool: &Tool) -> Result<PathBuf, String> {
        let folder = machine::new_folder(&new.place, &new.machine.name);
        let folder = folder.map_err(|e| format!("Couldn’t create the folder: {e}"))?;
        let disk = folder.join(&new.machine.disk);
        let result = match &new.from {
            Source::Empty(gigabytes) => tool.create(&disk, *gigabytes),
            Source::Image(image) => tool.import(image, &disk, &new.is_cancelled, |percent| {
                (self.say)(Said::Progress(percent));
            }),
        };
        let result = result.and_then(|()| match new.is_cancelled.load(Ordering::Relaxed) {
            true => Err(String::new()),
            // This comes last, as folders without it aren't machines yet.
            false => new.machine.save(&folder),
        });
        match result {
            Ok(()) => Ok(folder),
            Err(why) => {
                // Only what was made just now is in there.
                let _ = fs::remove_dir_all(&folder);
                match new.is_cancelled.load(Ordering::Relaxed) {
                    true => Err(String::new()),
                    false => Err(why),
                }
            }
        }
    }

    // -- Those that run -------------------------------------------------------

    /// Find those that were started before, by us or by one of us that has crashed.
    fn attach_all(&self, all: &List) {
        let Ok(place) = system::runtime_folder() else {
            return;
        };
        for (folder, _) in all {
            let sockets = place.join(key(folder));
            if !sockets.join(CONTROL).exists() || lock(&self.running).contains_key(folder) {
                continue;
            }
            lock(&self.running).insert(folder.clone(), None);
            let (engine, folder) = (self.clone(), folder.clone());
            thread::spawn(move || match engine.attach(&folder, &sockets) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    // It ended without cleaning up.
                    let _ = fs::remove_file(sockets.join(CONTROL));
                    let _ = fs::remove_file(sockets.join(SCREEN));
                    lock(&engine.running).remove(&folder);
                }
                // It is there, but talks to someone else or doesn't respond, so it stays in the list for now.
                Err(e) => tracing::warn!("can't talk to the machine in {}: {e}", folder.display()),
            });
        }
    }

    /// Talk to QEMU, and say so. All that it says comes after that.
    fn attach(&self, folder: &Path, sockets: &Path) -> io::Result<()> {
        let is_told = Arc::new(OnceLock::new());
        let (engine, at, gate) = (self.clone(), folder.to_owned(), is_told.clone());
        let qmp = Qmp::connect(&sockets.join(CONTROL), move |heard| {
            gate.wait();
            if heard == Heard::Closed {
                lock(&engine.running).remove(&at);
            }
            (engine.say)(Said::Heard(at.clone(), heard));
        })?;
        let (engine, at, gate) = (self.clone(), folder.to_owned(), is_told.clone());
        let display = Vnc::connect(&sockets.join(SCREEN), true, move |event| {
            gate.wait();
            (engine.say)(Said::Screen(at.clone(), event));
        });
        let display = display.map_err(|e| tracing::error!("can't show the screen: {e}"));
        let link = Link {
            control: Box::new(qmp),
            display: display.ok().map(|d| Box::new(d) as Box<dyn Display>),
        };
        (self.say)(Said::Started(folder.to_owned(), link));
        let _ = is_told.set(());
        Ok(())
    }

    fn start(&self, folder: &Path, machine: &Machine, program: &Program) -> Result<(), String> {
        {
            let mut running = lock(&self.running);
            if running.contains_key(folder) {
                return Err("It’s already running.".to_owned());
            }
            running.insert(folder.to_owned(), None);
        }
        let result = self.launch(folder, machine, program);
        if result.is_err() {
            lock(&self.running).remove(folder);
        }
        result
    }

    #[cfg(not(target_os = "wasi"))]
    fn launch(&self, folder: &Path, machine: &Machine, program: &Program) -> Result<(), String> {
        qemu::check(machine, folder)?;
        let sockets = sockets(folder).map_err(|e| e.to_string())?;
        if UnixStream::connect(sockets.join(CONTROL)).is_ok() {
            return Err("It’s already running.".to_owned());
        }
        for name in [CONTROL, SCREEN] {
            let _ = fs::remove_file(sockets.join(name));
        }
        if machine.is_uefi {
            make_firmware(folder, program)
                .map_err(|e| format!("Couldn’t set up the firmware: {e}"))?;
        }
        let words = qemu::arguments(machine, folder, &sockets, program)?;
        tracing::debug!("{} {words:?}", program.path.display());
        let log = sockets.join(LOG);
        let spawn = || -> io::Result<Child> {
            let output = File::create(&log)?;
            Command::new(&program.path)
                .args(&words)
                .stdin(Stdio::null())
                .stdout(output.try_clone()?)
                .stderr(output)
                // It doesn't end with us, if it shouldn't.
                .process_group(0)
                .spawn()
        };
        let mut child = spawn().map_err(|e| format!("Couldn’t start QEMU: {e}"))?;
        let end = Instant::now() + STARTING;
        loop {
            if let Ok(Some(_)) = child.try_wait() {
                return Err(why_ended(&log));
            }
            match UnixStream::connect(sockets.join(CONTROL)) {
                Ok(_) => break,
                Err(_) if Instant::now() < end => thread::sleep(Duration::from_millis(50)),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("QEMU isn’t responding.".to_owned());
                }
            }
        }
        let child = Arc::new(Mutex::new(child));
        lock(&self.running).insert(folder.to_owned(), Some(child.clone()));
        if let Err(e) = self.attach(folder, &sockets) {
            let mut child = lock(&child);
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Couldn’t connect to QEMU: {e}"));
        }
        self.wait(folder, &log, &child);
        Ok(())
    }

    #[cfg(target_os = "wasi")]
    fn launch(&self, _: &Path, _: &Machine, _: &Program) -> Result<(), String> {
        Err("QEMU needs a BYO host.".into())
    }

    /// Say why it ended, if that was a mistake.
    #[cfg(not(target_os = "wasi"))]
    fn wait(&self, folder: &Path, log: &Path, child: &Mutex<Child>) {
        let status = loop {
            // Not while it is locked, as someone else may want to end it.
            let status = lock(child).try_wait();
            match status {
                Ok(None) => thread::sleep(Duration::from_millis(500)),
                Ok(Some(status)) => break status,
                Err(_) => return,
            }
        };
        let is_ours = status.signal() == Some(libc::SIGKILL);
        if !status.success() && !is_ours {
            (self.say)(Said::Failed(folder.to_owned(), why_ended(log)));
        }
    }
}

#[cfg(target_os = "wasi")]
fn kill_other(_: &Path) {
    tracing::warn!("QEMU needs a BYO host");
}

/// End a QEMU that isn't a child of ours, but listens where the machine should.
#[cfg(not(target_os = "wasi"))]
fn kill_other(folder: &Path) {
    let socket = sockets(folder).and_then(|s| UnixStream::connect(s.join(CONTROL)));
    match socket.and_then(|s| listener(&s)) {
        // SAFETY: It only takes numbers. The process has the socket open, so its number isn't one of another.
        Ok(process) => drop(unsafe { libc::kill(process, libc::SIGKILL) }),
        Err(e) => tracing::warn!("can't end the machine in {}: {e}", folder.display()),
    }
}

/// The process that has made a socket that we have connected to
#[cfg(not(target_os = "wasi"))]
fn listener(socket: &UnixStream) -> io::Result<libc::pid_t> {
    use std::os::fd::AsRawFd as _;
    #[cfg(target_os = "linux")]
    let (level, name, mut who) = (
        libc::SOL_SOCKET,
        libc::SO_PEERCRED,
        libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        },
    );
    #[cfg(not(target_os = "linux"))]
    let (level, name, mut who) = (libc::SOL_LOCAL, libc::LOCAL_PEERPID, 0 as libc::pid_t);
    let mut size = size_of_val(&who) as libc::socklen_t;
    // SAFETY: `who` and `size` are there for the whole call, and `size` says how large `who` is.
    let result = unsafe {
        let who = (&raw mut who).cast();
        libc::getsockopt(socket.as_raw_fd(), level, name, who, &raw mut size)
    };
    #[cfg(target_os = "linux")]
    let who = who.pid;
    match result {
        0 if who > 1 => Ok(who),
        0 => Err(io::ErrorKind::NotFound.into()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
#[test]
fn who_listens() {
    let path = std::env::temp_dir().join(format!("byo-machines-listens-{}", std::process::id()));
    let _here = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let found = listener(&UnixStream::connect(&path).unwrap()).unwrap();
    assert_eq!(found, std::process::id() as libc::pid_t);
    fs::remove_file(path).unwrap();
}

fn sockets(folder: &Path) -> io::Result<PathBuf> {
    let sockets = system::runtime_folder()?.join(key(folder));
    system::private_subfolder(&sockets)?;
    Ok(sockets)
}

fn why_ended(log: &Path) -> String {
    let text = fs::read(log).unwrap_or_default();
    // Only the end is of interest.
    let start = text.len().saturating_sub(10_000);
    explain(&disk::reason(&String::from_utf8_lossy(&text[start..])))
}

/// What happens often is said in other words than those of QEMU.
fn explain(why: &str) -> String {
    let has = |text: &str| why.contains(text);
    let port = || {
        let (_, rest) = why.split_once("127.0.0.1:")?;
        let port = rest.split(|c: char| !c.is_ascii_digit()).next()?;
        (!port.is_empty()).then(|| port.to_owned())
    };
    if has("host forwarding rule")
        && let Some(port) = port()
    {
        return format!("Port {port} on this computer is already in use.");
    }
    if has("Failed to get") && has("lock") {
        return "Its disk is in use by another program.".to_owned();
    }
    if has("Cannot allocate memory") || has("cannot set up guest memory") {
        return "There isn’t enough free memory.".to_owned();
    }
    why.to_owned()
}

/// Each machine has its own memory for the firmware, which begins as a copy.
#[cfg(not(target_os = "wasi"))]
fn make_firmware(folder: &Path, program: &Program) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let to = folder.join(FIRMWARE);
    let Some((_, from)) = program.firmware.as_ref().filter(|_| !to.exists()) else {
        return Ok(());
    };
    let new = folder.join("firmware.new");
    fs::copy(from, &new)?;
    // That of the system may be read-only.
    fs::set_permissions(&new, fs::Permissions::from_mode(0o600))?;
    fs::rename(new, to)
}

/// Where the disk of a machine is, if it is a whole one
fn disk_of(folder: &Path) -> Result<PathBuf, String> {
    let path = folder.join(Machine::load(folder)?.disk);
    disk::check(&path)?;
    Ok(path)
}

fn look_at_disk(folder: &Path, tool: &Tool) -> Result<Info, String> {
    tool.info(&disk_of(folder)?, Some("qcow2"))
}

fn change_disk(folder: &Path, change: &Change, tool: &Tool) -> Result<(), String> {
    let path = disk_of(folder)?;
    let (result, what) = match change {
        Change::Take(name) => (tool.take_snapshot(&path, name), "take the snapshot"),
        Change::Restore(id) => (tool.restore(&path, id), "restore the snapshot"),
        Change::Delete(name) => (tool.delete_snapshot(&path, name), "delete the snapshot"),
        Change::Grow(size) => (tool.grow(&path, *size), "enlarge the disk"),
    };
    result.map_err(|why| format!("Couldn’t {what}: {}", explain(&why)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Arch, System};

    #[test]
    fn folders_have_short_names() {
        assert_eq!(key(Path::new("")), "cbf29ce484222325");
        assert_eq!(key(Path::new("a")), "af63dc4c8601ec8c");
        assert_ne!(key(Path::new("/a/b")), key(Path::new("/a/c")));
    }

    #[test]
    fn reasons() {
        let port = "Could not set up host forwarding rule 'tcp:127.0.0.1:2222-:22'";
        assert_eq!(
            explain(port),
            "Port 2222 on this computer is already in use."
        );
        let lock = "Failed to get \"write\" lock";
        assert_eq!(explain(lock), "Its disk is in use by another program.");
        assert_eq!(explain("Something else"), "Something else");
    }

    #[test]
    fn which_there_are() {
        let place = std::env::temp_dir().join(format!("byo-machines-list-{}", std::process::id()));
        let save = |folder: &str, name: &str| {
            let folder = machine::new_folder(&place, folder).unwrap();
            let machine = Machine {
                name: name.into(),
                ..Machine::new(System::Linux, Arch::X86, 4, 8192)
            };
            machine.save(&folder).unwrap();
            folder
        };
        save("one", "Zebra");
        save("two", "antelope");
        let broken = save("three", "");
        fs::write(broken.join(machine::FILE), "cpus = 'x'").unwrap();
        fs::create_dir(place.join("something else")).unwrap();
        let all = list(&place);
        let names: Vec<_> = all
            .iter()
            .map(|(folder, _)| machine::name_of(folder))
            .collect();
        assert_eq!(names, ["two", "three", "one"]);
        assert!(all[1].1.is_err());
        fs::remove_dir_all(&place).unwrap();
        assert!(list(&place).is_empty());
    }
}
