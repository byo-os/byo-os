//! Starts the configured processes, and starts them again if they crash.
//!
//! The router keeps the state of all objects, so a compositor or daemon that is new
//! gets everything that its predecessor had.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{error, info, warn};

use crate::channel::{TrackedUnboundedReceiver, TrackedUnboundedSender};
use crate::config::ProcessConfig;
use crate::process::{Exit, ProcessId, spawn_process};
use crate::router::{Router, RouterMsg};

/// How often a process may crash in a row before it counts as broken.
const MAX_CRASHES: u32 = 5;

/// How long to wait before starting processes again.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// After the first crash. It doubles with each crash that follows.
    pub first: Duration,
    /// The longest that it gets.
    pub longest: Duration,
    /// A process that ran for so long works. If it crashes, it is the first time.
    pub healthy: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(250),
            longest: Duration::from_secs(30),
            healthy: Duration::from_secs(10),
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running {
        id: ProcessId,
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
    next_id: u32,
    router_tx: TrackedUnboundedSender<RouterMsg>,
    exit_tx: UnboundedSender<Exit>,
    exit_rx: UnboundedReceiver<Exit>,
    end: Option<End>,
}

impl Supervisor {
    /// `next_id` is the first process ID that isn't in use.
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
            next_id,
            router_tx,
            exit_tx,
            exit_rx,
            end: None,
        }
    }

    /// Run everything until there is nothing left to run.
    pub async fn run(
        mut self,
        router: &mut Router,
        router_rx: &mut TrackedUnboundedReceiver<RouterMsg>,
    ) -> End {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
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

    fn next_start(&self) -> Option<Instant> {
        let starts = self.services.iter().filter_map(|s| match s.state {
            State::Waiting { start_at } => Some(start_at),
            _ => None,
        });
        starts.min()
    }

    fn exited(&mut self, exit: Exit, now: Instant) {
        let service = self.services.iter_mut().find_map(|s| match s.state {
            State::Running { id, since } if id == exit.process => Some((s, since)),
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
            let service = &mut self.services[i];
            if let State::Leaving { id, start_at } = service.state
                && !router.has_process(id)
            {
                service.state =
                    start_at.map_or(State::Ended, |start_at| State::Waiting { start_at });
            }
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
            Ok(process) => {
                router.add_process(process);
                service.state = State::Running { id, since: now };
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
    use crate::channel::tracked_unbounded_channel;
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
        let log =
            std::env::temp_dir().join(format!("byo-supervisor-{}-{test}", std::process::id()));
        std::fs::write(&log, "").unwrap();
        let config = config.replace("$LOG", log.to_str().unwrap());
        let processes = Config::parse(&config).unwrap().process;
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let supervisor = Supervisor::new(processes, FAST, 1, tx);
        let mut router = Router::new();
        let end = tokio::time::timeout(
            Duration::from_secs(20),
            supervisor.run(&mut router, &mut rx),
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
        assert_eq!([wait(0), wait(1), wait(9)], [250, 500, 1000]);
        assert_eq!([wait(10), wait(0)], [250, 500]);
        for _ in 0..40 {
            wait(0);
        }
        assert_eq!(wait(0), 30_000);
    }
}
