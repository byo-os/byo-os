//! The orchestrator without tokio, sockets or signals, as it runs in a browser: the same router, with a thread for each
//! end of a pipe. Whoever has started it is the compositor, on stdin and stdout.
//!
//! It starts what is in the configuration, once. There is no supervisor that starts it again, nor `?start`. If a process that
//! is `essential` ends, or the compositor, everything does.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use byo::byo_vec;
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

fn start(
    id: ProcessId,
    config: &ProcessConfig,
    tell: &Sender<Said>,
) -> std::io::Result<impl Write + Send + use<>> {
    let parts = shlex::split(&config.command).unwrap_or_default();
    let Some((program, arguments)) = parts.split_first() else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let mut command = Command::new(program);
    command.args(arguments).args(&config.args).envs(&config.env);
    command.env("BYO_CLIENT", &config.name);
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

/// Run until an essential process ends, whose exit code this returns, or the compositor.
pub fn run(
    config: Config,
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
    let (mut compositor, mut essential) = (None, Vec::new());
    for (config, id) in config.process.iter().zip(2..) {
        let id = ProcessId(id);
        let (tx, rx) = tracked_unbounded_channel(format!("write-{}", config.name), 512, 256);
        let kind = match config.command == PARENT {
            true => {
                let (input, output) = parent.take().ok_or("only one process can be “-”")?;
                let tell = tell.clone();
                thread::spawn(move || read_from(id, input, &tell));
                writer = Some(write_to(output, rx));
                compositor = Some(id);
                ProcessKind::Attached
            }
            false => {
                let stdin = start(id, config, &tell);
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
    let code = route(&mut router, &said, (timer, inbox), compositor, &essential);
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
    compositor: Option<ProcessId>,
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
                let is_over = matches!(msg, RouterMsg::Disconnected { process } if Some(process) == compositor);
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
    use std::sync::{Arc, Mutex};

    /// Something that can be read while the test holds the other end open
    struct Pipe(Receiver<Vec<u8>>);

    impl Read for Pipe {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let Ok(data) = self.0.recv() else {
                return Ok(0);
            };
            buffer[..data.len()].copy_from_slice(&data);
            Ok(data.len())
        }
    }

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

    #[test]
    fn daemons_and_apps_talk_through_the_router() {
        let (tx, rx) = channel();
        let written = Written::default();
        let output = written.clone();
        let config = Config::parse(CONFIG).unwrap();
        let running = thread::spawn(move || run(config, Pipe(rx), output));
        tx.send(b"\x1b_B#observe view\x1b\\".to_vec()).unwrap();
        written.wait_for("+view controls:root role=button");
        written.wait_for("+view app-test:over");
        // It is told to end, and its exit code is ours.
        tx.send(b"\x1b_B!click 0 app-test:over\x1b\\".to_vec())
            .unwrap();
        assert_eq!(running.join().unwrap(), Ok(3));
    }

    #[test]
    fn it_ends_with_the_compositor() {
        let (tx, rx) = channel();
        let config = CONFIG.replace("essential = true", "");
        let running = thread::spawn(move || {
            run(
                Config::parse(&config).unwrap(),
                Pipe(rx),
                Written::default(),
            )
        });
        drop(tx);
        assert_eq!(running.join().unwrap(), Ok(0));
    }
}
