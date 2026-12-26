//! Which reminders were shown, for after a restart.
//!
//! Someone who was asked to be reminded later still wants that if the computer was off in between,
//! and wants to know what was due while it was.

use std::path::{Path, PathBuf};

use jiff::Timestamp;

/// What is older than this isn't worth telling any more.
const OLDEST: i64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    /// Until when all have been shown
    pub shown: Option<Timestamp>,
    /// Those that come back, or were still there, and when
    pub later: Vec<(Timestamp, String)>,
}

impl Kept {
    pub fn path() -> PathBuf {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|d| d.is_absolute());
        data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"))
            .join("byo-os/calendar/reminded")
    }

    pub fn parse(text: &str, now: Timestamp) -> Self {
        let oldest = now.as_second() - OLDEST;
        let mut kept = Self::default();
        for line in text.lines() {
            let mut parts = line.splitn(3, ' ');
            let kind = parts.next();
            let time = parts.next().and_then(|t| t.parse::<Timestamp>().ok());
            match (kind, time, parts.next()) {
                (Some("shown"), Some(time), _) => {
                    // Someone may have set the clock back.
                    let second = time.as_second().clamp(oldest, now.as_second());
                    kept.shown = Timestamp::from_second(second).ok();
                }
                (Some("later"), Some(time), Some(id)) => kept.later.push((time, id.to_owned())),
                _ => {}
            }
        }
        kept
    }

    pub fn show(&self) -> String {
        let mut text = String::new();
        if let Some(shown) = self.shown {
            text += &format!("shown {shown}\n");
        }
        for (time, id) in &self.later {
            text += &format!("later {time} {}\n", id.replace(['\n', '\r'], " "));
        }
        text
    }

    pub fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Self::parse(&text, Timestamp::now())
    }

    pub fn write(&self, path: &Path) {
        let folder = path.parent().map(std::fs::create_dir_all);
        let done = folder
            .unwrap_or(Ok(()))
            .and_then(|()| crate::store::write(path, &self.show()));
        if let Err(e) = done {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_a_restart() {
        let time = |t: &str| t.parse::<Timestamp>().unwrap();
        let kept = Kept {
            shown: Some(time("2026-12-24T10:00:00Z")),
            later: vec![(time("2026-12-24T11:00:00Z"), "an id".into())],
        };
        assert_eq!(
            Kept::parse(&kept.show(), time("2026-12-25T00:00:00Z")),
            kept
        );
        // After a long journey
        let old = Kept::parse(&kept.show(), time("2027-03-01T00:00:00Z"));
        assert_eq!(old.shown, Some(time("2027-02-22T00:00:00Z")));
        assert_eq!(
            Kept::parse("nothing\nlater x y", Timestamp::now()),
            Kept::default()
        );
    }
}
