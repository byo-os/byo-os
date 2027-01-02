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
        /// In a small panel that one can move, with everything else around it
        Floating = "floating",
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
    /// The floating one, which is also what is behind it
    pub panel: Option<Panel>,
}

/// What a floating one has besides the controls
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    pub at: Rect,
    /// How large the controls are there
    pub scale: f64,
}

/// The bar at the top of a panel, with which one moves it
pub const BAR: f64 = 26.0;
/// The lower right corner, which changes its size
const CORNER: f64 = 26.0;

/// The parts of a panel that aren't controls
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    Resize,
    Close,
}

impl Panel {
    pub fn close(&self) -> Rect {
        let Rect { x, y, w, .. } = self.at;
        Rect {
            x: x + w - BAR - 2.0,
            y: y + 2.0,
            w: BAR,
            h: BAR,
        }
    }

    /// What is at a place. Controls come first where they are, except for the bar and the corner.
    pub fn grip(&self, (x, y): (f64, f64)) -> Option<Grip> {
        let Rect {
            x: left,
            y: top,
            w,
            h,
        } = self.at;
        let (right, bottom) = (left + w, top + h);
        let is_in = x >= left && x <= right && y >= top && y <= bottom;
        Some(match () {
            () if !is_in => return None,
            () if self.close().distance((x, y)) <= 2.0 => Grip::Close,
            () if y <= top + BAR => Grip::Move,
            () if x >= right - CORNER && y >= bottom - CORNER => Grip::Resize,
            () => return None,
        })
    }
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

/// The same between Start and Select on top of a game
const APART: f64 = 150.0;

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

/// The same in a panel. It is where someone has put it, or else above the lower edge.
pub fn float(wants: &Wants, space: &Space, scale: f64, at: Option<(f64, f64)>) -> Layout {
    /// More than any of them needs
    const FREE: f64 = 4000.0;
    /// From the edges of the screen
    const AWAY: f64 = 8.0;
    let inside = |width: f64, scale: f64| {
        let space = Space {
            width,
            height: FREE - 1.0,
            safe: Edges::default(),
        };
        arrange(wants, Place::Floating, &space, scale, true)
    };
    // The sides as they are, and what is in the middle next to each other
    let size = |scale: f64| {
        let all = inside(FREE, scale);
        let is_pill = |s: &&Spot| (s.at.h - PILL.1 * scale).abs() < 0.1 && s.at.w > s.at.h;
        let pills = all.spots.iter().filter(is_pill).count().max(1) as f64;
        let wide = all.takes.left + all.takes.right + pills * (PILL.0 + GAP) * scale;
        let top = { all.spots.iter() }.map(|s| s.at.y).fold(FREE, f64::min);
        (wide, FREE - 1.0 - top + BAR + 4.0)
    };
    let (wide, high) = size(scale);
    let fits = ((space.width - 2.0 * AWAY) / wide).min((space.height - 2.0 * AWAY) / high);
    let scale = scale * fits.min(1.0);
    let (w, h) = size(scale);
    let most = (
        (space.width - w - AWAY).max(0.0),
        (space.height - h - AWAY).max(0.0),
    );
    let (x, y) = at.unwrap_or(((space.width - w) / 2.0, most.1 - 16.0));
    let (x, y) = (
        x.clamp(AWAY.min(most.0), most.0),
        y.clamp(AWAY.min(most.1), most.1),
    );
    let mut new = inside(w, scale);
    let down = y + h - (FREE - 1.0);
    for spot in &mut new.spots {
        spot.at = spot.at.moved(x, down);
    }
    let at = Rect { x, y, w, h };
    Layout {
        panes: vec![at],
        takes: Edges::default(),
        panel: Some(Panel { at, scale }),
        ..new
    }
}

pub fn lay_out(wants: &Wants, place: Place, space: &Space, scale: f64) -> Layout {
    if place == Place::Floating {
        return float(wants, space, scale, None);
    }
    arrange(wants, place, space, scale, space.width > space.height)
}

/// `is_wide` is whether there is space for something between both sides.
fn arrange(wants: &Wants, place: Place, space: &Space, scale: f64, is_wide: bool) -> Layout {
    let Space {
        width,
        height,
        safe,
    } = *space;
    use Button as B;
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
        Place::Overlay | Place::Floating => false,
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
    let at_left = pills(wants, &[B::Select, B::LeftThumb]);
    let at_right = pills(wants, &[&[B::Start, B::RightThumb], &others[..]].concat());
    // On top of a game, those next to the thumbs leave the middle free, where most of it happens.
    let mut beside = None;
    if is_split {
        of_left.extend(at_left);
        of_right.extend(at_right);
    } else if matches!(place, Place::Overlay | Place::Floating) && is_wide {
        beside = Some((at_left, at_right));
        middle = pills(wants, &[&all[..], &others].concat());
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
    let (left_end, right_end) = (
        safe.left + MARGIN + l.0 * scale,
        width - safe.right - MARGIN - r.0 * scale,
    );
    let wide = beside
        .as_ref()
        .map_or(0.0, |(a, b)| sizes(a).0 + sizes(b).0)
        * scale;
    match beside.filter(|_| right_end - left_end >= wide + 2.0 * GAP + APART) {
        Some((at_left, at_right)) => {
            let (a, b) = (sizes(&at_left), sizes(&at_right));
            add(at_left, left_end + GAP, top_of(a.1, 0.0));
            add(at_right, right_end - GAP - b.0 * scale, top_of(b.1, 0.0));
        }
        None => {
            // In a panel, one side can be much smaller.
            let (from, to) = match place {
                Place::Floating => (left_end, right_end),
                _ => (0.0, width),
            };
            add(middle, (from + to - m.0 * scale) / 2.0, top_of(m.1, 0.0));
        }
    }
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
    } else if !matches!(place, Place::Overlay | Place::Floating) {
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
    fn start_and_select_are_at_the_sides_on_a_wide_screen() {
        let wants = Wants::new(Kind::Gamepad);
        let at = |space: &Space, button| {
            let all = lay_out(&wants, Place::Overlay, space, 1.0);
            let control = find(&wants, Input::Button(button)).unwrap();
            let spot = all.spots.into_iter().find(|s| s.control == control);
            spot.unwrap().at.middle().0
        };
        let middle = SIDEWAYS.width / 2.0;
        assert!(at(&SIDEWAYS, Button::Select) < middle - APART / 2.0);
        assert!(at(&SIDEWAYS, Button::Start) > middle + APART / 2.0);
        let apart = at(&PHONE, Button::Start) - at(&PHONE, Button::Select);
        assert!(apart < 2.0 * (PILL.0 + GAP) + 1.0);
    }

    #[test]
    fn a_panel_is_where_it_was_put() {
        let wants = Wants::new(Kind::Gamepad);
        for space in [&PHONE, &SIDEWAYS] {
            let all = float(&wants, space, 1.0, Some((5000.0, 0.0)));
            let at = all.panel.unwrap().at;
            assert!(at.x + at.w <= space.width && at.y >= 0.0 && at.y + at.h <= space.height);
            for spot in &all.spots {
                let Rect { x, y, w, h } = spot.at;
                assert!(x >= at.x && x + w <= at.x + at.w, "{spot:?} {at:?}");
                assert!(y >= at.y + BAR && y + h <= at.y + at.h, "{spot:?} {at:?}");
            }
        }
        let large = Space {
            width: 1600.0,
            height: 1000.0,
            safe: Edges::default(),
        };
        let panel = float(&wants, &large, 1.0, Some((100.0, 50.0)))
            .panel
            .unwrap();
        assert_eq!((panel.at.x, panel.at.y, panel.scale), (100.0, 50.0, 1.0));
        assert_eq!(panel.grip((300.0, 60.0)), Some(Grip::Move));
        let corner = (panel.at.x + panel.at.w - 3.0, panel.at.y + panel.at.h - 3.0);
        assert_eq!(panel.grip(corner), Some(Grip::Resize));
        assert_eq!(panel.grip(panel.close().middle()), Some(Grip::Close));
        assert_eq!(panel.grip((10.0, 10.0)), None);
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
