//! How the title bar of a window in the full screen comes if no panel at the top brings it, such as with a taskbar: there
//! is a narrow strip at the upper edge, and the pointer has to stay there for a moment. The strip of a panel is in front of this one,
//! so it never gets the pointer then. See [`Daemon::update_full_bars`] for the rest.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::out::val;

use crate::Daemon;
use crate::window::{Area, Mode, Point, Size};

/// The start of the IDs of the strips. The number of the space comes after it.
const EDGE: &str = "full-edge-";
/// In front of windows in the full screen, and behind panels
const ORDER: &str = "649000";
/// It begins outside of the screen, as the pointer can be at exactly 0.
const OUTSIDE: f64 = 2.0;
const HEIGHT: f64 = 5.0;

/// How long the pointer has to be there. A panel is faster.
const COMES: Duration = Duration::from_millis(200);
/// How long the title bar stays until the pointer gets to it, and how long after that
const WAITS: Duration = Duration::from_millis(2000);
const STAYS: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct FullEdges {
    /// The strips that are there: their spaces, and where they are
    drawn: Vec<(u64, Area)>,
    /// The space whose title bar comes, and when
    comes: Option<(u64, Instant)>,
    /// The one that has it, and when to see whether someone still uses it
    shown: Option<(u64, Instant)>,
}

impl Daemon {
    /// Whether the window in the full screen there has its title bar because of us
    pub fn brings_full_bar(&self, space: u64) -> bool {
        self.full_edges.shown.is_some_and(|(s, _)| s == space)
    }

    /// Put the strips where they are needed. `is_busy` is if windows are somewhere else now.
    pub fn draw_full_edges(&mut self, is_busy: bool) -> io::Result<()> {
        let is_full = |space: u64| {
            let mut windows = self.windows.values();
            !is_busy
                && self.spaces.is_shown(space)
                && windows.any(|w| w.space == space && w.mode == Mode::Fullscreen && !w.minimized)
        };
        let shown = self.full_edges.shown.filter(|(space, _)| is_full(*space));
        let comes = self.full_edges.comes.filter(|(space, _)| is_full(*space));
        let strip = |space: u64| {
            let Area { at, size } = self.whole(space);
            Area {
                at: Point {
                    x: at.x,
                    y: at.y - OUTSIDE,
                },
                size: Size {
                    w: size.w,
                    h: HEIGHT,
                },
            }
        };
        // It would be in front of the title bar.
        let is_needed = |space: &u64| is_full(*space) && shown.is_none_or(|(s, _)| s != *space);
        let spaces = self.spaces.list.iter().map(|s| s.id).filter(is_needed);
        let new: Vec<(u64, Area)> = spaces.map(|space| (space, strip(space))).collect();
        (self.full_edges.shown, self.full_edges.comes) = (shown, comes);
        if new == self.full_edges.drawn {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.full_edges.drawn, new.clone());
        Emitter::new(&mut self.out).frame(|em| {
            for (space, _) in old.iter().filter(|(s, _)| new.iter().all(|(n, _)| n != s)) {
                em.destroy("view", &format!("{EDGE}{space}"))?;
            }
            for (space, area) in new.iter().filter(|edge| !old.contains(edge)) {
                let mut props: Vec<Prop> = vec![
                    val("class", "absolute"),
                    val("order", ORDER),
                    val("events", "pointerenter,pointerleave,pointerdown"),
                ];
                props.extend(area.props());
                em.upsert("view", &format!("{EDGE}{space}"), &props)?;
            }
            Ok(())
        })
    }

    /// Returns whether it was about one of the strips.
    pub fn full_edge_event(&mut self, kind: &str, id: &str, now: Instant) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some(space) = id.strip_prefix(EDGE).and_then(|s| s.parse().ok()) else {
            return false;
        };
        match kind {
            "pointerenter" => self.full_edges.comes = Some((space, now + COMES)),
            // A finger doesn't wait there.
            "pointerdown" => self.bring_full_bar(space, now),
            _ => self.full_edges.comes = None,
        }
        true
    }

    fn bring_full_bar(&mut self, space: u64, now: Instant) {
        self.full_edges.comes = None;
        self.full_edges.shown = Some((space, now + WAITS));
    }

    pub fn full_edges_wake(&self) -> Option<Instant> {
        let FullEdges { comes, shown, .. } = &self.full_edges;
        [comes, shown]
            .into_iter()
            .flatten()
            .map(|(_, at)| *at)
            .min()
    }

    /// The title bar comes or goes if it is time. It is drawn with everything else that has changed.
    pub fn wake_full_edges(&mut self, now: Instant) {
        if let Some((space, _)) = self.full_edges.comes.filter(|(_, at)| *at <= now) {
            self.bring_full_bar(space, now);
        }
        if let Some((space, _)) = self.full_edges.shown.filter(|(_, at)| *at <= now) {
            let stays = self.uses_full_bar();
            self.full_edges.shown = stays.then(|| (space, now + STAYS));
        }
    }
}
