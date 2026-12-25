//! Starts the configured processes, and starts them again if they crash.
//!
//! The router keeps the state of all objects, so a compositor or daemon that is new
//! gets everything that its predecessor had.
//!
//! Each process that runs has a `process` object, by its name, for those who `#observe`
//! them. It has the flag `not-responding` while that is so.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{error, info, warn};

use byo::byo_vec;
use byo::protocol::Command;

use crate::channel::{TrackedUnboundedReceiver, TrackedUnboundedSender, tracked_unbounded_channel};
use crate::config::ProcessConfig;
use crate::process::{Exit, Process, ProcessId, ProcessKind, signal, spawn_process};
use crate::router::{Router, RouterMsg};

/// How often a process may crash in a row before it counts as broken.
const MAX_CRASHES: u32 = 5;

/// After so many crashes in a row, what a process has saved may be the reason.
const MAX_CRASHES_WITH_STATE: u32 = 2;

/// How long processes may take to end when they are told to.
const END_TIMEOUT: Duration = Duration::from_secs(2);

/// How long to wait before starting processes again.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// After the first crash. It doubles with each crash that follows.
    pub first: Duration,
    /// The longest that it gets.
    pub longest: Duration,
    /// A process that ran for so long works. If it crashes, it is the first time. This has
    /// to be longer than it takes to notice that one doesn't respond.
    pub healthy: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(250),
            longest: Duration::from_secs(30),
            healthy: Duration::from_secs(30),
        }
    }
}

impl Timing {
    fn delay(&self, crashes: u32) -> Duration {
        let factor = 2u32.saturating_pow(crashes.saturating_sub(1));
        self.first.saturating_mul(factor).min(self.longest)
    }
}

/// Why the orchestrator ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// All processes have ended, or an essential one that was done.
    Done,
    /// An essential process keeps crashing.
    Broken,
    /// It was told to.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running {
        id: ProcessId,
        system_id: Option<u32>,
        since: Instant,
    },
    /// It has ended, but the router may still have things of it.
    Leaving {
        id: ProcessId,
        start_at: Option<Instant>,
    },
    Waiting {
        start_at: Instant,
    },
    Ended,
}

struct Service {
    config: ProcessConfig,
    state: State,
    /// In a row.
    crashes: u32,
}

impl Service {
    /// Count a crash. Returns when to start again, if at all.
    fn crashed(&mut self, now: Instant, ran_for: Duration, timing: &Timing) -> Option<Instant> {
        if ran_for >= timing.healthy {
            self.crashes = 0;
        }
        self.crashes += 1;
        let broken = self.config.essential && self.crashes >= MAX_CRASHES;
        (self.config.restart && !broken).then(|| now + timing.delay(self.crashes))
    }
}

pub struct Supervisor {
    services: Vec<Service>,
    timing: Timing,
    id: ProcessId,
    next_id: u32,
    router_tx: TrackedUnboundedSender<RouterMsg>,
    exit_tx: UnboundedSender<Exit>,
    exit_rx: UnboundedReceiver<Exit>,
    end: Option<End>,
}

impl Supervisor {
    /// `next_id` is the first process ID that isn't in use. The supervisor itself has it.
    pub fn new(
        processes: Vec<ProcessConfig>,
        timing: Timing,
        next_id: u32,
        router_tx: TrackedUnboundedSender<RouterMsg>,
    ) -> Self {
        let (exit_tx, exit_rx) = unbounded_channel();
        let service = |config| Service {
            config,
            state: State::Waiting {
                start_at: Instant::now(),
            },
            crashes: 0,
        };
        Self {
            services: processes.into_iter().map(service).collect(),
            timing,
            id: ProcessId(next_id),
            next_id: next_id + 1,
            router_tx,
            exit_tx,
            exit_rx,
            end: None,
        }
    }

    /// Run everything until there is nothing left to run, or until `stop`.
    pub async fn run(
        mut self,
        router: &mut Router,
        router_rx: &mut TrackedUnboundedReceiver<RouterMsg>,
        stop: impl Future<Output = ()>,
    ) -> End {
        // Nothing that it is sent matters.
        let (tx, _) = tracked_unbounded_channel("write-orchestrator", 512, 256);
        router.add_process(Process {
            id: self.id,
            name: "orchestrator".into(),
            kind: ProcessKind::InProcess,
            tx,
        });
        tokio::pin!(stop);
        let end = tokio::select! {
            end = self.supervise(router, router_rx) => end,
            () = &mut stop => End::Stopped,
        };
        self.end_all().await;
        end
    }

    /// End all processes that are left.
    async fn end_all(&mut self) {
        for force in [false, true] {
            for service in &self.services {
                if let State::Running {
                    system_id: Some(system_id),
                    ..
                } = service.state
                {
                    signal(system_id, force);
                }
            }
            let ended = async {
                let is_running = |s: &Service| matches!(s.state, State::Running { .. });
                while self.services.iter().any(is_running)
                    && let Some(exit) = self.exit_rx.recv().await
                {
                    let is_it = |s: &&mut Service| matches!(s.state, State::Running { id, .. } if id == exit.process);
                    if let Some(service) = self.services.iter_mut().find(is_it) {
                        service.state = State::Ended;
                    }
                }
            };
            if tokio::time::timeout(END_TIMEOUT, ended).await.is_ok() {
                return;
            }
        }
    }

    async fn supervise(
        &mut self,
        router: &mut Router,
        router_rx: &mut TrackedUnboundedReceiver<RouterMsg>,
    ) -> End {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
            self.react_to_stuck(router);
            self.start_due(router, Instant::now());
            if let Some(end) = self.end {
                return end;
            }
            // Nothing is worth running just for something that is broken.
            let alive = self.services.iter().any(|s| match s.state {
                State::Running { .. } => true,
                State::Leaving { start_at, .. } => start_at.is_some() && s.crashes < MAX_CRASHES,
                State::Waiting { .. } => s.crashes < MAX_CRASHES,
                State::Ended => false,
            });
            if !alive && !router.has_processes() {
                return End::Done;
            }
            let next_start = self.next_start();
            tokio::select! {
                Some(msg) = router_rx.recv() => router.handle(msg).await,
                Some(exit) = self.exit_rx.recv() => self.exited(exit, Instant::now()),
                now = ticks.tick() => router.check_timeouts(now.into_std()),
                () = tokio::time::sleep_until(next_start.unwrap_or_else(Instant::now).into()),
                    if next_start.is_some() => {}
            }
        }
    }

    /// Show which processes don't respond, and end those that are to run again.
    fn react_to_stuck(&self, router: &mut Router) {
        for (process, is_stuck) in router.liveness.take_changes() {
            let service = self.services.iter().find_map(|s| match s.state {
                State::Running { id, system_id, .. } if id == process => Some((s, system_id)),
                _ => None,
            });
            let Some((service, system_id)) = service else {
                continue;
            };
            let name = service.config.name.as_str();
            if !is_stuck {
                info!("'{name}' responds again");
                self.announce(router, byo_vec! { @process {name} ~not-responding });
                continue;
            }
            warn!("'{name}' doesn't respond");
            self.announce(router, byo_vec! { @process {name} not-responding });
            if service.config.restart
                && let Some(system_id) = system_id
            {
                signal(system_id, true);
            }
        }
    }

    fn announce(&self, router: &mut Router, commands: Vec<Command>) {
        let from = self.id;
        router.handle_now(RouterMsg::Byo { from, commands });
    }

    fn next_start(&self) -> Option<Instant> {
        let starts = self.services.iter().filter_map(|s| match s.state {
            State::Waiting { start_at } => Some(start_at),
            _ => None,
        });
        starts.min()
    }

    fn exited(&mut self, exit: Exit, now: Instant) {
        let service = self.services.iter_mut().find_map(|s| match s.state {
            State::Running { id, since, .. } if id == exit.process => Some((s, since)),
            _ => None,
        });
        let Some((service, since)) = service else {
            return;
        };
        let name = service.config.name.clone();
        let start_at = if exit.success {
            info!("'{name}' has ended");
            None
        } else {
            warn!("'{name}' has crashed ({})", exit.reason);
            service.crashed(now, now - since, &self.timing)
        };
        service.state = State::Leaving {
            id: exit.process,
            start_at,
        };
        let essential = service.config.essential;
        if start_at.is_none() && essential {
            self.end_without(&name, exit.success);
        }
    }

    fn end_without(&mut self, name: &str, done: bool) {
        if done {
            info!("nothing works without '{name}', shutting down");
            self.end = Some(End::Done);
        } else {
            error!("nothing works without '{name}', which is broken, shutting down");
            self.end = Some(End::Broken);
        }
    }

    /// Start what is due. A process has the name of its predecessor, so that has to
    /// be gone from the router first.
    fn start_due(&mut self, router: &mut Router, now: Instant) {
        for i in 0..self.services.len() {
            if let State::Leaving { id, start_at } = self.services[i].state
                && !router.has_process(id)
            {
                self.services[i].state =
                    start_at.map_or(State::Ended, |start_at| State::Waiting { start_at });
                let name = self.services[i].config.name.as_str();
                self.announce(router, byo_vec! { -process {name} });
                if start_at.is_none() {
                    router.forget_saved(name);
                }
            }
            let service = &self.services[i];
            if matches!(service.state, State::Waiting { start_at } if start_at <= now) {
                self.start(i, router, now);
            }
        }
    }

    fn start(&mut self, i: usize, router: &mut Router, now: Instant) {
        let id = ProcessId(self.next_id);
        self.next_id += 1;
        let service = &mut self.services[i];
        let config = &service.config;
        if service.crashes > MAX_CRASHES_WITH_STATE {
            router.forget_saved(&config.name);
        }
        info!(
            "starting '{}' (id={}): {} {:?}",
            config.name, id.0, config.command, config.args
        );
        let spawned = spawn_process(
            id,
            config.name.clone(),
            &config.command,
            &config.args,
            self.router_tx.clone(),
            self.exit_tx.clone(),
        );
        match spawned {
            Ok((process, system_id)) => {
                router.add_process(process);
                service.state = State::Running {
                    id,
                    system_id,
                    since: now,
                };
                let name = service.config.name.clone();
                self.announce(router, byo_vec! { +process {name.as_str()} });
            }
            Err(e) => {
                error!("can't start '{}': {e}", config.name);
                let start_at = service.crashed(now, Duration::ZERO, &self.timing);
                service.state =
                    start_at.map_or(State::Ended, |start_at| State::Waiting { start_at });
                if start_at.is_none() && service.config.essential {
                    let name = service.config.name.clone();
                    self.end_without(&name, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const FAST: Timing = Timing {
        first: Duration::from_millis(1),
        longest: Duration::from_millis(5),
        healthy: Duration::from_secs(60),
    };

    /// A process that runs a shell script. `$LOG` is a file of the test's own.
    fn shell(name: &str, script: &str, options: &str) -> String {
        format!(
            "[[process]]\nname = \"{name}\"\ncommand = \"sh\"\nargs = [\"-c\", '''{script}''']\n{options}\n"
        )
    }

    /// Run processes to the end. Returns that, and what they wrote to `$LOG`.
    async fn run(test: &str, config: &str) -> (End, String) {
        run_until(test, config, std::future::pending()).await
    }

    async fn run_until(test: &str, config: &str, stop: impl Future<Output = ()>) -> (End, String) {
        let log =
            std::env::temp_dir().join(format!("byo-supervisor-{}-{test}", std::process::id()));
        std::fs::write(&log, "").unwrap();
        let config = config.replace("$LOG", log.to_str().unwrap());
        let processes = Config::parse(&config).unwrap().process;
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let supervisor = Supervisor::new(processes, FAST, 1, tx);
        let mut router = Router::new();
        router.liveness.timing = crate::liveness::Timing {
            quiet: Duration::ZERO,
            answer: Duration::from_millis(1500),
        };
        let end = tokio::time::timeout(
            Duration::from_secs(20),
            supervisor.run(&mut router, &mut rx, stop),
        );
        let end = end.await.expect("it doesn't end");
        let written = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        (end, written)
    }

    #[tokio::test]
    async fn crashed_processes_start_again() {
        // It works the third time.
        let script = "echo x >> $LOG; [ $(wc -l < $LOG) -ge 3 ]";
        let (end, log) = run("again", &shell("a", script, "")).await;
        assert_eq!((end, log.lines().count()), (End::Done, 3));
    }

    #[tokio::test]
    async fn processes_that_end_or_must_not_restart_stay_away() {
        let config = shell("a", "echo a >> $LOG", "")
            + &shell("b", "echo b >> $LOG; exit 1", "restart = false");
        let (end, log) = run("stay", &config).await;
        assert_eq!((end, log.lines().count()), (End::Done, 2));
    }

    #[tokio::test]
    async fn broken_processes_dont_keep_it_running() {
        let (end, log) = run("broken", &shell("a", "echo x >> $LOG; kill -9 $$", "")).await;
        assert_eq!(end, End::Done);
        assert_eq!(log.lines().count(), MAX_CRASHES as usize);
    }

    #[tokio::test]
    async fn everything_ends_with_an_essential_process() {
        let other = shell("b", "exec sleep 60", "");
        let essential = "essential = true";
        let config = shell("a", "echo x >> $LOG; exit 1", essential) + &other;
        let (end, log) = run("essential", &config).await;
        assert_eq!(end, End::Broken);
        assert_eq!(log.lines().count(), MAX_CRASHES as usize);

        let (end, _) = run("closed", &(shell("a", "exit 0", essential) + &other)).await;
        assert_eq!(end, End::Done);

        let missing =
            "[[process]]\nname = \"a\"\ncommand = \"/no/such/program\"\nessential = true\n";
        let (end, _) = run("missing", &(missing.to_owned() + &other)).await;
        assert_eq!(end, End::Broken);
    }

    #[tokio::test]
    async fn stuck_processes_start_again_with_what_they_saved() {
        // The first time, it answers a ping, and then nothing any more. What it started
        // has to go away, too. The second time, it prints what it gets.
        let script = r"echo x >> $LOG
            [ $(wc -l < $LOG) -ge 2 ] && { head -c 22 >> $LOG; exit; }
            printf '\033_B#claim t +state s a=1 @state s b=2\033\\'
            head -c 9 > /dev/null
            printf '\033_B!ack ping 0\033\\'
            sleep 60; echo never >> $LOG";
        let (end, log) = run("stuck", &shell("a", script, "")).await;
        assert_eq!(end, End::Done);
        assert!(log.starts_with("x\nx\n"), "{log}");
        assert!(log.contains("+state s a=1 b=2"), "{log}");
    }

    #[tokio::test]
    async fn everything_ends_when_it_is_told_to() {
        // One goes at once, and one doesn't want to.
        let config = shell("a", "sleep 60; echo never >> $LOG", "")
            + &shell(
                "b",
                "trap '' TERM; echo b >> $LOG; while :; do sleep 0.1; done",
                "",
            );
        let start = Instant::now();
        let stop = tokio::time::sleep(Duration::from_millis(500));
        let (end, log) = run_until("told", &config, stop).await;
        assert_eq!((end, log.as_str()), (End::Stopped, "b\n"));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn crashes_count_until_it_works() {
        let config = Config::parse(&shell("a", "", ""))
            .unwrap()
            .process
            .remove(0);
        let state = State::Ended;
        let mut service = Service {
            config,
            state,
            crashes: 0,
        };
        let timing = Timing::default();
        let now = Instant::now();
        let mut wait = |ran_for| {
            let start_at = service.crashed(now, Duration::from_secs(ran_for), &timing);
            (start_at.unwrap() - now).as_millis()
        };
        // The last one is what happens to those that got stuck right away.
        assert_eq!([wait(0), wait(1), wait(18)], [250, 500, 1000]);
        assert_eq!([wait(30), wait(0)], [250, 500]);
        for _ in 0..40 {
            wait(0);
        }
        assert_eq!(wait(0), 30_000);
    }
}
