//! A `task`, for whatever takes long, see “Tasks” in `services/DESKTOP.md`. It is shown once that has taken a while, and only
//! what has changed since is sent.
//!
//! ```ignore
//! let props = [val("title", "Copying"), val("unit", "bytes"), val("can", "cancel")];
//! let mut task = Task::new("copy").with(props).after(Duration::from_secs(1));
//! out.page(|page| task.at(done, total, page)); // each time that there is something new
//! out.page(|page| task.end(page));
//! ```

use std::time::{Duration, Instant};

use byo::Prop;

use crate::out::val;
use crate::page::Page;

const KIND: &str = "task";

#[derive(Debug)]
pub struct Task {
    id: String,
    since: Instant,
    wait: Duration,
    /// How it should be
    props: Vec<Prop>,
    /// How it is, if it is shown
    shown: Option<Vec<Prop>>,
}

impl Task {
    /// One that is shown as soon as there is something to say about it
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            since: Instant::now(),
            wait: Duration::ZERO,
            props: Vec::new(),
            shown: None,
        }
    }

    /// What it has from the start, such as `title`, `app-id` and `can`
    pub fn with(mut self, props: impl IntoIterator<Item = Prop>) -> Self {
        self.props.extend(props);
        self
    }

    /// Don't show it before it has taken so long. Nothing happens by itself then, but with the next thing that is said about it.
    pub fn after(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Show it with the next thing that is said about it, however long it has taken.
    pub fn at_once(&mut self) {
        self.wait = Duration::ZERO;
    }

    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// How far it is
    pub fn at<I>(&mut self, done: u64, total: u64, page: &mut Page<I>) {
        let numbers = [
            val("done", done.to_string()),
            val("total", total.to_string()),
        ];
        self.patch(&numbers, page);
    }

    /// Change some of its props, or take them away with `Prop::remove`.
    pub fn patch<I>(&mut self, props: &[Prop], page: &mut Page<I>) {
        for prop in props {
            let old = self.props.iter().position(|p| p.key() == prop.key());
            match (old, prop) {
                (Some(old), Prop::Remove { .. } | Prop::Refer { .. }) => {
                    drop(self.props.remove(old))
                }
                (None, Prop::Remove { .. } | Prop::Refer { .. }) => {}
                (Some(old), new) => self.props[old] = new.clone(),
                (None, new) => self.props.push(new.clone()),
            }
        }
        if self.is_shown() || self.since.elapsed() >= self.wait {
            self.send(page);
        }
    }

    /// Say all that it should have, for those that find that out anew each time.
    pub fn set<I>(&mut self, props: Vec<Prop>, page: &mut Page<I>) {
        self.props = props;
        self.patch(&[], page);
    }

    /// It is shown at once, and stays until someone has seen it, which `!close` says. Nothing can be done with it.
    pub fn failed<I>(&mut self, why: &str, page: &mut Page<I>) {
        self.at_once();
        let props = [
            val("state", "failed"),
            val("status", why),
            Prop::remove("can"),
        ];
        self.patch(&props, page);
    }

    /// It is over, or was seen.
    pub fn end<I>(&mut self, page: &mut Page<I>) {
        if self.shown.take().is_some() {
            page.remove(KIND, &self.id);
        }
    }

    fn send<I>(&mut self, page: &mut Page<I>) {
        let Some(old) = &self.shown else {
            page.put(KIND, &self.id, &self.props);
            self.shown = Some(self.props.clone());
            return;
        };
        let new = self.props.iter().filter(|p| !old.contains(p)).cloned();
        let is_there = |p: &&Prop| self.props.iter().any(|n| n.key() == p.key());
        let gone = old.iter().filter(|p| !is_there(p));
        let changed: Vec<Prop> = new
            .chain(gone.map(|p| Prop::remove(p.key().to_owned())))
            .collect();
        if !changed.is_empty() {
            page.patch(KIND, &self.id, &changed);
            self.shown = Some(self.props.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::flag;

    /// What is written while `f` runs
    fn says(f: impl FnOnce(&mut Page)) -> String {
        let mut page = Page::new(());
        f(&mut page);
        String::from_utf8(page.commands).unwrap().trim().to_owned()
    }

    fn task() -> Task {
        Task::new("t").with([val("title", "Copying"), val("can", "cancel")])
    }

    #[test]
    fn only_what_is_new() {
        let mut task = task();
        assert_eq!(
            says(|p| task.at(0, 9, p)),
            "+task t title=Copying can=cancel done=0 total=9"
        );
        assert_eq!(says(|p| task.at(3, 9, p)), "@task t done=3");
        assert_eq!(says(|p| task.at(3, 9, p)), "");
        let props = [val("state", "paused"), Prop::remove("total")];
        assert_eq!(
            says(|p| task.patch(&props, p)),
            "@task t state=paused ~total"
        );
        let all = vec![val("title", "Copying"), flag("default")];
        assert_eq!(
            says(|p| task.set(all.clone(), p)),
            "@task t default ~can ~done ~state"
        );
        assert_eq!(says(|p| task.set(all, p)), "");
        assert_eq!(says(|p| task.end(p)), "-task t");
        assert_eq!(says(|p| task.end(p)), "");
    }

    #[test]
    fn short_ones_are_never_seen() {
        let mut task = task().after(Duration::from_secs(1000));
        assert_eq!(says(|p| task.at(3, 9, p)), "");
        assert!(!task.is_shown());
        assert_eq!(says(|p| task.end(p)), "");
        // Something has to be said if it didn't work.
        assert_eq!(
            says(|p| task.failed("Full", p)),
            "+task t title=Copying done=3 total=9 state=failed status=Full"
        );
        assert!(task.is_shown());
    }
}
