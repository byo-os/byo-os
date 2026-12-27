//! What was found out the last time, and when somebody may ask again.
//!
//! All that the terms of MET Norway say about that is here: nothing is asked again before `Expires`,
//! then only whether there is something newer, not at the same time as everybody else, and less often if the
//! server has trouble. It is all kept on the disk, so it also counts after a restart.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::fmt::rfc2822::DateTimeParser;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::forecast::Forecast;
use crate::place::{At, write};
use crate::provider::Provider;
use crate::web::Reply;

static DATES: DateTimeParser = DateTimeParser::new();

/// Longer than that is a mistake, or someone has changed the clock. In seconds, as all here
const LONGEST: i64 = 7 * 86400;
/// If somebody looks and the computer was offline, it may be tried again after that.
const PATIENCE: i64 = 20;
/// How much later than necessary it can be asked again, by chance
pub const SPREAD: i64 = 10 * 60;

/// What went wrong the last time
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    Busy,
    /// It doesn't want us any more.
    Refused,
    /// What it says makes no sense.
    Broken,
}

impl Trouble {
    pub fn name(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Busy => "busy",
            Self::Refused => "refused",
            Self::Broken => "broken",
        }
    }

    fn of(name: &str) -> Option<Self> {
        let all = [Self::Offline, Self::Busy, Self::Refused, Self::Broken];
        all.into_iter().find(|t| t.name() == name)
    }
}

/// What is known about a place
#[derive(Debug, Clone, Default)]
pub struct Kept {
    pub forecast: Option<Forecast>,
    /// As the server has sent it
    raw: String,
    /// `Last-Modified`, as it was
    pub modified: String,
    /// When the server has said the last time that this is how it is
    pub checked: Option<Timestamp>,
    tried: Option<Timestamp>,
    /// Nobody asks before that.
    pub next: Option<Timestamp>,
    failures: u32,
    pub trouble: Option<Trouble>,
}

fn after(time: Timestamp, seconds: i64) -> Timestamp {
    let later = time.checked_add(SignedDuration::from_secs(seconds));
    later.unwrap_or(time)
}

fn header_time(reply: &Reply, name: &str) -> Option<Timestamp> {
    DATES.parse_timestamp(reply.header(name)?).ok()
}

impl Kept {
    pub fn may_ask(&self, now: Timestamp) -> bool {
        self.next.is_none_or(|next| next <= now)
    }

    /// Somebody wants to know it now. That only matters if nobody could be reached before, as no server
    /// has said then when to come back.
    pub fn hurry(&mut self, now: Timestamp) {
        let is_offline = self.trouble == Some(Trouble::Offline);
        let was_long_ago = self.tried.is_none_or(|t| after(t, PATIENCE) <= now);
        if is_offline && was_long_ago {
            self.next = None;
        }
    }

    /// It is being asked. If this ends before there is an answer, the next one doesn't ask again at once.
    pub fn begin(&mut self, now: Timestamp) {
        self.tried = Some(now);
        self.next = Some(after(now, SPREAD));
    }

    /// Take in an answer. `least` is how long to wait at least, and `chance` a number up to [`SPREAD`].
    pub fn learn(
        &mut self,
        reply: Option<Reply>,
        provider: &dyn Provider,
        least: i64,
        chance: i64,
        now: Timestamp,
    ) {
        self.tried = Some(now);
        let Some(reply) = reply else {
            let wait = (60_i64 << self.failures.min(5)).min(1800) + chance / 10;
            return self.fail(Trouble::Offline, wait, now);
        };
        if reply.status == 203 {
            // The people who run it say this some months before it is gone.
            tracing::warn!(
                "{} says that this version of its service will end",
                provider.label()
            );
        }
        let hold = header_time(&reply, "retry-after").map(|t| t.as_second() - now.as_second());
        let hold = hold.or_else(|| reply.header("retry-after")?.parse().ok());
        let hold = hold.unwrap_or(0).clamp(0, LONGEST);
        let twice = |first: i64, most: i64| (first << self.failures.min(10)).min(most).max(hold);
        match reply.status {
            200 | 203 => match provider.read(&reply.body) {
                Some(forecast) => {
                    self.forecast = Some(forecast);
                    self.raw = String::from_utf8_lossy(&reply.body).into_owned();
                    self.modified = reply.header("last-modified").unwrap_or_default().to_owned();
                    self.succeed(&reply, least, chance, now);
                }
                None => {
                    let wait = self.lifetime(&reply, now).max(twice(3600, 6 * 3600));
                    self.fail(Trouble::Broken, wait + chance, now);
                }
            },
            304 if self.forecast.is_some() => self.succeed(&reply, least, chance, now),
            429 | 500..=599 => {
                tracing::warn!("{} is busy ({})", provider.label(), reply.status);
                let first = if reply.status == 429 { 1800 } else { 600 };
                let wait = twice(first, 6 * 3600) + chance;
                self.fail(Trouble::Busy, wait, now);
            }
            status => {
                tracing::warn!("{} refuses to answer ({status})", provider.label());
                let wait = self.lifetime(&reply, now).max(twice(6 * 3600, 86400));
                self.fail(Trouble::Refused, wait + chance, now);
            }
        }
    }

    fn fail(&mut self, trouble: Trouble, wait: i64, now: Timestamp) {
        self.failures += 1;
        self.trouble = Some(trouble);
        self.next = Some(after(now, wait));
    }

    fn succeed(&mut self, reply: &Reply, least: i64, chance: i64, now: Timestamp) {
        self.failures = 0;
        self.trouble = None;
        self.checked = Some(now);
        let wait = self.lifetime(reply, now).max(least);
        self.next = Some(after(now, wait + chance));
    }

    /// Until `Expires`. If the clock here is wrong, `Date` still says how long that is.
    fn lifetime(&self, reply: &Reply, now: Timestamp) -> i64 {
        let Some(expires) = header_time(reply, "expires") else {
            return 0;
        };
        let date = header_time(reply, "date").unwrap_or(now);
        let since = |time: Timestamp| expires.as_second() - time.as_second();
        since(now).max(since(date)).clamp(0, LONGEST)
    }

    fn show(&self) -> String {
        let time = |t: Option<Timestamp>| t.map(|t| t.to_string());
        let all = json!({
            "next": time(self.next),
            "checked": time(self.checked),
            "tried": time(self.tried),
            "modified": self.modified,
            "failures": self.failures,
            "trouble": self.trouble.map(Trouble::name),
            "data": self.raw,
        });
        all.to_string()
    }

    fn parse(text: &str, provider: &dyn Provider, now: Timestamp) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let time = |name: &str| all[name].as_str()?.parse::<Timestamp>().ok();
        let raw = all["data"].as_str()?.to_owned();
        let forecast = provider.read(raw.as_bytes());
        // Without the data, it has to be all of it again.
        let modified = all["modified"].as_str().filter(|_| forecast.is_some());
        let latest = after(now, LONGEST + SPREAD);
        Some(Self {
            forecast,
            raw,
            modified: modified.unwrap_or_default().to_owned(),
            checked: time("checked"),
            tried: time("tried"),
            next: time("next").map(|n| n.min(latest)),
            failures: all["failures"].as_u64().unwrap_or(0).min(100) as u32,
            trouble: all["trouble"].as_str().and_then(Trouble::of),
        })
    }
}

/// All places that something is known about, in files with their names
pub struct Cache {
    folder: PathBuf,
    all: BTreeMap<String, Kept>,
}

pub fn folder() -> PathBuf {
    let home = byo_kit::folders::home();
    if cfg!(target_os = "macos") {
        return home.join("Library/Caches/byo-os/weather");
    }
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    cache
        .unwrap_or_else(|| home.join(".cache"))
        .join("byo-os/weather")
}

/// What is kept for a place is called. Two that are close to each other share it.
pub fn name(provider: &dyn Provider, at: At) -> String {
    let (lat, lon) = at.text();
    format!("{}_{lat}_{lon}", provider.name())
}

impl Cache {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            all: BTreeMap::new(),
        }
    }

    fn path(folder: &Path, name: &str) -> PathBuf {
        folder.join(format!("{name}.json"))
    }

    /// Read it from the disk, if that hasn't happened yet.
    pub fn load(&mut self, name: &str, provider: &dyn Provider, now: Timestamp) -> &mut Kept {
        let folder = &self.folder;
        self.all.entry(name.to_owned()).or_insert_with(|| {
            let text = std::fs::read_to_string(Self::path(folder, name));
            let kept = text.ok().and_then(|t| Kept::parse(&t, provider, now));
            kept.unwrap_or_default()
        })
    }

    pub fn get(&self, name: &str) -> Option<&Kept> {
        self.all.get(name)
    }

    pub fn save(&self, name: &str) {
        let Some(kept) = self.all.get(name) else {
            return;
        };
        let path = Self::path(&self.folder, name);
        if let Err(e) = write(&path, &kept.show()) {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }

    /// Forget where someone has looked once. As long as nobody may ask again, it stays, as they could
    /// add the same place once more.
    pub fn tidy(&mut self, used: &BTreeSet<String>, provider: &dyn Provider, now: Timestamp) {
        let files = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten();
        let names = files.filter_map(|f| {
            let name = f.file_name();
            Some(name.to_str()?.strip_suffix(".json")?.to_owned())
        });
        for name in names.filter(|n| !used.contains(n)) {
            if self.load(&name, provider, now).may_ask(now) {
                self.all.remove(&name);
                let _ = std::fs::remove_file(Self::path(&self.folder, &name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{EXAMPLE, find};

    fn time(text: &str) -> Timestamp {
        format!("2026-06-10T{text}Z").parse().unwrap()
    }

    const EXPIRES: (&str, &str) = ("expires", "Wed, 10 Jun 2026 12:31:00 GMT");
    const MODIFIED: (&str, &str) = ("last-modified", "Wed, 10 Jun 2026 12:00:10 GMT");

    fn learn(kept: &mut Kept, status: u16, headers: &[(&str, &str)], at: &str) -> i64 {
        let body = if status == 200 { EXAMPLE } else { b"" };
        let reply = Some(Reply::of(status, headers, body));
        let now = time(at);
        kept.learn(reply, find(""), 600, 7, now);
        kept.next.unwrap().as_second() - now.as_second()
    }

    #[test]
    fn nobody_asks_too_early() {
        let mut kept = Kept::default();
        assert!(kept.may_ask(time("12:01:00")));
        assert_eq!(
            learn(&mut kept, 200, &[EXPIRES, MODIFIED], "12:01:00"),
            1807
        );
        assert!(kept.forecast.is_some() && kept.modified == MODIFIED.1);
        assert!(!kept.may_ask(time("12:31:06")) && kept.may_ask(time("12:31:07")));
        kept.hurry(time("12:20:00"));
        assert!(!kept.may_ask(time("12:20:00")));
        // Nothing is newer, and the data stays.
        let next = ("expires", "Wed, 10 Jun 2026 13:00:00 GMT");
        assert_eq!(learn(&mut kept, 304, &[next], "12:32:00"), 28 * 60 + 7);
        assert_eq!(kept.checked, Some(time("12:32:00")));
        assert!(kept.forecast.is_some() && kept.modified == MODIFIED.1);
        // At least as long as the documentation says, whatever `Expires` is
        assert_eq!(learn(&mut kept, 304, &[EXPIRES], "13:01:00"), 607);
        assert_eq!(learn(&mut kept, 200, &[], "13:20:00"), 607);
        // The clock is an hour ahead.
        let date = ("date", "Wed, 10 Jun 2026 12:01:00 GMT");
        assert_eq!(learn(&mut kept, 200, &[EXPIRES, date], "13:01:00"), 1807);
    }

    #[test]
    fn trouble() {
        let mut kept = Kept::default();
        learn(&mut kept, 200, &[EXPIRES], "12:01:00");
        assert_eq!(learn(&mut kept, 503, &[], "13:00:00"), 607);
        assert_eq!(learn(&mut kept, 429, &[], "13:20:00"), 3607);
        assert_eq!(kept.trouble, Some(Trouble::Busy));
        assert!(kept.forecast.is_some() && kept.checked == Some(time("12:01:00")));
        // Nobody can hurry a server.
        kept.hurry(time("13:30:00"));
        assert!(!kept.may_ask(time("13:30:00")));
        let wish = ("retry-after", "50000");
        assert_eq!(learn(&mut kept, 429, &[wish], "14:20:00"), 50007);
        assert_eq!(learn(&mut kept, 403, &[], "15:00:00"), 86407);
        assert_eq!(kept.trouble, Some(Trouble::Refused));
        let reply = Some(Reply::of(200, &[], b"<html>"));
        kept.learn(reply, find(""), 600, 0, time("16:00:00"));
        assert_eq!(kept.trouble, Some(Trouble::Broken));
        learn(&mut kept, 200, &[EXPIRES], "17:00:00");
        assert_eq!((kept.trouble, kept.failures), (None, 0));

        // Without a network, it is only a while.
        for wait in [60, 120, 240, 480, 960, 1800, 1800] {
            let now = time("18:00:00");
            kept.learn(None, find(""), 600, 0, now);
            assert_eq!(kept.next, Some(after(now, wait)));
        }
        kept.hurry(time("18:00:10"));
        assert!(!kept.may_ask(time("18:00:10")));
        kept.hurry(time("18:00:30"));
        assert!(kept.may_ask(time("18:00:30")));
    }

    #[test]
    fn after_a_restart() {
        let folder = std::env::temp_dir().join(format!("byo-weather-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let met = find("");
        let name = name(met, At::new(38.72, -9.14).unwrap());
        assert_eq!(name, "met-norway_38.72_-9.14");
        let mut cache = Cache::new(folder.clone());
        let now = time("12:01:00");
        let kept = cache.load(&name, met, now);
        learn(kept, 200, &[EXPIRES, MODIFIED], "12:01:00");
        let old = kept.clone();
        cache.save(&name);

        let mut cache = Cache::new(folder.clone());
        let kept = cache.load(&name, met, now);
        assert_eq!((&kept.forecast, kept.next), (&old.forecast, old.next));
        assert_eq!((&kept.modified, kept.checked), (&old.modified, Some(now)));
        // Nobody needs it any more, but it may not be asked for again yet.
        cache.tidy(&BTreeSet::new(), met, time("12:02:00"));
        assert!(cache.get(&name).is_some());
        cache.tidy(&BTreeSet::from([name.clone()]), met, time("14:00:00"));
        assert!(cache.get(&name).is_some());
        cache.tidy(&BTreeSet::new(), met, time("14:00:00"));
        assert!(cache.get(&name).is_none());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
