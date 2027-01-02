//! Where the tools come in: agents start this program once more for each server, which only passes on what they say to the
//! one that is running, over a socket that nobody else can open. The first line says which session it is for.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_acp::mcp::{self, Heard};
use byo_acp::tools::{SOCKET, Servers, TOKEN};
use serde_json::{Value, json};

use super::{ToMain, list};

/// The argument that makes this program pass on what an agent says
pub const BRIDGE: &str = "--mcp";

/// No message is longer than that, nor are there more connections or calls at once.
const LONGEST: u64 = 4 * 1024 * 1024;
const MOST_CONNECTIONS: usize = 64;
const MOST_CALLS: usize = 8;

/// Be the program that an agent starts. Returns once one of both has ended.
pub fn bridge(server: &str) -> io::Result<()> {
    let wanted =
        |name| std::env::var(name).map_err(|_| io::Error::other(format!("{name} isn't set")));
    let mut socket = UnixStream::connect(wanted(SOCKET)?)?;
    let hello = json!({"token": wanted(TOKEN)?, "server": server});
    writeln!(socket, "{hello}")?;
    let mut answers = socket.try_clone()?;
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut socket);
        let _ = socket.shutdown(Shutdown::Write);
    });
    let mut out = io::stdout().lock();
    let mut part = [0; 64 * 1024];
    loop {
        match answers.read(&mut part)? {
            0 => return Ok(()),
            n => {
                out.write_all(&part[..n])?;
                out.flush()?;
            }
        }
    }
}

/// Listen for them, and say what agents have to start.
pub fn listen(main: ToMain) -> io::Result<Servers> {
    let folder = byo_kit::folders::runtime("byo-assistant")?;
    let socket = folder.join(format!("tools-{}", std::process::id()));
    serve(&socket, main)?;
    Ok(Servers {
        program: std::env::current_exe()?,
        words: vec![BRIDGE.to_owned()],
        socket,
        names: list::ALL.iter().map(|(name, _)| *name).collect(),
    })
}

pub fn forget(socket: &Path) {
    let _ = std::fs::remove_file(socket);
}

pub(super) fn serve(socket: &Path, main: ToMain) -> io::Result<()> {
    // One of a program with the same number that has crashed
    forget(socket);
    let listener = UnixListener::bind(socket)?;
    let count = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // There are too many open files, or so.
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            };
            if count.fetch_add(1, Ordering::Relaxed) >= MOST_CONNECTIONS {
                count.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (main, count) = (main.clone(), count.clone());
            std::thread::spawn(move || {
                if let Err(e) = talk(stream, &main) {
                    tracing::debug!("a connection for tools has ended: {e}");
                }
                count.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read_line(from: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    from.take(LONGEST).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') && line.len() as u64 == LONGEST {
        return Err(io::Error::other("a line is too long"));
    }
    String::from_utf8(line).map(Some).map_err(io::Error::other)
}

/// The calls of a connection that nobody has answered yet: the ID of the agent, and ours
type Open = Arc<Mutex<Vec<(Value, u64)>>>;

fn talk(stream: UnixStream, main: &ToMain) -> io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?);
    let hello = read_line(&mut lines)?.unwrap_or_default();
    let hello: Value = serde_json::from_str(&hello)?;
    let token = hello["token"].as_str().unwrap_or_default().to_owned();
    let Some(server) = list::server(hello["server"].as_str().unwrap_or_default()) else {
        return Err(io::Error::other("there is no such server"));
    };
    let (tell, hear) = mpsc::channel();
    let first = token.clone();
    main(Box::new(move |engine, _| {
        let _ = tell.send(engine.session_of(&first).is_some());
    }));
    if !hear.recv().unwrap_or(false) {
        return Err(io::Error::other("there is no such session"));
    }
    let out = Arc::new(Mutex::new(stream));
    let write = |value: &Value| writeln!(lock(&out), "{value}");
    let open: Open = Arc::default();
    let result = loop {
        let line = match read_line(&mut lines) {
            Ok(Some(line)) => line,
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        };
        match server.hear(&line) {
            Heard::Nothing => {}
            Heard::Answer(value) => write(&value)?,
            Heard::Cancel(id) => {
                let found = lock(&open).iter().find(|(i, _)| *i == id).map(|(_, c)| *c);
                if let Some(call) = found {
                    main(Box::new(move |engine, tools| tools.cancel(call, engine)));
                }
            }
            Heard::Call { id, .. } if lock(&open).len() >= MOST_CALLS => {
                let busy = "Too many calls at once. Wait for the others first.";
                write(&mcp::answer(&id, Err(busy.to_owned())))?;
            }
            Heard::Call { id, name, input } => {
                let (out, open) = (out.clone(), open.clone());
                let token = token.clone();
                main(Box::new(move |engine, tools| {
                    // Someone else has the session now, or nobody.
                    let Some(key) = engine.session_of(&token) else {
                        let over = mcp::answer(&id, Err("This session is over.".to_owned()));
                        // It may not read yet, and this thread has other things to do.
                        std::thread::spawn(move || drop(writeln!(lock(&out), "{over}")));
                        return;
                    };
                    let (to, done) = (open.clone(), id.clone());
                    // The call can't be done before its number is there, as that needs this thread, too.
                    let mut open = lock(&to);
                    let to = to.clone();
                    let call = tools.call(key, name, input, move |outcome| {
                        lock(&to).retain(|(i, _)| *i != done);
                        let _ = writeln!(lock(&out), "{}", mcp::answer(&done, outcome));
                    });
                    open.push((id, call));
                }));
            }
        }
    };
    // Nobody is there any more who wants to know.
    let left: Vec<u64> = lock(&open).iter().map(|(_, call)| *call).collect();
    main(Box::new(move |engine, tools| {
        left.into_iter().for_each(|call| tools.cancel(call, engine));
    }));
    result
}

/// Whether this program was only started to pass something on
pub fn asked_for(args: &[String]) -> Option<&str> {
    match args {
        [first, server, ..] if first == BRIDGE => Some(server),
        _ => None,
    }
}

/// For tests
#[cfg(test)]
pub fn place(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("byo-tools-{}-{name}", std::process::id()))
}
