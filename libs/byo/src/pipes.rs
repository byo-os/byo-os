//! What a program talks to the orchestrator with. That is stdin and stdout, except where programs can't start others, as on
//! iOS: there, daemons and apps are threads of the orchestrator, see “One process” in `platforms/PLATFORMS.md`.
//!
//! A program that can be both has all of its code in a library, with a function that gets an [`Io`]:
//!
//! ```no_run
//! use byo::pipes::Io;
//!
//! pub fn run(io: Io, _args: Vec<String>) -> i32 {
//!     // Give `io.input` to whoever reads, and `io.output` to whoever writes. It ends when the input does.
//!     0
//! }
//!
//! fn main() {
//!     byo::pipes::main("notes", run);
//! }
//! ```
//!
//! Such a program must not use `io::stdin`, `io::stdout`, `std::env::args`, `BYO_CLIENT` or `std::process::exit`, which are about
//! the whole process, but `io`, `args` and [`exit`]. What is `static` is shared with the others. `thread_local` is fine for what only its main thread needs.

use std::any::Any;
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

/// A program that can be a thread, with its arguments. It returns its exit code.
pub type Program = fn(Io, Vec<String>) -> i32;

/// Both ends of a program that it has itself
pub struct Io {
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
    /// What the orchestrator calls it
    pub client: String,
}

impl Io {
    /// Those of this process. `client` is its name if nobody has said another one.
    pub fn of_process(client: &str) -> Self {
        Self {
            input: Box::new(io::stdin()),
            output: Box::new(io::stdout()),
            client: std::env::var("BYO_CLIENT").unwrap_or_else(|_| client.into()),
        }
    }
}

/// Run it as a process of its own, until it ends. All that `main` has to do.
pub fn main(client: &str, program: Program) -> ! {
    // Names of files can be anything, and `args` would panic then.
    let args = std::env::args_os().skip(1);
    let args = args.map(|a| a.to_string_lossy().into_owned()).collect();
    std::process::exit(program(Io::of_process(client), args))
}

/// Some programs are threads here.
static HAS_THREADS: AtomicBool = AtomicBool::new(false);

struct Exit(i32);

/// End this program, from its main thread. Whatever belongs to others in the same process goes on.
/// Another thread of a program only ends itself with this, as nobody can end threads from outside.
pub fn exit(code: i32) -> ! {
    if HAS_THREADS.load(Ordering::Relaxed) {
        // Not a panic, so nobody is told that something went wrong.
        resume_unwind(Box::new(Exit(code)));
    }
    std::process::exit(code)
}

/// Run a program on this thread. Returns its exit code, which is that of a panic in Rust if it has crashed.
pub fn call(program: Program, io: Io, args: Vec<String>) -> i32 {
    HAS_THREADS.store(true, Ordering::Relaxed);
    let code = |why: Box<dyn Any + Send>| why.downcast_ref::<Exit>().map_or(101, |e| e.0);
    catch_unwind(AssertUnwindSafe(|| program(io, args))).unwrap_or_else(code)
}

/// How many writes can wait until someone reads them
const WAITING: usize = 256;

/// A pipe between two threads. Without anyone at one end, the other one gets the end of the file, or an error.
pub fn pipe() -> (Reader, Writer) {
    let (sender, receiver) = sync_channel(WAITING);
    let reader = Reader {
        receiver,
        data: Vec::new(),
        at: 0,
    };
    (reader, Writer(Arc::new(Mutex::new(Some(sender)))))
}

pub struct Reader {
    receiver: Receiver<Vec<u8>>,
    data: Vec<u8>,
    /// How much of that was read
    at: usize,
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        while self.at == self.data.len() {
            match self.receiver.recv() {
                Ok(data) => (self.data, self.at) = (data, 0),
                Err(_) => return Ok(0),
            }
        }
        let count = (&self.data[self.at..]).read(buffer)?;
        self.at += count;
        Ok(count)
    }
}

/// All clones are the same end.
#[derive(Clone)]
pub struct Writer(Arc<Mutex<Option<SyncSender<Vec<u8>>>>>);

impl Writer {
    /// Nothing more can be written, by none of the clones. What was written before still arrives.
    pub fn close(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let sender = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if data.is_empty() {
            return Ok(0);
        }
        let sent = sender.as_ref().map(|s| s.send(data.to_vec()));
        match sent {
            Some(Ok(())) => Ok(data.len()),
            _ => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_keeps_what_was_not_read_yet() {
        let (mut reader, mut writer) = pipe();
        writer.write_all(b"abcde").unwrap();
        writer.write_all(b"f").unwrap();
        let mut buffer = [0; 3];
        assert_eq!(reader.read(&mut buffer).unwrap(), 3);
        assert_eq!(&buffer, b"abc");
        let mut other = writer.clone();
        writer.close();
        assert!(other.write_all(b"x").is_err());
        let mut rest = String::new();
        reader.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "def");
    }

    #[test]
    fn nobody_reads() {
        let (reader, mut writer) = pipe();
        drop(reader);
        let error = writer.write(b"a").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn programs_end_by_themselves() {
        fn copy(mut io: Io, args: Vec<String>) -> i32 {
            let mut text = String::new();
            io.input.read_to_string(&mut text).unwrap();
            write!(io.output, "{}: {text} {}", io.client, args.join(" ")).unwrap();
            if text == "exit" {
                exit(3);
            }
            0
        }
        let run = |text: &str| {
            let (input, mut to) = pipe();
            let (mut from, output) = pipe();
            to.write_all(text.as_bytes()).unwrap();
            to.close();
            let io = Io {
                input: Box::new(input),
                output: Box::new(output),
                client: "a".into(),
            };
            let code = call(copy, io, vec!["b".into(), "c".into()]);
            let mut said = String::new();
            from.read_to_string(&mut said).unwrap();
            (code, said)
        };
        assert_eq!(run("x"), (0, "a: x b c".into()));
        assert_eq!(run("exit"), (3, "a: exit b c".into()));
    }
}
