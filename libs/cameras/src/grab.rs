//! Takes pictures from a camera in a thread of its own, for as long as it is on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::effects::Effect;
use crate::frame::Frame;
use crate::source::Feed;

/// A picture, and when it came
#[derive(Debug, Clone)]
pub struct Shot {
    pub frame: Arc<Frame>,
    pub time: Instant,
}

/// What the thread says
#[derive(Debug, PartialEq)]
pub enum Report {
    /// There is a new picture, see [`Grab::take`].
    New,
    /// The camera is off now. Why, for people
    Ended(String),
}

/// What is done with each picture before anyone sees it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Change {
    /// How far it is turned to the left, in quarters
    pub turn: u32,
    pub effect: Effect,
}

/// The camera is off once this is dropped, or a moment later.
pub struct Grab {
    stops: Arc<AtomicBool>,
    newest: Arc<Mutex<Option<Shot>>>,
    change: Arc<Mutex<Change>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Grab {
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
    }
}

impl Grab {
    /// Opening a camera can take seconds, so `open` runs in the thread, too. It waits for `before`, as nobody can open a camera
    /// that is still on.
    pub fn start(
        before: Option<JoinHandle<()>>,
        change: Change,
        open: impl FnOnce() -> Result<Box<dyn Feed>, String> + Send + 'static,
        tell: impl Fn(Report) + Send + 'static,
    ) -> Self {
        let mut grab = Self {
            stops: Arc::default(),
            newest: Arc::default(),
            change: Arc::new(Mutex::new(change)),
            thread: None,
        };
        let (stops, newest) = (grab.stops.clone(), grab.newest.clone());
        let change = grab.change.clone();
        grab.thread = Some(std::thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.join();
            }
            let run = || -> Result<(), String> {
                let mut feed = open()?;
                while !stops.load(Ordering::Relaxed) {
                    let Some(frame) = feed.next()? else {
                        continue;
                    };
                    let time = Instant::now();
                    let change = *change.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut frame = frame.turned(change.turn);
                    change.effect.apply(&mut frame);
                    let shot = Shot {
                        frame: Arc::new(frame),
                        time,
                    };
                    let mut newest = newest.lock().unwrap_or_else(PoisonError::into_inner);
                    // If nobody has looked at the last one, they are still about to.
                    let is_known = newest.replace(shot).is_some();
                    drop(newest);
                    if !is_known {
                        tell(Report::New);
                    }
                }
                Ok(())
            };
            if let Err(why) = run() {
                tell(Report::Ended(why));
            }
        }));
        grab
    }

    /// Turn it off. What is returned ends once it is.
    pub fn end(mut self) -> Option<JoinHandle<()>> {
        self.thread.take()
    }

    /// The newest picture, if nobody has taken it yet
    pub fn take(&self) -> Option<Shot> {
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        newest.take()
    }

    pub fn change(&self, change: Change) {
        *self.change.lock().unwrap_or_else(PoisonError::into_inner) = change;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Gives so many pictures and then ends
    struct Few(u8);

    impl Feed for Few {
        fn next(&mut self) -> Result<Option<Frame>, String> {
            if self.0 == 0 {
                return Err("gone".into());
            }
            self.0 -= 1;
            Ok(Some(Frame::plain(4, 2, [self.0, 60, 70])))
        }
    }

    #[test]
    fn only_the_newest_counts() {
        let (sender, reports) = channel();
        let change = Change {
            turn: 1,
            effect: Effect::Mono,
        };
        let grab = Grab::start(
            None,
            change,
            || Ok(Box::new(Few(3)) as Box<dyn Feed>),
            move |report| drop(sender.send(report)),
        );
        // Nobody has taken the first one until the end.
        let all: Vec<_> = reports.iter().collect();
        assert_eq!(all, [Report::New, Report::Ended("gone".into())]);
        let shot = grab.take().unwrap();
        assert_eq!(*shot.frame, Frame::plain(2, 4, [0, 128, 128]));
        assert!(grab.take().is_none());
    }

    #[test]
    fn one_that_cant_be_opened() {
        let (sender, reports) = channel();
        let _grab = Grab::start(
            None,
            Change::default(),
            || Err("in use".into()),
            move |report| drop(sender.send(report)),
        );
        assert_eq!(reports.recv(), Ok(Report::Ended("in use".into())));
    }
}
