//! Where everything of a controller is on a screen: what the left thumb uses on the left, what the right one uses on the right, and the
//! triggers above them.

use crate::names::{Button, Input, names};
use crate::wants::{Kind, Shape, Wants};

names! {
    /// Where the controller is
    Place {
        /// Below everything else, or at both sides if the screen is wide
        Docked = "docked",
        /// At both sides, with everything else between them
        Split = "split",
        /// On top of the game
        Overlay = "overlay",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// How far outside something is, or less than 0 for the inside. All that is round is so up to its shorter side.
    pub fn distance(&self, (x, y): (f64, f64)) -> f64 {
        let (cx, cy) = self.middle();
        let round = self.w.min(self.h) / 2.0;
        let side = |far: f64, size: f64| (far.abs() - (size / 2.0 - round)).max(0.0);
        side(x - cx, self.w).hypot(side(y - cy, self.h)) - round
    }

    fn moved(self, x: f64, y: f64) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }

    fn times(self, factor: f64) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
            w: self.w * factor,
            h: self.h * factor,
        }
    }

    /// As large as that, with the same middle
    fn scaled(self, factor: f64) -> Self {
        let (w, h) = (self.w * factor, self.h * factor);
        Self {
            x: self.x - (w - self.w) / 2.0,
            y: self.y - (h - self.h) / 2.0,
            w,
            h,
        }
    }
}

/// A distance from each edge
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// One of the controls that one can touch
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    /// Which of [`Wants::controls`]
    pub control: usize,
    pub at: Rect,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub spots: Vec<Spot>,
    /// What is behind them, if it isn't on top of something
    pub panes: Vec<Rect>,
    /// How much it covers at each edge of the screen
    pub takes: Edges,
}

/// What there is space on
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub width: f64,
    pub height: f64,
    /// Where nothing can be touched, such as next to a camera
    pub safe: Edges,
}

const MARGIN: f64 = 12.0;
const GAP: f64 = 10.0;
/// What a thumb reaches
const COLUMN: f64 = 178.0;
const STICK: f64 = 140.0;
/// Of a second one below the first
const SMALL: f64 = 108.0;
const ROUND: f64 = 54.0;
const TRIGGER: f64 = 40.0;
const PILL: (f64, f64) = (64.0, 30.0);
/// What has to be left for a game between both halves
const BETWEEN: f64 = 300.0;

/// Things that belong together, from their own corner
struct Group {
    all: Vec<Spot>,
    size: (f64, f64),
}

impl Group {
    fn of(all: Vec<(usize, Rect)>) -> Option<Self> {
        let size = all.iter().fold((0.0, 0.0), |(w, h): (f64, f64), (_, r)| {
            (w.max(r.x + r.w), h.max(r.y + r.h))
        });
        let spots = all.into_iter().map(|(control, at)| Spot { control, at });
        (size.0 > 0.0).then(|| Self {
            all: spots.collect(),
            size,
        })
    }

    fn one(control: usize, w: f64, h: f64) -> Option<Self> {
        let (x, y) = (0.0, 0.0);
        Self::of(vec![(control, Rect { x, y, w, h })])
    }
}

fn find(wants: &Wants, input: Input) -> Option<usize> {
    let mut all = wants.controls.iter();
    all.position(|c| c.on.first() == Some(&input))
}

/// The buttons that the right thumb presses. Consoles had them in rows or as a diamond.
fn buttons(wants: &Wants) -> Option<Group> {
    use Button as B;
    let of = |button| find(wants, Input::Button(button));
    let rows: [[Button; 3]; 2] = match wants.kind {
        Kind::Arcade => [
            [B::West, B::North, B::RightTrigger],
            [B::South, B::East, B::RightTrigger2],
        ],
        Kind::SixButtons => [
            [B::LeftTrigger, B::North, B::RightTrigger],
            [B::West, B::South, B::East],
        ],
        _ => [[B::Z, B::North, B::C], [B::West, B::South, B::East]],
    };
    let is_in_rows = matches!(
        wants.kind,
        Kind::Arcade | Kind::SixButtons | Kind::ThreeButtons | Kind::Trackball
    );
    if is_in_rows || of(B::C).is_some() || of(B::Z).is_some() {
        let mut all = Vec::new();
        let mut top = 0.0;
        for row in rows {
            let found: Vec<_> = row.iter().map(|b| of(*b)).collect();
            if found.iter().all(Option::is_none) {
                continue;
            }
            for (i, control) in found.into_iter().enumerate() {
                // As on the real ones, they follow the thumb.
                let y = top + (2 - i) as f64 * 9.0;
                let x = i as f64 * (ROUND + 8.0);
                let (w, h) = (ROUND, ROUND);
                all.extend(control.map(|c| (c, Rect { x, y, w, h })));
            }
            top += ROUND + GAP;
        }
        return Group::of(all);
    }
    let found: Vec<(Button, usize)> = B::FACE
        .into_iter()
        .filter_map(|b| of(b).map(|c| (b, c)))
        .collect();
    let spot = |control, x, y, size| {
        let (w, h) = (size, size);
        (control, Rect { x, y, w, h })
    };
    match &found[..] {
        [] => None,
        [(_, one)] => Group::of(vec![spot(*one, 0.0, 0.0, 96.0)]),
        [(_, one), (_, other)] => Group::of(vec![
            spot(*one, 0.0, 34.0, 70.0),
            spot(*other, 84.0, 0.0, 70.0),
        ]),
        all => {
            let far = 46.0;
            let all = all.iter().map(|(button, control)| {
                let (x, y) = match button {
                    B::South => (far, 2.0 * far),
                    B::East => (2.0 * far, far),
                    B::North => (far, 0.0),
                    _ => (0.0, far),
                };
                spot(*control, x, y, ROUND)
            });
            Group::of(all.collect())
        }
    }
}

/// Sticks and so on: the first is large.
fn movers(wants: &Wants, inputs: &[Input], has_buttons: bool) -> Vec<Group> {
    let mut is_first = !has_buttons;
    let mut all = Vec::new();
    for input in inputs {
        let Some(control) = find(wants, *input) else {
            continue;
        };
        let size = if is_first { STICK } else { SMALL };
        let (w, h) = match (wants.controls[control].shape, input) {
            (Shape::Slider, Input::LeftZ) => (56.0, 150.0),
            (Shape::Slider, _) => (COLUMN - 20.0, 48.0),
            _ => (size, size),
        };
        is_first = false;
        all.extend(Group::one(control, w, h));
    }
    all
}

/// The triggers of one side, next to each other. The lower one is further outside.
fn triggers(wants: &Wants, is_right: bool) -> Option<Group> {
    use Button as B;
    let is_used = |button| {
        matches!(
            (wants.kind, button),
            (Kind::SixButtons, B::LeftTrigger | B::RightTrigger)
                | (Kind::Arcade, B::RightTrigger | B::RightTrigger2)
        )
    };
    let both = match is_right {
        true => [B::RightTrigger, B::RightTrigger2],
        false => [B::LeftTrigger2, B::LeftTrigger],
    };
    let both = both.into_iter().filter(|b| !is_used(*b));
    let found: Vec<usize> = both.filter_map(|b| find(wants, Input::Button(b))).collect();
    let w = match found.len() {
        1 => 110.0,
        _ => (COLUMN - 8.0) / 2.0,
    };
    let all = found.into_iter().enumerate().map(|(i, control)| {
        let (x, y, h) = (i as f64 * (w + 8.0), 0.0, TRIGGER);
        (control, Rect { x, y, w, h })
    });
    Group::of(all.collect())
}

/// Start, Select and so on
fn pills(wants: &Wants, all: &[Button]) -> Option<Group> {
    let all = all.iter().filter_map(|b| {
        let control = find(wants, Input::Button(*b))?;
        // Tapping a stick twice does that, too.
        let is_thumb = matches!(b, Button::LeftThumb | Button::RightThumb);
        let one = &wants.controls[control];
        (!is_thumb || one.label.is_some() || one.icon.is_some()).then_some(control)
    });
    let all = all.enumerate().map(|(i, control)| {
        let (x, y, (w, h)) = (i as f64 * (PILL.0 + GAP), 0.0, PILL);
        (control, Rect { x, y, w, h })
    });
    Group::of(all.collect())
}

/// Groups below each other. The thumb is at the large one, so what is below goes a bit towards the middle of the screen.
fn column(groups: Vec<Group>, inwards: f64) -> Option<Group> {
    let width = groups.iter().map(|g| g.size.0).fold(COLUMN, f64::max);
    let mut all = Vec::new();
    let mut y = 0.0;
    let mut large = 0;
    for group in groups {
        let is_large = group.size.1 > TRIGGER;
        let shift = if is_large && large > 0 { inwards } else { 0.0 };
        large += usize::from(is_large);
        let free = (width - group.size.0) / 2.0;
        let x = free + shift.clamp(-free, free);
        all.extend(group.all.into_iter().map(|s| (s.control, s.at.moved(x, y))));
        y += group.size.1 + GAP;
    }
    let mut new = Group::of(all)?;
    new.size.0 = width;
    Some(new)
}

pub fn lay_out(wants: &Wants, place: Place, space: &Space, scale: f64) -> Layout {
    let Space {
        width,
        height,
        safe,
    } = *space;
    use Button as B;
    let is_wide = width > height;
    let right = [Input::RightStick, Input::Ball, Input::RightZ];
    let left = [Input::LeftStick, Input::Dpad, Input::LeftZ];
    let on_right = buttons(wants);
    let has_buttons = on_right.is_some();
    let of_left = triggers(wants, false)
        .into_iter()
        .chain(movers(wants, &left, false));
    let of_right = triggers(wants, true)
        .into_iter()
        .chain(on_right)
        .chain(movers(wants, &right, has_buttons));
    let (mut of_left, mut of_right): (Vec<_>, Vec<_>) = (of_left.collect(), of_right.collect());

    let needed = 2.0 * (COLUMN + 2.0 * MARGIN) * scale + safe.left + safe.right + BETWEEN;
    let is_split = match place {
        Place::Docked => is_wide && width >= needed && height < 700.0,
        Place::Split => width >= needed,
        Place::Overlay => false,
    };
    // Between both halves, there is no space in the middle.
    let few = [B::Select, B::Touchpad, B::Share, B::Start];
    let all = [
        B::LeftThumb,
        B::Select,
        B::Touchpad,
        B::Share,
        B::Start,
        B::RightThumb,
    ];
    // What the kind has no place for, such as paddles
    let groups = of_left.iter().chain(&of_right).flat_map(|g| &g.all);
    let placed: Vec<usize> = groups.map(|s| s.control).collect();
    let is_left = |b: &B| {
        let is_placed = || find(wants, Input::Button(*b)).is_none_or(|c| placed.contains(&c));
        !all.contains(b) && *b != B::Mode && !is_placed()
    };
    let others: Vec<B> = B::ALL.iter().copied().filter(is_left).collect();
    let mut middle = None;
    if is_split {
        of_left.extend(pills(wants, &[B::Select, B::LeftThumb]));
        of_right.extend(pills(
            wants,
            &[&[B::Start, B::RightThumb], &others[..]].concat(),
        ));
    } else {
        middle = pills(wants, &[&all[..], &others].concat()).or_else(|| pills(wants, &few));
    }
    let inwards = if is_wide { 24.0 } else { 0.0 };
    let (left, right) = (column(of_left, inwards), column(of_right, -inwards));
    let sizes = |g: &Option<Group>| g.as_ref().map_or((0.0, 0.0), |g| g.size);
    let (l, r, m) = (sizes(&left), sizes(&right), sizes(&middle));
    let side = l.1.max(r.1);
    // The ones in the middle are between the halves if there is space.
    let has_row = m.1 > 0.0 && !is_wide;
    let high = side + if has_row { GAP + m.1 } else { 0.0 };

    // It gets smaller until it fits.
    let free = height - safe.top - safe.bottom - 2.0 * MARGIN;
    let across = width - safe.left - safe.right - 2.0 * MARGIN - GAP;
    let most = match place {
        Place::Docked if !is_split => free * 0.6,
        _ => free,
    };
    let scale = scale
        .min(most / high.max(1.0))
        .min(across / (l.0 + r.0).max(1.0))
        .max(0.3);
    let bottom = height - safe.bottom - MARGIN;
    let top_of = |h: f64, row: f64| bottom - (row + h) * scale;
    let row = high - side;
    let mut spots = Vec::new();
    let mut add = |group: Option<Group>, x: f64, y: f64| {
        let all = group.into_iter().flat_map(|g| g.all);
        spots.extend(all.map(|s| Spot {
            control: s.control,
            at: s.at.times(scale).moved(x, y),
        }));
    };
    // In the middle of the height if there is much more of that, as thumbs aren't at the corners of a large screen.
    let up = match is_split {
        true => ((free - side * scale) / 2.0).max(0.0),
        false => 0.0,
    };
    // Both begin at the same height.
    let top = top_of(side, row) - up;
    add(left, safe.left + MARGIN, top);
    add(right, width - safe.right - MARGIN - r.0 * scale, top);
    add(middle, (width - m.0 * scale) / 2.0, top_of(m.1, 0.0));
    let usable = |s: &Spot| wants.controls.get(s.control).is_some_and(|c| !c.is_hidden);
    spots.retain(usable);
    for spot in &mut spots {
        spot.at = spot.at.scaled(wants.controls[spot.control].scale);
    }

    let mut new = Layout {
        spots,
        ..Layout::default()
    };
    if new.spots.is_empty() {
        return new;
    }
    let sides = Edges {
        left: safe.left + 2.0 * MARGIN + l.0 * scale,
        right: safe.right + 2.0 * MARGIN + r.0 * scale,
        ..Edges::default()
    };
    let below = height - top + MARGIN;
    if is_split {
        new.takes = sides;
        let pane = |x, w| Rect {
            x,
            y: 0.0,
            w,
            h: height,
        };
        new.panes = vec![
            pane(0.0, sides.left),
            pane(width - sides.right, sides.right),
        ];
    } else if place != Place::Overlay {
        new.takes.bottom = below;
        new.panes = vec![Rect {
            x: 0.0,
            y: height - below,
            w: width,
            h: below,
        }];
    } else if is_wide {
        new.takes = sides;
    } else {
        new.takes.bottom = below;
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: Space = Space {
        width: 390.0,
        height: 844.0,
        safe: Edges {
            top: 44.0,
            right: 0.0,
            bottom: 20.0,
            left: 0.0,
        },
    };
    const SIDEWAYS: Space = Space {
        width: 844.0,
        height: 390.0,
        safe: Edges {
            top: 0.0,
            right: 44.0,
            bottom: 20.0,
            left: 44.0,
        },
    };

    #[test]
    fn everything_fits_everywhere() {
        let small = Space {
            width: 320.0,
            height: 568.0,
            safe: Edges::default(),
        };
        let large = Space {
            width: 1512.0,
            height: 982.0,
            safe: Edges::default(),
        };
        for space in [PHONE, SIDEWAYS, small, large] {
            for kind in Kind::ALL {
                for place in Place::ALL {
                    for scale in [0.8, 1.0, 1.3] {
                        let wants = Wants::new(*kind);
                        let layout = lay_out(&wants, *place, &space, scale);
                        let on = format!("{kind} {place} {scale} {space:?}");
                        for (i, spot) in layout.spots.iter().enumerate() {
                            let r = spot.at;
                            let is_in = r.x >= 0.0 && r.y >= 0.0;
                            let is_in = is_in && r.x + r.w <= space.width + 0.1;
                            assert!(is_in && r.y + r.h <= space.height + 0.1, "{on} {r:?}");
                            // Nothing is on top of something else. What is round can be close to each other.
                            for other in &layout.spots[i + 1..] {
                                let (a, b) = (r.middle(), other.at.middle());
                                let far = (a.0 - b.0).hypot(a.1 - b.1);
                                let apart = other.at.distance(a).min(r.distance(b));
                                assert!(far > 20.0 && apart > 0.0, "{on} {spot:?} {other:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_it_takes() {
        let wants = Wants::new(Kind::Gamepad);
        let docked = lay_out(&wants, Place::Docked, &PHONE, 1.0);
        let takes = docked.takes;
        assert!(takes.bottom > 250.0 && takes.bottom < 520.0, "{takes:?}");
        assert_eq!(docked.panes[0].h, takes.bottom);
        let turned = lay_out(&wants, Place::Docked, &SIDEWAYS, 0.8);
        assert_eq!((turned.takes.bottom, turned.panes.len()), (0.0, 2));
        assert!(turned.takes.left > 150.0);
        let over = lay_out(&wants, Place::Overlay, &SIDEWAYS, 1.0);
        assert!(over.panes.is_empty() && over.takes.left > 150.0);
    }

    #[test]
    fn what_is_hidden_leaves_the_others_where_they_are() {
        let mut wants = Wants::new(Kind::FourButtons);
        let all = lay_out(&wants, Place::Docked, &PHONE, 1.0);
        wants.controls[2].is_hidden = true;
        let fewer = lay_out(&wants, Place::Docked, &PHONE, 1.0);
        assert_eq!(fewer.spots.len() + 1, all.spots.len());
        assert!(fewer.spots.iter().all(|s| all.spots.contains(s)));
    }

    #[test]
    fn distances_to_round_things() {
        let pill = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
        };
        assert_eq!(pill.distance((50.0, 50.0)), 10.0);
        assert!(pill.distance((0.0, 0.0)) > 5.0);
        assert!(pill.distance((20.0, 20.0)) < 0.0);
    }
}
