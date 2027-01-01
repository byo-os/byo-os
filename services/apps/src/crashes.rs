//! Says that an app has crashed, and offers to open it again. See "Crashes" in `APPS.md`.

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo::Prop;
use byo::tree::ObjectState;

use super::running::{Started, Wish, text};
use super::{Apps, exe};
use byo_kit::out::{flag, val};
use byo_kit::tr;

/// The app for reports, see `FEEDBACK.md`
const FEEDBACK: &str = "byo-feedback";

/// A service that crashes again and again is only told about once in this time.
const QUIET: Duration = Duration::from_secs(600);

/// We may have crashed ourselves, and hear of all that has crashed before then.
const NEWS: u64 = 60;

/// What the panel shows about it
pub struct Notice {
    pub app: String,
    /// The process, if it is a part of the desktop
    service: String,
    since: Instant,
    /// Reports can be made about our own programs. This is what `byo-feedback` opens.
    report: Option<String>,
    is_shown: bool,
}

/// Whether that was a moment ago
fn is_news(crash: &ObjectState) -> bool {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |t| t.as_secs());
    let time: Option<u64> = text(crash, "time").parse().ok();
    time.is_none_or(|t| t + NEWS > now)
}

/// Whether nobody wanted it to end like this. Many programs have an exit status without meaning
/// anything by it, so that only counts if there was nothing to see of them.
fn is_unexpected(signal: Option<i32>, code: Option<i32>, has_shown: bool, is_wine: bool) -> bool {
    if is_wine && code.is_some_and(exe::is_crash) {
        return true;
    }
    // Shells add 128 to the signal that ended what they ran.
    let signal = signal.or_else(|| code.filter(|c| (129..160).contains(c)).map(|c| c - 128));
    match (signal, code) {
        // SIGHUP, SIGINT and SIGTERM, which are for telling something to end
        (Some(signal), _) => ![1, 2, 15].contains(&signal),
        // Panics in Rust, and what shells can't run
        (None, Some(101 | 126 | 127)) => true,
        _ => !has_shown,
    }
}

impl Apps {
    /// Tell people about crashes that are new. `started` has to have those that have just ended.
    pub fn tell_crashes(&mut self, now: Instant) {
        let crashes = self.tree.objects_of_type("crash");
        // Anyone can make such objects, but only one knows.
        let crashes = crashes
            .iter()
            .filter_map(|c| Some((c.id.strip_prefix("orchestrator:")?, *c)));
        let crashes: Vec<(&str, &ObjectState)> = crashes.collect();
        let there: HashSet<&str> = crashes.iter().map(|(id, _)| *id).collect();
        let mut new = Vec::new();
        let mut services = Vec::new();
        for (id, crash) in crashes
            .iter()
            .filter(|(id, _)| !self.notices.contains_key(*id))
        {
            let process = text(crash, "process");
            if crash.props.contains_key("service") {
                let restarts = crash.props.contains_key("restarts");
                services.push((
                    (*id).to_owned(),
                    process.to_owned(),
                    restarts,
                    is_news(crash),
                ));
                continue;
            }
            let started = self.started.iter().find(|s| s.process == process);
            let number = |name| text(crash, name).parse().ok();
            let has_shown = started.is_some_and(|s| s.has_shown);
            let told = started.filter(|s| {
                let Some(shown) = self.shown.get(&s.app) else {
                    return false;
                };
                let commands = shown.app.commands(None, &[]).unwrap_or_default();
                let is_wine = commands.iter().any(|c| exe::is_wine(c));
                is_unexpected(number("signal"), number("code"), has_shown, is_wine)
                    && !self.is_leaving(&s.app)
            });
            let app = started.map(|s: &Started| s.app.clone()).unwrap_or_default();
            new.push(((*id).to_owned(), app, has_shown, told.is_some()));
        }
        let gone = self
            .notices
            .keys()
            .filter(|id| !there.contains(id.as_str()));
        let gone: Vec<String> = gone.cloned().collect();
        for id in gone {
            self.close_notice(&id);
            self.notices.remove(&id);
        }
        for (id, app, has_shown, is_shown) in new {
            if is_shown {
                // One about each app is enough.
                let old = self.notices.iter().filter(|(_, n)| n.app == app);
                let old: Vec<String> = old.map(|(id, _)| id.clone()).collect();
                old.iter().for_each(|id| self.close_notice(id));
                self.show_notice(&id, &app, has_shown);
            }
            let notice = Notice {
                report: self.report_of(&id, &app),
                app,
                service: String::new(),
                since: now,
                is_shown,
            };
            self.notices.insert(id, notice);
        }
        for (id, service, restarts, is_news) in services {
            let mut same = self.notices.values().filter(|n| n.service == service);
            let is_told = same.any(|n| now.duration_since(n.since) < QUIET);
            let is_shown = is_news && !is_told;
            let report = self.shown.contains_key(FEEDBACK);
            let report = report.then(|| format!("{FEEDBACK}:{id}"));
            if is_shown {
                self.show_service_notice(&id, &service, restarts, report.is_some());
            }
            let notice = Notice {
                app: String::new(),
                service,
                since: now,
                report,
                is_shown,
            };
            self.notices.insert(id, notice);
        }
    }

    /// What `byo-feedback` opens for a crash of one of our apps
    fn report_of(&self, id: &str, app: &str) -> Option<String> {
        let shown = self.shown.get(app)?;
        let is_ours = shown.app.is_native && app.starts_with("byo-");
        let can_report = is_ours && self.shown.contains_key(FEEDBACK);
        can_report.then(|| format!("{FEEDBACK}:{id}?app={app}"))
    }

    /// A part of the desktop has crashed. Nothing has to be done, so this goes away by itself.
    fn show_service_notice(&self, id: &str, service: &str, restarts: bool, can_report: bool) {
        let name = service.rsplit(':').next().unwrap_or(service);
        let body = match restarts {
            true => tr!("The service “{name}” was restarted.", name),
            false => tr!("The service “{name}” is no longer running.", name),
        };
        let mut props = vec![
            val("app", "BYO/OS"),
            val("summary", tr!("A part of the desktop quit unexpectedly")),
            val("body", body),
        ];
        props.extend(can_report.then(|| flag("default")));
        self.out.batch(|em| {
            em.upsert_with("notification", id, &props, |em| {
                if !can_report {
                    return Ok(());
                }
                // Translators: A button that opens a window to report the crash
                let report = [val("label", tr!("Report…"))];
                em.upsert("action", &format!("{id}-report"), &report)
            })
        });
    }

    /// How it ended is only in the details, as that means nothing to most people.
    fn show_notice(&self, id: &str, app: &str, has_shown: bool) {
        let shown = &self.shown[app];
        let name = &shown.app.name;
        let (summary, again) = match has_shown {
            // Translators: A button that opens the app again
            true => (tr!("“{name}” quit unexpectedly", name), tr!("Reopen")),
            false => (tr!("“{name}” couldn’t be opened", name), tr!("Try Again")),
        };
        let mut props = vec![
            val("app", name.as_str()),
            val("app-id", shown.app.window_id()),
            val("summary", summary),
            val("timeout", "0"),
            flag("default"),
        ];
        props.push(val("icon", format!("app:{app}")));
        let can_report = self.report_of(id, app).is_some();
        self.out.batch(|em| {
            em.upsert_with("notification", id, &props, |em| {
                let again = [val("label", again)];
                em.upsert("action", &format!("{id}-reopen"), &again)?;
                if can_report {
                    let report = [val("label", tr!("Report…"))];
                    return em.upsert("action", &format!("{id}-report"), &report);
                }
                let details = [val("label", tr!("Show Details"))];
                em.upsert("action", &format!("{id}-details"), &details)
            })
        });
    }

    fn close_notice(&mut self, id: &str) {
        let notice = self.notices.get_mut(id);
        if notice.is_some_and(|n| std::mem::take(&mut n.is_shown)) {
            self.out.batch(|em| em.destroy("notification", id));
        }
    }

    /// Someone has clicked on one, or closed it. `false` if it isn't one.
    pub fn notice_event(&mut self, kind: &str, target: &str, props: &[Prop], now: Instant) -> bool {
        let (id, action) = target.split_once('-').unwrap_or((target, "details"));
        let Some(notice) = self.notices.get(id).filter(|n| n.is_shown) else {
            return false;
        };
        let report = notice.report.clone();
        // A click on the notification itself leads to where one can do more about it.
        let action = match (&report, action) {
            (Some(_), "details") => "report",
            (_, action) => action,
        };
        let mut wish = Wish::ours(notice.app.clone());
        wish.seat = byo_kit::props::get(props, "seat").map(str::to_owned);
        wish.from = byo_kit::opening::place(props);
        let result = match (kind, action) {
            ("close", _) => Ok(()),
            ("activate", "reopen") => self.wish(wish, now),
            ("activate", "report") => {
                wish.app = FEEDBACK.to_owned();
                wish.items.extend(report);
                self.wish(wish, now)
            }
            ("activate", "details") => self.show_console(format!("orchestrator:{id}"), wish),
            _ => return false,
        };
        if let Err(e) = result {
            tracing::warn!("can't {action} what has crashed: {e}");
        }
        self.close_notice(id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_unexpected() {
        assert!(is_unexpected(Some(11), None, true, false));
        assert!(is_unexpected(None, Some(139), true, false));
        assert!(is_unexpected(None, Some(101), true, false));
        assert!(!is_unexpected(Some(15), None, false, false));
        assert!(!is_unexpected(None, Some(130), false, false));
        assert!(!is_unexpected(None, Some(1), true, false));
        assert!(is_unexpected(None, Some(1), false, false));
        // An access violation in Wine
        assert!(is_unexpected(None, Some(5), true, true));
        assert!(!is_unexpected(None, Some(5), true, false));
    }
}
