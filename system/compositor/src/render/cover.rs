//! Hides how the look of everything changes. When there is another theme, or everything gets dark, programs draw
//! themselves again one after the other, and some things move. So the last picture stays on top until all of
//! them are done, and then it goes away at once: it fades, or opens around the pointer if there is a new theme.
//!
//! That takes three steps. What changes the look waits for one update, in which the renderer keeps what it has
//! drawn ([`Cover::hold`]). Then everything goes on below that picture until nothing new has come for a moment.
//! Nothing waits for longer than [`LONGEST`], so a video only stops for that time.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::{Command, Prop};

#[cfg(feature = "gpu")]
pub(super) use draw::draw;

use super::skip::NeedsFrame;
use crate::io::ByoBatch;
use crate::locked::Locked;
use crate::screens::Screens;
use crate::style::theme;

/// If nothing has come for that long, programs are done.
const QUIET: Duration = Duration::from_millis(100);
/// Those that draw something all the time never are.
const LONGEST: Duration = Duration::from_millis(600);
const FADES: Duration = Duration::from_millis(200);
const OPENS: Duration = Duration::from_millis(450);

/// What of an `appearance` one sees everywhere
const SEEN: [&str; 11] = [
    "theme",
    "theme-accent",
    "color-scheme",
    "accent",
    "contrast",
    "text-scale",
    "icon-theme",
    "app-icon-shape",
    "app-icon-background",
    "app-icon-shading",
    "symbol-theme",
];

#[cfg(feature = "gpu")]
mod draw;

pub struct CoverPlugin;

impl Plugin for CoverPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cover>().add_systems(PostUpdate, update);
        #[cfg(feature = "gpu")]
        draw::build(app);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Programs draw themselves.
    Waits {
        since: Instant,
        /// The last time that something came
        last: Instant,
        is_theme: bool,
    },
    Leaves {
        since: Instant,
        opens: bool,
    },
}

/// How the picture is drawn
#[cfg_attr(feature = "gpu", derive(bevy::render::render_resource::ShaderType))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Params {
    center: Vec2,
    open: f32,
    alpha: f32,
}

#[derive(Resource, Default)]
pub struct Cover {
    /// What the `appearance` was the last time, by the order of [`SEEN`]
    look: Option<[String; SEEN.len()]>,
    /// What waits until the picture is there
    held: Option<Vec<Command>>,
    phase: Option<Phase>,
    /// Which picture is meant
    number: u64,
    /// Where someone has probably chosen this
    center: Vec2,
    /// Nobody draws it, so nothing has to wait for it.
    pub is_off: bool,
    /// How the picture before was drawn when this one was made, as it is in it
    before: Option<Params>,
}

impl Cover {
    /// Something came from stdin. If it changes the look, it is kept here until the next update.
    pub fn hold(&mut self, commands: Vec<Command>, is_locked: bool) -> Option<Vec<Command>> {
        let now = Instant::now();
        let is_theme = self.read(&commands);
        let Some(is_theme) = is_theme.filter(|_| !is_locked && !self.is_off) else {
            return Some(commands);
        };
        if let Some(Phase::Waits { is_theme: was, .. }) = &mut self.phase {
            *was |= is_theme;
            return Some(commands);
        }
        self.before = self.params(now);
        self.number += 1;
        self.phase = Some(Phase::Waits {
            since: now,
            last: now,
            is_theme,
        });
        self.held = Some(commands);
        None
    }

    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// The picture is there.
    pub fn release(&mut self) -> Option<Vec<Command>> {
        self.held.take()
    }

    /// Whether this changes the look, and if so, whether there is another theme then. It never does the
    /// first time.
    fn read(&mut self, commands: &[Command]) -> Option<bool> {
        let mut found = None;
        for command in commands {
            let (kind, props, replace) = match command {
                Command::Upsert { kind, props, .. } => (kind, props, true),
                Command::Patch { kind, props, .. } => (kind, props, false),
                Command::Destroy { kind, .. } if self.look.is_some() => {
                    // Without a theme, there are none of these.
                    if matches!(kind.as_ref(), "skin" | "palette") {
                        found.get_or_insert(false);
                    }
                    continue;
                }
                _ => continue,
            };
            match kind.as_ref() {
                "skin" | "palette" if self.look.is_some() => {
                    found.get_or_insert(false);
                }
                "appearance" => {
                    let old = self.look.clone();
                    let mut new = old.clone().filter(|_| !replace).unwrap_or_default();
                    for prop in props {
                        let place = SEEN.iter().position(|name| *name == prop.key());
                        if let Some(at) = place {
                            new[at] = match prop {
                                Prop::Value { value, .. } => value.to_string(),
                                _ => String::new(),
                            };
                        }
                    }
                    if let Some(old) = old.filter(|old| *old != new) {
                        let is_theme = old[0] != new[0];
                        found = Some(found.unwrap_or(false) || is_theme);
                    }
                    self.look = Some(new);
                }
                _ => {}
            }
        }
        found
    }

    /// Time goes on. `is_busy` if something came just now.
    fn step(&mut self, now: Instant, is_busy: bool, is_calm: bool) {
        match &mut self.phase {
            Some(Phase::Waits {
                since,
                last,
                is_theme,
            }) => {
                if is_busy {
                    *last = now;
                }
                if now - *last >= QUIET || now - *since >= LONGEST {
                    self.phase = Some(Phase::Leaves {
                        since: now,
                        opens: *is_theme && !is_calm,
                    });
                }
            }
            Some(Phase::Leaves { since, opens }) => {
                let takes = if *opens { OPENS } else { FADES };
                if now - *since >= takes {
                    self.phase = None;
                }
            }
            None => {}
        }
    }

    fn params(&self, now: Instant) -> Option<Params> {
        let center = self.center;
        let whole = Params {
            center,
            open: -1.0,
            alpha: 1.0,
        };
        Some(match self.phase? {
            Phase::Waits { .. } => whole,
            Phase::Leaves { since, opens } => {
                let takes = if opens { OPENS } else { FADES };
                let part = (now - since).as_secs_f32() / takes.as_secs_f32();
                let part = part.clamp(0.0, 1.0);
                let part = part * part * (3.0 - 2.0 * part);
                match opens {
                    true => Params {
                        open: part,
                        ..whole
                    },
                    false => Params {
                        alpha: 1.0 - part,
                        ..whole
                    },
                }
            }
        })
    }
}

/// PostUpdate system: go on with it, as long as there is something to show.
fn update(
    mut cover: ResMut<Cover>,
    screens: Option<Res<Screens>>,
    locked: Option<Res<Locked>>,
    batches: Res<Messages<ByoBatch>>,
    needs_frame: Res<NeedsFrame>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if cover.phase.is_none() {
        return;
    }
    let cover = &mut *cover;
    if cover.is_holding() {
        cover.center = screens.map_or(Vec2::splat(0.5), |s| place_of_mouse(&s));
    } else {
        let is_busy = batches.iter_current_update_messages().next().is_some();
        let is_calm = theme::current().has_reduced_motion;
        cover.step(Instant::now(), is_busy, is_calm);
    }
    if locked.is_some() {
        cover.phase = None;
    }
    // Also once it is gone, so that nothing of it stays.
    needs_frame.set();
    redraw.write(RequestRedraw);
}

/// Where the pointer is in what is drawn, from 0 to 1
fn place_of_mouse(screens: &Screens) -> Vec2 {
    let middle = Vec2::splat(0.5);
    let (Some(mouse), Some(main)) = (screens.mouse, screens.main()) else {
        return middle;
    };
    let place = match screens.plane() {
        Some(plane) => (mouse * plane.density - plane.min.as_vec2()) / plane.size.as_vec2(),
        None => mouse / Vec2::new(main.width(), main.height()),
    };
    match place.is_finite() {
        true => place.clamp(Vec2::ZERO, Vec2::ONE),
        false => middle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(text: &str) -> Vec<Command> {
        byo::parser::parse(text).expect("valid")
    }

    #[test]
    fn only_another_look_is_covered() {
        let mut cover = Cover::default();
        let mut hold = |text: &str| {
            let is_held = cover.hold(batch(text), false).is_none();
            let _ = cover.release();
            let is_theme = matches!(cover.phase, Some(Phase::Waits { is_theme: true, .. }));
            cover.phase = None;
            (is_held, is_theme)
        };
        // There is nothing before the first one.
        assert_eq!(
            hold("+skin s:a button=x +appearance s:look color-scheme=dark"),
            (false, false)
        );
        assert_eq!(hold("+view a class=w-4"), (false, false));
        assert_eq!(hold("@appearance s:look reduced-motion"), (false, false));
        assert_eq!(hold("@appearance s:look color-scheme=dark"), (false, false));
        assert_eq!(hold("@appearance s:look color-scheme=light"), (true, false));
        assert_eq!(
            hold("+appearance s:look color-scheme=light theme=old"),
            (true, true)
        );
        assert_eq!(hold("-skin s:a @appearance s:look ~theme"), (true, true));
    }

    #[test]
    fn it_goes_once_nothing_comes() {
        let mut cover = Cover::default();
        cover.hold(batch("+appearance s:look"), false);
        assert!(
            cover
                .hold(batch("@appearance s:look theme=old"), true)
                .is_some()
        );
        assert!(
            cover
                .hold(batch("@appearance s:look theme=new"), false)
                .is_none()
        );
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for ms in [40, 90, 180] {
            cover.step(at(ms), true, false);
        }
        cover.step(at(270), false, false);
        assert!(matches!(cover.phase, Some(Phase::Waits { .. })));
        cover.step(at(281), false, false);
        assert_eq!(cover.params(at(281)).unwrap().open, 0.0);
        cover.step(at(732), false, false);
        assert_eq!(cover.phase, None);

        // It doesn't wait for a video, and only fades if people don't want motion.
        cover.hold(batch("@appearance s:look theme=old"), false);
        let start = Instant::now();
        for ms in (0..700).step_by(16) {
            cover.step(start + Duration::from_millis(ms), true, true);
        }
        assert!(matches!(
            cover.phase,
            Some(Phase::Leaves { opens: false, .. })
        ));
    }
}
