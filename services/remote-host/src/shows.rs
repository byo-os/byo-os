//! Which linked devices show a screen of this computer because someone here wants that, and what to do if one is gone. There is no
//! input or output here.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo_peers::{Backoff, Error};
use byo_remote_frames::messages::Size;

use crate::links::Call;

/// One more screen stays for so long after its device is gone, so that windows don't jump to another one and back.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    Connecting,
    /// People there are asked.
    Asking,
    Shown,
    /// It tries again.
    Lost,
}

/// What to do with the object of a screen
#[derive(Debug, PartialEq)]
pub enum Next {
    Make,
    Resize,
    Nothing,
}

struct Show {
    /// The object that has the pictures
    source: String,
    /// Which one to copy, or nothing for the main one
    screen: Option<String>,
    is_extra: bool,
    size: Option<Size>,
    /// The number of the last [`Call`]
    attempt: u64,
    viewer: Option<u64>,
    stage: Stage,
    /// Since when it is shown
    since: Option<Instant>,
    lost: Option<Instant>,
    backoff: Backoff,
}

impl Show {
    fn call(&mut self, device: &str, attempt: u64, pause: Duration) -> Call {
        self.attempt = attempt;
        Call {
            device: device.to_owned(),
            attempt,
            pause,
            is_extra: self.is_extra,
        }
    }
}

/// What has to be cleaned up
pub struct Ended {
    pub source: String,
    pub viewer: Option<u64>,
}

/// One for each device
#[derive(Default)]
pub struct Shows(BTreeMap<String, Show>);

impl Shows {
    pub fn start(
        &mut self,
        device: &str,
        source: String,
        screen: Option<String>,
        attempt: u64,
        is_extra: bool,
    ) -> Call {
        let mut show = Show {
            source,
            screen,
            is_extra,
            size: None,
            attempt,
            viewer: None,
            stage: Stage::Connecting,
            since: None,
            lost: None,
            backoff: Backoff::new(),
        };
        let call = show.call(device, attempt, Duration::ZERO);
        self.0.insert(device.to_owned(), show);
        call
    }

    /// Whose call that was, if it still counts
    pub fn device_of(&self, attempt: u64) -> Option<String> {
        let mut all = self.0.iter();
        let found = all.find(|(_, s)| s.attempt == attempt && s.viewer.is_none());
        found.map(|(device, _)| device.clone())
    }

    pub fn asking(&mut self, attempt: u64) {
        for show in self.0.values_mut().filter(|s| s.attempt == attempt) {
            if show.stage == Stage::Connecting {
                show.stage = Stage::Asking;
            }
        }
    }

    /// The device shows it as this viewer. Returns the object with the pictures, if it is still wanted.
    pub fn began(&mut self, device: &str, viewer: u64, now: Instant) -> Option<String> {
        let show = self.0.get_mut(device).filter(|s| s.viewer.is_none())?;
        show.viewer = Some(viewer);
        (show.stage, show.since, show.lost) = (Stage::Shown, Some(now), None);
        Some(show.source.clone())
    }

    pub fn screen(&self, device: &str) -> Option<String> {
        self.0.get(device)?.screen.clone()
    }

    /// The device has said how large its screen is.
    pub fn resize(&mut self, device: &str, size: Size) -> Next {
        let Some(show) = self.0.get_mut(device).filter(|s| s.is_extra) else {
            return Next::Nothing;
        };
        match show.size.replace(size) {
            None => Next::Make,
            Some(old) if old == size => Next::Nothing,
            Some(_) => Next::Resize,
        }
    }

    /// Nobody could be reached. Returns how to try again, if that makes sense.
    pub fn failed(
        &mut self,
        device: &str,
        why: &Error,
        attempt: u64,
        now: Instant,
    ) -> Option<Call> {
        let show = self.0.get_mut(device)?;
        // If it was never there, whoever waits for it wants to know at once.
        let lost = show.lost?;
        let is_over = now.saturating_duration_since(lost) > PATIENCE;
        (why.can_pass() && !is_over).then(|| {
            let pause = show.backoff.ended(Duration::ZERO);
            show.call(device, attempt, pause)
        })
    }

    /// It was shown, and isn't any more.
    pub fn lost(&mut self, device: &str, attempt: u64, now: Instant) -> Option<Call> {
        let show = self.0.get_mut(device)?;
        show.viewer = None;
        show.stage = Stage::Lost;
        let since = *show.lost.get_or_insert(now);
        let is_over = now.saturating_duration_since(since) > PATIENCE;
        let shown = show.since.take();
        let lasted = shown.map_or(Duration::ZERO, |s| now.saturating_duration_since(s));
        (!is_over).then(|| {
            let pause = show.backoff.ended(lasted);
            show.call(device, attempt, pause)
        })
    }

    pub fn end(&mut self, device: &str) -> Option<Ended> {
        let show = self.0.remove(device)?;
        Some(Ended {
            source: show.source,
            viewer: show.viewer,
        })
    }

    pub fn devices(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn stages(&self) -> impl Iterator<Item = (&str, Stage)> {
        self.0.iter().map(|(device, s)| (&**device, s.stage))
    }

    /// The devices that show a copy, and those that show one more screen, with spaces between them
    pub fn words(&self) -> (String, String) {
        let of = |is_extra| {
            let all = self.0.iter().filter(|(_, s)| s.is_extra == is_extra);
            all.map(|(d, _)| &**d).collect::<Vec<_>>().join(" ")
        };
        (of(false), of(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 800,
        height: 600,
        scale: 1.0,
    };

    #[test]
    fn it_comes_back_after_a_loss() {
        let (mut shows, now) = (Shows::default(), Instant::now());
        let call = shows.start("tv", "extra-1".into(), None, 1, true);
        assert!(call.is_extra && call.pause.is_zero());
        shows.asking(1);
        assert_eq!(shows.stages().next(), Some(("tv", Stage::Asking)));
        assert_eq!(shows.device_of(1).as_deref(), Some("tv"));
        assert_eq!(shows.began("tv", 5, now).as_deref(), Some("extra-1"));
        // Only one can show it.
        assert!(shows.began("tv", 6, now).is_none() && shows.device_of(1).is_none());
        assert_eq!(shows.resize("tv", SIZE), Next::Make);
        assert_eq!(shows.resize("tv", SIZE), Next::Nothing);

        assert_eq!(shows.lost("tv", 2, now).unwrap().attempt, 2);
        assert_eq!(shows.stages().next(), Some(("tv", Stage::Lost)));
        assert!(shows.failed("tv", &Error::Offline, 3, now).is_some());
        assert!(shows.device_of(2).is_none(), "that one is over");
        assert!(shows.began("tv", 7, now).is_some());
        // The screen is still there.
        assert_eq!(shows.resize("tv", SIZE), Next::Nothing);
        let other = Size { width: 900, ..SIZE };
        assert_eq!(shows.resize("tv", other), Next::Resize);
    }

    #[test]
    fn it_gives_up() {
        let (mut shows, now) = (Shows::default(), Instant::now());
        let _ = shows.start("tv", "copy-1".into(), None, 1, false);
        assert_eq!(shows.words(), ("tv".into(), String::new()));
        // It was never there.
        assert!(shows.failed("tv", &Error::Offline, 2, now).is_none());
        shows.began("tv", 5, now);
        assert_eq!(shows.resize("tv", SIZE), Next::Nothing);
        shows.lost("tv", 3, now);
        assert!(shows.failed("tv", &Error::Denied, 4, now).is_none());
        let late = now + PATIENCE + Duration::from_secs(1);
        assert!(shows.failed("tv", &Error::Offline, 4, late).is_none());
        assert_eq!(shows.end("tv").unwrap().source, "copy-1");
        assert!(shows.end("tv").is_none());
    }
}
