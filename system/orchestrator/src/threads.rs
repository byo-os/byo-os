//! The orchestrator without tokio, sockets or signals: the same router, with a thread for each end of a pipe. It is for
//! a browser, and for wherever programs can't start others, see “One process” in `platforms/PLATFORMS.md`.
//!
//! What `command` of a process says is one of these:
//!
//! - `-`: whoever has started us, on `input` and `output`. That is usually the compositor.
//! - the name of one of the [`Programs`] that are in here. It runs as a thread.
//! - otherwise, a program that is started as a process
//!
//! It starts what is in the configuration, once. There is no supervisor that starts it again, nor `?start`, nor sandboxes. If a
//! process that is `essential` ends, or `-`, everything does.
//!
//! What should have a sandbox isn't started. That is only different for threads if the sandbox comes from a `match` for the name of
//! the process: they can do what all of this can, and that is up to the platform, which has all of it in a sandbox of its own.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use byo::byo_vec;
use byo::pipes::{self, Io, Program, pipe};
use byo::scanner::Scanner;

use crate::channel::{TrackedUnboundedReceiver, tracked_unbounded_channel};
use crate::config::{Config, ProcessConfig};
use crate::firewall::{Access, Firewall};
use crate::process::{Collect, Process, ProcessId, ProcessKind, WriteMsg};
use crate::router::{Router, RouterMsg};
use crate::timer::Timers;

/// The command of the process that has started us
pub const PARENT: &str = "-";

const TICK: Duration = Duration::from_secs(1);

/// As much as the main thread of a process usually has
const STACK: usize = 8 << 20;

/// The programs that are in here, by the names that they have as commands
pub type Programs<'a> = &'a [(&'a str, Program)];

enum Said {
    Router(RouterMsg),
    /// Everything that it has written was said before.
    Ended(ProcessId, i32),
}

fn read_from(id: ProcessId, mut from: impl Read, tell: &Sender<Said>) {
    let mut scanner = Scanner::new();
    let to = tell.clone();
    let mut collect = Collect::new(id, move |msg| drop(to.send(Said::Router(msg))));
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => scanner.feed(&buffer[..n], &mut collect),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    let _ = tell.send(Said::Router(RouterMsg::Disconnected { process: id }));
}

fn write_to(
    mut to: impl Write + Send + 'static,
    mut rx: TrackedUnboundedReceiver<WriteMsg>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut frame = Vec::new();
        while let Some(msg) = rx.blocking_recv() {
            msg.write_to(&mut frame);
            if to.write_all(&frame).and_then(|()| to.flush()).is_err() {
                break;
            }
        }
    })
}

/// Start a program in here. Returns where to write what it reads.
fn start_thread(
    id: ProcessId,
    name: &str,
    program: Program,
    args: Vec<String>,
    tell: &Sender<Said>,
) -> std::io::Result<pipes::Writer> {
    let (input, stdin) = pipe();
    let (stdout, output) = pipe();
    let end = output.clone();
    let io = Io {
        input: Box::new(input),
        output: Box::new(output),
        client: name.to_owned(),
    };
    let thread = thread::Builder::new().name(name.to_owned());
    let running = thread.stack_size(STACK).spawn(move || {
        let code = pipes::call(program, io, args);
        // Other threads of it may still be there.
        end.close();
        code
    })?;
    let tell = tell.clone();
    thread::spawn(move || {
        read_from(id, stdout, &tell);
        let code = running.join().unwrap_or(1);
        let _ = tell.send(Said::Ended(id, code));
    });
    Ok(stdin)
}

fn start_process(
    id: ProcessId,
    config: &ProcessConfig,
    program: &str,
    args: &[String],
    tell: &Sender<Said>,
) -> std::io::Result<impl Write + Send + use<>> {
    let mut command = Command::new(program);
    command.args(args).envs(&config.env);
    command.env("BYO_CLIENT", &config.name);
    if let Some(folder) = &config.folder {
        command.current_dir(folder);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn()?;
    let stdin = child.stdin.take().expect("child stdin piped");
    let stdout = child.stdout.take().expect("child stdout piped");
    let tell = tell.clone();
    thread::spawn(move || {
        read_from(id, stdout, &tell);
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
        let _ = tell.send(Said::Ended(id, code));
    });
    Ok(stdin)
}

fn start(
    id: ProcessId,
    config: &ProcessConfig,
    // Whether there is one for its name
    has_sandbox: bool,
    programs: Programs,
    tell: &Sender<Said>,
) -> std::io::Result<Box<dyn Write + Send>> {
    let unsupported = |what: &str| std::io::Error::new(std::io::ErrorKind::Unsupported, what);
    // It must not run with more rights than someone wanted.
    if config.sandbox.is_some() {
        return Err(unsupported("there are no sandboxes here"));
    }
    if config.foreign {
        return Err(unsupported("it has to use the protocol"));
    }
    let mut parts = shlex::split(&config.command)
        .unwrap_or_default()
        .into_iter();
    let program = parts.next().ok_or(std::io::ErrorKind::InvalidInput)?;
    let args: Vec<String> = parts.chain(config.args.iter().cloned()).collect();
    match programs.iter().find(|(name, _)| *name == program) {
        Some(_) if !config.env.is_empty() || config.folder.is_some() => Err(unsupported(
            "a program in the same process can't have variables or a folder of its own",
        )),
        Some((_, run)) => Ok(Box::new(start_thread(id, &config.name, *run, args, tell)?)),
        None if has_sandbox => Err(unsupported(
            "it needs a sandbox, and there are none for processes here",
        )),
        None => Ok(Box::new(start_process(id, config, &program, &args, tell)?)),
    }
}

/// Run until an essential process ends, whose exit code this returns, or whoever is `-`.
pub fn run(
    config: Config,
    programs: Programs,
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
) -> Result<i32, String> {
    let firewall = Firewall::built_in().with(config.firewall);
    let (tell, said) = channel();
    let mut router = Router::new();
    router.permissions.set_kinds(firewall.permissions()?);

    let timer = ProcessId(1);
    let (tx, inbox) = tracked_unbounded_channel("write-timer-service", 512, 256);
    router.add_process(Process {
        id: timer,
        name: "timer-service".into(),
        kind: ProcessKind::InProcess,
        access: Access::all(),
        tx,
    });
    let commands = byo_vec! { #observe timer };
    let from = timer;
    router.handle_now(RouterMsg::Byo { from, commands });

    let mut parent = Some((input, output));
    let mut writer = None;
    let (mut starter, mut essential) = (None, Vec::new());
    for (config, id) in config.process.iter().zip(2..) {
        let id = ProcessId(id);
        let (tx, rx) = tracked_unbounded_channel(format!("write-{}", config.name), 512, 256);
        let kind = match config.command == PARENT {
            true => {
                let (input, output) = parent.take().ok_or("only one process can be “-”")?;
                let tell = tell.clone();
                thread::spawn(move || read_from(id, input, &tell));
                writer = Some(write_to(output, rx));
                starter = Some(id);
                ProcessKind::Attached
            }
            false => {
                let has_sandbox = firewall.sandbox_for(&config.name).is_some();
                let stdin = start(id, config, has_sandbox, programs, &tell);
                let stdin = stdin.map_err(|e| format!("can't start '{}': {e}", config.name))?;
                write_to(stdin, rx);
                ProcessKind::Subprocess
            }
        };
        if config.essential {
            essential.push(id);
        }
        router.add_process(Process {
            id,
            name: config.name.clone(),
            kind,
            access: firewall.access(&config.name, &config.rules, &config.profile)?,
            tx,
        });
    }
    drop(tell);
    let code = route(&mut router, &said, (timer, inbox), starter, &essential);
    // The last output has to arrive before we are gone.
    drop(router);
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(code)
}

fn route(
    router: &mut Router,
    said: &Receiver<Said>,
    (timer, mut inbox): (ProcessId, TrackedUnboundedReceiver<WriteMsg>),
    starter: Option<ProcessId>,
    essential: &[ProcessId],
) -> i32 {
    let mut timers = Timers::default();
    let mut tick = Instant::now() + TICK;
    loop {
        while let Ok(msg) = inbox.try_recv() {
            if let WriteMsg::Byo(commands) = msg {
                timers.take(&commands);
            }
        }
        let now = Instant::now();
        let due = tick.saturating_duration_since(now);
        let wait = timers.next(now).map_or(due, |next| next.min(due));
        match said.recv_timeout(wait) {
            Ok(Said::Router(msg)) => {
                let is_over =
                    matches!(msg, RouterMsg::Disconnected { process } if Some(process) == starter);
                router.handle_now(msg);
                if is_over {
                    return 0;
                }
            }
            Ok(Said::Ended(id, code)) if essential.contains(&id) => return code,
            Ok(Said::Ended(..)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
        let now = Instant::now();
        for commands in timers.expired(now) {
            let from = timer;
            router.handle_now(RouterMsg::Byo { from, commands });
        }
        if now >= tick {
            router.check_timeouts(now);
            tick = now + TICK;
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Written {
        fn wait_for(&self, text: &str) {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let all = String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned();
                if all.contains(text) {
                    return;
                }
                assert!(Instant::now() < until, "no {text:?} in {all:?}");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    const CONFIG: &str = r#"
        [[process]]
        name = "compositor"
        command = "-"
        profile = "compositor"

        [[process]]
        name = "controls"
        command = "sh -c 'printf \"\\033_B#claim button\\033\\\\\"; while read -r line; do case $line in *expand*) printf \"\\033_B.expand 0 { +view root role=button }\\033\\\\\";; esac; done'"
        rules = ["allow claim button"]

        [[process]]
        name = "app-test"
        command = "sh -c 'sleep 0.2; printf \"\\033_B+button save label=Save +timer t delay=50\\033\\\\\"; while read -r line; do case $line in *fire*) printf \"\\033_B+view over\\033\\\\\";; *click*) exit 3;; esac; done'"
        essential = true
    "#;

    /// The same two as threads
    fn controls(mut io: Io, _args: Vec<String>) -> i32 {
        let say = |output: &mut Box<dyn Write + Send>, text: &str| {
            let _ = write!(output, "\x1b_B{text}\x1b\\");
        };
        say(&mut io.output, "#claim button");
        for line in BufReader::new(io.input).lines().map_while(Result::ok) {
            if line.contains("?expand") {
                say(&mut io.output, ".expand 0 { +view root role=button }");
            }
        }
        0
    }

    fn app(io: Io, args: Vec<String>) -> i32 {
        let mut output = io.output;
        assert_eq!(
            (io.client.as_str(), &args[..]),
            ("app-test", &["a b".to_owned()][..])
        );
        thread::sleep(Duration::from_millis(200));
        let _ = write!(
            output,
            "\x1b_B+button save label=Save +timer t delay=50\x1b\\"
        );
        for line in BufReader::new(io.input).lines().map_while(Result::ok) {
            if line.contains("!fire") {
                let _ = write!(output, "\x1b_B+view over\x1b\\");
            } else if line.contains("!click") {
                // Another part of it is still at work, and has the other end.
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(60));
                    drop(output);
                });
                pipes::exit(3);
            }
        }
        0
    }

    #[test]
    fn programs_can_be_threads() {
        let config = r#"
            process = [
                { name = "compositor", command = "-", profile = "compositor" },
                { name = "controls", command = "controls", rules = ["allow claim button"] },
                { name = "app-test", command = "app", args = ["a b"], essential = true },
            ]
        "#;
        let (input, mut tx) = pipe();
        let written = Written::default();
        let output = written.clone();
        let config = Config::parse(config).unwrap();
        let running = thread::spawn(move || {
            run(
                config,
                &[("controls", controls), ("app", app)],
                input,
                output,
            )
        });
        tx.write_all(b"\x1b_B#observe view\x1b\\").unwrap();
        written.wait_for("+view controls:root role=button");
        written.wait_for("+view app-test:over");
        tx.write_all(b"\x1b_B!click 0 app-test:over\x1b\\").unwrap();
        assert_eq!(running.join().unwrap(), Ok(3));
    }

    #[test]
    fn nothing_is_left_out_silently() {
        let run = |more: &str| {
            let config = format!("[[process]]\nname = 'a'\ncommand = 'controls'\n{more}");
            let config = Config::parse(&config).unwrap();
            let programs: Programs = &[("controls", controls)];
            run(config, programs, std::io::empty(), std::io::sink())
        };
        assert!(run("sandbox = 'small'").unwrap_err().contains("sandboxes"));
        assert!(run("env = { A = 'b' }").unwrap_err().contains("variables"));
        assert!(run("foreign = true").is_err());
    }

    #[test]
    fn a_name_can_need_a_sandbox() {
        let run = |command: &str| {
            let config = format!(
                "[[process]]\nname = 'app-x-2'\ncommand = '{command}'\nessential = true
                [[match]]\nprocess = 'app-x*'\nsandbox = 'small'"
            );
            let config = Config::parse(&config).unwrap();
            let programs: Programs = &[("quick", |_, _| 4)];
            run(config, programs, std::io::empty(), std::io::sink())
        };
        // As a process, it would have more rights than others with that name.
        assert!(run("true").unwrap_err().contains("sandbox"));
        assert_eq!(run("quick"), Ok(4));
    }

    #[test]
    fn daemons_and_apps_talk_through_the_router() {
        let (input, mut tx) = pipe();
        let written = Written::default();
        let output = written.clone();
        let config = Config::parse(CONFIG).unwrap();
        let running = thread::spawn(move || run(config, &[], input, output));
        tx.write_all(b"\x1b_B#observe view\x1b\\").unwrap();
        written.wait_for("+view controls:root role=button");
        written.wait_for("+view app-test:over");
        // It is told to end, and its exit code is ours.
        tx.write_all(b"\x1b_B!click 0 app-test:over\x1b\\").unwrap();
        assert_eq!(running.join().unwrap(), Ok(3));
    }

    #[test]
    fn it_ends_with_the_compositor() {
        let (input, tx) = pipe();
        let config = CONFIG.replace("essential = true", "");
        let running = thread::spawn(move || {
            run(
                Config::parse(&config).unwrap(),
                &[],
                input,
                Written::default(),
            )
        });
        drop(tx);
        assert_eq!(running.join().unwrap(), Ok(0));
    }
}
