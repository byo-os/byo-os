//! Says that an app has crashed, and offers to open it again. See "Crashes" in `APPS.md`.

use std::collections::HashSet;
use std::time::Instant;

use byo::Prop;
use byo::tree::ObjectState;

use super::running::{Started, Wish, text};
use super::{Apps, exe};
use byo_kit::out::{flag, val};

/// What the panel shows about it
pub struct Notice {
    pub app: String,
    is_shown: bool,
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
    pub fn tell_crashes(&mut self) {
        let crashes = self.tree.objects_of_type("crash");
        // Anyone can make such objects, but only one knows.
        let crashes = crashes
            .iter()
            .filter_map(|c| Some((c.id.strip_prefix("orchestrator:")?, *c)));
        let crashes: Vec<(&str, &ObjectState)> = crashes.collect();
        let there: HashSet<&str> = crashes.iter().map(|(id, _)| *id).collect();
        let mut new = Vec::new();
        for (id, crash) in crashes
            .iter()
            .filter(|(id, _)| !self.notices.contains_key(*id))
        {
            let process = text(crash, "process");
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
            let reason = text(crash, "reason").replacen(": ", " ", 1);
            new.push(((*id).to_owned(), app, reason, has_shown, told.is_some()));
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
        for (id, app, reason, has_shown, is_shown) in new {
            if is_shown {
                // One about each app is enough.
                let old = self.notices.iter().filter(|(_, n)| n.app == app);
                let old: Vec<String> = old.map(|(id, _)| id.clone()).collect();
                old.iter().for_each(|id| self.close_notice(id));
                self.show_notice(&id, &app, &reason, has_shown);
            }
            self.notices.insert(id, Notice { app, is_shown });
        }
    }

    fn show_notice(&self, id: &str, app: &str, reason: &str, has_shown: bool) {
        let shown = &self.shown[app];
        let name = &shown.app.name;
        let (summary, again) = match has_shown {
            true => (format!("“{name}” quit unexpectedly"), "Reopen"),
            false => (format!("“{name}” could not be opened"), "Try Again"),
        };
        let mut props = vec![
            val("app", name.as_str()),
            val("app-id", shown.app.window_id()),
            val("summary", summary),
            val("body", format!("It ended with {reason}.")),
            val("timeout", "0"),
            flag("default"),
        ];
        props.extend(shown.icon.as_ref().map(|i| i.prop("icon")));
        self.out.batch(|em| {
            em.upsert_with("notification", id, &props, |em| {
                let again = [val("label", again)];
                em.upsert("action", &format!("{id}-reopen"), &again)?;
                let details = [val("label", "Show Details")];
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
        let mut wish = Wish::ours(notice.app.clone());
        wish.seat = byo_kit::props::get(props, "seat").map(str::to_owned);
        let result = match (kind, action) {
            ("close", _) => Ok(()),
            ("activate", "reopen") => self.wish(wish, now),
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
