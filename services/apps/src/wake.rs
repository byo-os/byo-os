//! Apps that do something for a moment while nobody uses them, such as getting news. `byo-background` decides when, with
//! `?wake`. They get no window, and end when they are done, when their time is over, or once someone opens the app.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::get;

use crate::Apps;
use crate::running::text;

/// What an app is started with for that
const ARGUMENT: &str = "--background";

/// How long one has, in seconds, if nothing else is said, and at most
const USUAL: u64 = 120;
const MOST: u64 = 600;

/// The same with a `task`, such as a download, which people can see and stop
const WITH_TASK: Duration = Duration::from_secs(30 * 60);

/// An app that was woken
pub struct Wake {
    app: String,
    /// The number of the question, which is answered when it is over
    seq: u64,
    /// The number of ours for `?start`
    start: u64,
    /// Once it runs
    process: Option<String>,
    since: Instant,
    time: Duration,
    /// Why it was told to end
    ending: Option<&'static str>,
}

impl Wake {
    pub fn app(&self) -> &str {
        &self.app
    }
}

impl Apps {
    /// Start an app in the background. The answer comes when it is over.
    pub fn wake(
        &mut self,
        seq: u64,
        target: &str,
        props: &[Prop],
        now: Instant,
    ) -> Result<(), String> {
        let app = &self.shown.get(target).ok_or("not-found")?.app;
        if app.background.is_none() {
            return Err("invalid".into());
        }
        let is_there = self.wakes.iter().any(|w| w.app == target)
            || self.started.iter().any(|s| s.app == target)
            || self.is_asked_for(target)
            || self.native(target).is_some();
        if is_there {
            return Err("running".into());
        }
        let commands = app.commands(None, &[]).ok_or("invalid")?;
        let mut words = commands.into_iter().next().ok_or("invalid")?;
        words.push(ARGUMENT.to_owned());
        let words = shlex::try_join(words.iter().map(String::as_str));
        let mut start = vec![
            val("name", target),
            val("command", words.map_err(|e| e.to_string())?),
            flag("background"),
        ];
        start.extend(app.folder().map(|f| val("folder", f)));
        if !app.sandbox.is_empty() {
            start.push(val("sandbox", app.sandbox.as_str()));
        }
        let number = self.next;
        self.next += 1;
        self.out
            .batch(|em| em.request("start", number, "orchestrator:session", &start));
        let time = get(props, "seconds").and_then(|s| s.parse().ok());
        self.wakes.push(Wake {
            app: target.to_owned(),
            seq,
            start: number,
            process: None,
            since: now,
            time: Duration::from_secs(time.unwrap_or(USUAL).min(MOST)),
            ending: None,
        });
        Ok(())
    }

    /// The answer to `?start`. Returns whether it was for one of these.
    pub fn is_awake(&mut self, start: u64, props: &[Prop]) -> bool {
        let Some(at) = self.wakes.iter().position(|w| w.start == start) else {
            return false;
        };
        let Some(process) = get(props, "process") else {
            let wake = self.wakes.remove(at);
            let error = get(props, "error").unwrap_or("failed");
            self.answer("wake", wake.seq, &[val("error", error)]);
            return true;
        };
        self.wakes[at].process = Some(process.to_owned());
        // Someone has opened it in the meantime.
        if self.wakes[at].ending.is_some() {
            self.end(process, false);
        }
        true
    }

    /// Whether an object is of an app that only does something in the background
    pub fn is_in_background(&self, id: &str) -> bool {
        let client = id.split(':').next().unwrap_or_default();
        let mut processes = self.wakes.iter().filter_map(|w| w.process.as_deref());
        processes.any(|p| p.strip_prefix("orchestrator:") == Some(client))
    }

    /// Someone wants to use an app, which two processes of it would only make difficult. Returns whether to wait for one to end.
    pub fn stop_waking(&mut self, app: &str) -> bool {
        let Some(wake) = self.wakes.iter_mut().find(|w| w.app == app) else {
            return false;
        };
        if wake.ending.is_none() {
            wake.ending = Some("opened");
            if let Some(process) = wake.process.clone() {
                self.end(&process, false);
            }
        }
        true
    }

    /// Whether one of them has something to do that people can see
    fn has_task(&self, process: &str) -> bool {
        let client = process.strip_prefix("orchestrator:").unwrap_or(process);
        let tasks = self.tree.objects_of_type("task").into_iter();
        let mut tasks = tasks.filter(|t| t.id.split(':').next() == Some(client));
        tasks.any(|t| !matches!(text(t, "state"), "done" | "failed" | "paused"))
    }

    /// Say which are over, and end those whose time is.
    pub fn follow_wakes(&mut self, now: Instant) {
        let (over, mut left): (Vec<Wake>, Vec<Wake>) = std::mem::take(&mut self.wakes)
            .into_iter()
            .partition(|w| w.process.as_ref().is_some_and(|p| !self.runs(p)));
        for wake in over {
            let crashes = self.tree.objects_of_type("crash");
            let has_crashed = crashes
                .iter()
                .any(|c| Some(text(c, "process")) == wake.process.as_deref());
            let error = wake.ending.or(has_crashed.then_some("crashed"));
            let error: Vec<Prop> = error.map(|e| val("error", e)).into_iter().collect();
            self.answer("wake", wake.seq, &error);
        }
        for wake in &mut left {
            let Some(process) = wake.process.clone().filter(|_| wake.ending.is_none()) else {
                continue;
            };
            let is_late = now >= wake.since + wake.time;
            if is_late && (now >= wake.since + WITH_TASK || !self.has_task(&process)) {
                wake.ending = Some("timeout");
                self.end(&process, false);
            }
        }
        self.wakes = left;
    }

    /// When the time of one is over
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let left = self.wakes.iter().filter(|w| w.ending.is_none());
        // With a task, it is looked at now and then.
        let soon = now + Duration::from_secs(10);
        left.map(|w| (w.since + w.time).max(soon)).min()
    }
}
