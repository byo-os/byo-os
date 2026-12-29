//! Apps that have something to be found, which say so with a `search-source`. We ask for it, part by part, whenever they say
//! that it has changed. This only decides whom to ask when, and doesn't trust what they say.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::props::{get, has};

use crate::extract::clean;
use crate::private::{Known, Part};
use crate::results::Item;

/// How many items one part has
pub const PART: usize = 200;
/// How long to wait after a change, as there are often more of them
const QUIET: Duration = Duration::from_secs(5);
/// How long one may take to answer
const PATIENCE: Duration = Duration::from_secs(60);
const LONGEST_CURSOR: usize = 250;
/// In one go. A source that always says that there is more would keep us busy for ever.
const MOST_PARTS: usize = 5000;
/// Everything in one answer
pub const LARGEST_PART: u64 = 16 << 20;
const MOST_SOURCES: usize = 100;

/// Those who must never be asked, whatever the firewall says
const NEVER: [&str; 4] = ["passwords", "keyring", "clipboard", "clipboard-history"];

#[derive(Debug, Clone, PartialEq)]
enum State {
    /// Nothing is new.
    Quiet,
    Due(Instant),
    Asked {
        seq: u64,
        since: String,
        at: Instant,
    },
    /// It was answered, and what was in it is being written down.
    Storing {
        since: String,
    },
}

#[derive(Debug, Clone)]
pub struct Source {
    pub label: String,
    /// The app that opens what is in it
    pub app: String,
    version: String,
    pub is_live: bool,
    state: State,
    parts: usize,
    fails: u32,
}

/// Something to ask for
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub source: String,
    pub seq: u64,
    pub since: String,
}

/// What to do with an answer
#[derive(Debug)]
pub enum Answer {
    /// Read its items, put them into the database, and then call [`Sources::stored`].
    Store {
        source: String,
        since: String,
        part: Part,
        data: Data,
    },
    /// It doesn't know the cursor any more. Forget that, and call [`Sources::stored`].
    Reset { source: String },
}

/// Where the items are
#[derive(Debug, PartialEq)]
pub enum Data {
    Inline(String),
    /// Shared memory
    Path(String),
}

impl Data {
    /// This reads the memory of someone else, so it can take a while.
    pub fn items(self) -> Vec<Item> {
        let text = match self {
            Self::Inline(text) => text,
            Self::Path(path) => match byo::memory::read(&path, LARGEST_PART) {
                Ok(data) => String::from_utf8_lossy(&data).into_owned(),
                Err(e) => {
                    tracing::warn!("can't read what a source has: {e}");
                    return Vec::new();
                }
            },
        };
        Item::parse_all(&text, PART)
    }
}

/// Only shared memory, or a source could have us read files that it may not read itself
pub fn is_memory(path: &str) -> bool {
    if cfg!(target_os = "macos") {
        let folder = std::env::temp_dir();
        let inside = std::path::Path::new(path).strip_prefix(&folder);
        // `byo-shared-501/…`, without any way out of it
        return inside.is_ok_and(|p| {
            let is_plain = p
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            is_plain && p.to_str().is_some_and(|p| p.starts_with("byo-shared-"))
        });
    }
    let parts: Vec<&str> = path.split('/').collect();
    let is_number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    matches!(parts[..], ["", "proc", process, "fd", file] if is_number(process) && is_number(file))
}

#[derive(Default)]
pub struct Sources {
    all: BTreeMap<String, Source>,
    seq: u64,
}

impl Sources {
    /// One is there, or has changed. `known` is what we have from it.
    pub fn upsert(&mut self, id: &str, props: &[Prop], known: &Known, now: Instant) {
        let client = id.split(':').next().unwrap_or_default();
        if NEVER.contains(&client) || !self.all.contains_key(id) && self.all.len() >= MOST_SOURCES {
            tracing::warn!("not searching in {id}");
            return;
        }
        let text = |key| clean(get(props, key).unwrap_or_default(), 200).replace('\n', " ");
        let version = text("version");
        let source = self.all.entry(id.to_owned()).or_insert_with(|| Source {
            label: String::new(),
            app: String::new(),
            // It isn't new if nothing has happened since we were here.
            version: known.version.clone(),
            is_live: false,
            state: State::Quiet,
            parts: 0,
            fails: 0,
        });
        source.label = text("label");
        source.app = text("app-id");
        source.is_live = has(props, "live");
        let is_unfinished = source.state == State::Quiet && known.version.is_empty();
        let is_other = source.version != version || is_unfinished;
        source.version = version;
        // While it answers, the version is looked at again at the end.
        if is_other && !source.is_live && matches!(source.state, State::Quiet) {
            source.state = State::Due(now + QUIET);
        }
    }

    /// The object is gone, but what it had stays.
    pub fn gone(&mut self, id: &str) {
        self.all.remove(id);
    }

    pub fn get(&self, id: &str) -> Option<&Source> {
        self.all.get(id)
    }

    /// Those that are asked for each question
    pub fn live(&self) -> impl Iterator<Item = (&String, &Source)> {
        self.all.iter().filter(|(_, s)| s.is_live)
    }

    fn retry(source: &mut Source, now: Instant) {
        const PAUSES: [u64; 4] = [60, 300, 1800, 7200];
        let pause = PAUSES[(source.fails as usize).min(PAUSES.len() - 1)];
        source.fails += 1;
        source.parts = 0;
        source.state = State::Due(now + Duration::from_secs(pause));
    }

    /// Whom to ask now. `cursor` says where we are with one, or `None` if it shouldn't be asked.
    pub fn ask(&mut self, now: Instant, cursor: impl Fn(&str) -> Option<String>) -> Vec<Ask> {
        let mut asks = Vec::new();
        for (id, source) in &mut self.all {
            if let State::Asked { at, .. } = source.state
                && now.duration_since(at) >= PATIENCE
            {
                Self::retry(source, now);
            }
            if !matches!(source.state, State::Due(at) if at <= now) {
                continue;
            }
            let Some(since) = cursor(id) else {
                source.state = State::Quiet;
                continue;
            };
            self.seq += 1;
            source.state = State::Asked {
                seq: self.seq,
                since: since.clone(),
                at: now,
            };
            asks.push(Ask {
                source: id.clone(),
                seq: self.seq,
                since,
            });
        }
        asks
    }

    /// When to call [`Self::ask`] again
    pub fn next(&self) -> Option<Instant> {
        let next = self.all.values().filter_map(|s| match s.state {
            State::Due(at) => Some(at),
            State::Asked { at, .. } => Some(at + PATIENCE),
            _ => None,
        });
        next.min()
    }

    pub fn answered(&mut self, seq: u64, props: &[Prop], now: Instant) -> Option<Answer> {
        let is_it = |s: &Source| matches!(s.state, State::Asked { seq: asked, .. } if asked == seq);
        let (id, source) = self.all.iter_mut().find(|(_, s)| is_it(s))?;
        let State::Asked { since, .. } = std::mem::replace(&mut source.state, State::Quiet) else {
            return None;
        };
        if has(props, "reset") && !since.is_empty() {
            source.state = State::Storing { since };
            source.parts = 0;
            return Some(Answer::Reset { source: id.clone() });
        }
        let next = get(props, "next").unwrap_or_default().to_owned();
        let data = match (get(props, "path"), get(props, "items")) {
            (Some(path), _) if is_memory(path) => Data::Path(path.to_owned()),
            (None, items) => Data::Inline(items.unwrap_or_default().to_owned()),
            _ => {
                tracing::warn!("{id} gave a path that isn't shared memory");
                Self::retry(source, now);
                return None;
            }
        };
        let has_more = has(props, "more");
        source.parts += 1;
        // One that doesn't get anywhere would be asked the same again and again.
        let is_stuck = has_more && next == since || source.parts > MOST_PARTS;
        if get(props, "error").is_some() || next.len() > LONGEST_CURSOR || is_stuck {
            tracing::warn!("{id} didn't answer in a way that makes sense");
            Self::retry(source, now);
            return None;
        }
        source.state = State::Storing {
            since: since.clone(),
        };
        Some(Answer::Store {
            source: id.clone(),
            since,
            part: Part {
                items: Vec::new(),
                next,
                has_more,
                version: source.version.clone(),
            },
            data,
        })
    }

    /// A part is in the database now, or couldn't be put there. `known` is what we have after that.
    pub fn stored(&mut self, id: &str, is_ok: bool, has_more: bool, known: &Known, now: Instant) {
        let Some(source) = self.all.get_mut(id) else {
            return;
        };
        if !matches!(source.state, State::Storing { .. }) {
            return;
        }
        if !is_ok {
            Self::retry(source, now);
            return;
        }
        if has_more {
            // Not all at once, as others want to be asked as well.
            source.state = State::Due(now + Duration::from_millis(50));
            return;
        }
        source.fails = 0;
        source.parts = 0;
        source.state = match known.version == source.version {
            true => State::Quiet,
            // It has changed while it answered.
            false => State::Due(now + QUIET),
        };
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::{flag, val};

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn known(version: &str) -> Known {
        Known {
            cursor: "c".into(),
            version: version.into(),
        }
    }

    fn mail(version: &str) -> Vec<Prop> {
        vec![
            val("label", "Mail"),
            val("version", version),
            val("app-id", "byo-mailbox"),
        ]
    }

    fn ask(sources: &mut Sources, now: Instant) -> Vec<(u64, String)> {
        let asks = sources.ask(now, |_| Some("c".into()));
        asks.into_iter().map(|a| (a.seq, a.since)).collect()
    }

    #[test]
    fn only_asks_if_something_is_new() {
        let start = Instant::now();
        let mut sources = Sources::default();
        sources.upsert("mail:all", &mail("1"), &known("1"), start);
        assert_eq!(sources.next(), None);
        sources.upsert("mail:all", &mail("2"), &known("1"), start);
        // More changes don't make it later.
        sources.upsert("mail:all", &mail("3"), &known("1"), start + SECOND);
        assert!(ask(&mut sources, start + SECOND * 4).is_empty());
        assert_eq!(ask(&mut sources, start + SECOND * 5), [(1, "c".into())]);
        let props = [val("items", ""), val("next", "d"), flag("more")];
        let answer = sources.answered(1, &props, start).unwrap();
        assert!(
            matches!(answer, Answer::Store { part, .. } if part.has_more && part.version == "3")
        );
        assert!(sources.answered(1, &props, start).is_none());
        sources.stored("mail:all", true, true, &known("1"), start);
        assert_eq!(ask(&mut sources, start + SECOND).len(), 1);
        // It changes while it answers.
        sources.answered(2, &[val("next", "e")], start).unwrap();
        sources.upsert("mail:all", &mail("4"), &known("1"), start);
        sources.stored("mail:all", true, false, &known("3"), start);
        assert_eq!(ask(&mut sources, start + SECOND * 5).len(), 1);
        sources.answered(3, &[val("next", "f")], start).unwrap();
        sources.stored("mail:all", true, false, &known("4"), start);
        assert_eq!(sources.next(), None);
    }

    #[test]
    fn those_that_make_no_sense() {
        let start = Instant::now();
        let long = "x".repeat(300);
        for props in [
            vec![val("next", "c"), flag("more")],
            vec![val("next", long.as_str())],
            vec![val("path", "/etc/passwd"), val("next", "d")],
            vec![val("error", "unhandled")],
        ] {
            let mut sources = Sources::default();
            sources.upsert("mail:all", &mail("1"), &Known::default(), start);
            let now = start + QUIET;
            assert_eq!(ask(&mut sources, now).len(), 1);
            assert!(sources.answered(1, &props, now).is_none());
            assert_eq!(sources.next(), Some(now + SECOND * 60));
        }
        // One that never answers
        let mut sources = Sources::default();
        sources.upsert("mail:all", &mail("1"), &Known::default(), start);
        ask(&mut sources, start + QUIET);
        let now = start + QUIET + PATIENCE;
        assert!(ask(&mut sources, now).is_empty());
        assert_eq!(sources.next(), Some(now + SECOND * 60));
    }

    #[test]
    fn starting_again() {
        let start = Instant::now();
        let mut sources = Sources::default();
        sources.upsert("mail:all", &mail("1"), &Known::default(), start);
        ask(&mut sources, start + QUIET);
        let answer = sources.answered(1, &[flag("reset")], start).unwrap();
        assert!(matches!(answer, Answer::Reset { .. }));
        sources.stored("mail:all", true, true, &Known::default(), start);
        let asks = sources.ask(start + SECOND, |_| Some(String::new()));
        assert_eq!(asks[0].since, "");
        // It can't go on like that.
        let answer = sources.answered(2, &[flag("reset"), val("next", "a")], start);
        assert!(matches!(answer, Some(Answer::Store { .. })));
    }

    #[test]
    fn who_is_never_asked() {
        let mut sources = Sources::default();
        for id in ["passwords:all", "clipboard:history"] {
            sources.upsert(id, &mail("1"), &Known::default(), Instant::now());
            assert!(sources.get(id).is_none(), "{id}");
        }
        let live = [flag("live"), val("version", "1")];
        sources.upsert("settings:all", &live, &Known::default(), Instant::now());
        assert_eq!((sources.live().count(), sources.next()), (1, None));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn only_shared_memory() {
        assert!(is_memory("/proc/12/fd/3"));
        for path in [
            "/proc/12/fd/3/../../environ",
            "/proc/self/fd/3",
            "/etc/passwd",
            "proc/1/fd/2",
            "/proc//fd/1",
            "",
        ] {
            assert!(!is_memory(path), "{path}");
        }
    }
}
