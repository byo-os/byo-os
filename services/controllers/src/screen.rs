//! The controller on the screen.

use std::time::Instant;

use byo::Prop;
use byo::screens::{Screen, Screens};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_pads::draw::{self, Look};
use byo_pads::hands::Hands;
use byo_pads::layout::{Edges, Grip, Layout, Panel, Place, Space, float, lay_out};
use byo_pads::state::State;
use byo_pads::wants::Wants;

/// Below the keyboard, and above panels and windows
const ORDER: &str = "894000";
/// The smallest and the largest one that the settings have
const SIZES: (f64, f64) = (0.6, 1.6);
/// All of it
const FRAME: &str = "on-screen";
const INSET: &str = "inset";
const SPACE: &str = "space";
/// Phones have a line at the lower edge that one swipes from.
const LOWER_EDGE: f64 = 20.0;

/// Why it is there, and how it should be
#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    pub wants: Wants,
    pub place: Place,
    pub size: f64,
    pub opacity: f64,
    pub look: Look,
    /// Where someone has moved the floating one
    pub moved: Option<(f64, f64)>,
}

/// What someone did to the floating one
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Done {
    Moved(f64, f64),
    Resized(f64),
    Closed,
}

/// A finger on its bar or corner
#[derive(Debug, Clone)]
struct Carry {
    id: String,
    grip: Grip,
    /// Where the finger was, and where the panel and how large
    from: (f64, f64),
    start: Panel,
    at: (f64, f64),
}

impl Carry {
    fn by(&self) -> (f64, f64) {
        (self.at.0 - self.from.0, self.at.1 - self.from.1)
    }

    /// Where the panel is now, and its size
    fn now(&self) -> ((f64, f64), f64) {
        let (x, y) = self.by();
        let Panel { at, scale } = self.start;
        match self.grip {
            Grip::Move => ((at.x + x, at.y + y), scale),
            Grip::Resize => {
                let (w, h) = (at.w + x, at.h + y);
                // The corner stays as close to the finger as the shape of the panel lets it.
                let factor = (w * at.w + h * at.h) / (at.w * at.w + at.h * at.h);
                ((at.x, at.y), (scale * factor).clamp(SIZES.0, SIZES.1))
            }
            Grip::Close => ((at.x, at.y), scale),
        }
    }
}

#[derive(Default)]
pub struct OnScreen {
    pub hands: Hands,
    wish: Option<Wish>,
    space: Option<Space>,
    /// Where the screen that it is on begins
    origin: (f64, f64),
    pub layout: Layout,
    has_frame: bool,
    opacity: f64,
    panes: Parts,
    controls: Parts,
    reserved: Option<Vec<Prop>>,
    inset: Option<Vec<Prop>>,
    carry: Option<Carry>,
    /// The mouse holds something on it, not a finger.
    is_by_mouse: bool,
}

/// Where one can touch something on a screen
fn space_of(screen: &Screen) -> Space {
    let whole = screen.whole();
    let (width, height) = (whole.width, whole.height);
    let is_wide = width > height;
    let mut safe = Edges::default();
    if screen.is_phone() {
        safe.bottom = LOWER_EDGE;
        if let Some(cutout) = screen.cutout.filter(|_| is_wide) {
            let (left, right) = (cutout.right(), width - cutout.x);
            match left < right {
                true => safe.left = left,
                false => safe.right = right,
            }
        }
    }
    Space {
        width,
        height,
        safe,
    }
}

impl OnScreen {
    pub fn wants(&self) -> Option<&Wants> {
        self.wish.as_ref().map(|w| &w.wants)
    }

    pub fn is_by_mouse(&self) -> bool {
        self.is_by_mouse
    }

    pub fn is_over(&self) -> bool {
        self.wish
            .as_ref()
            .is_some_and(|w| w.place == Place::Overlay)
    }

    pub fn state(&self) -> State {
        match &self.wish {
            Some(wish) => self.hands.state(&self.layout, &wish.wants),
            None => State::default(),
        }
    }

    /// Whether the layout is another one now
    pub fn update(&mut self, wish: Option<Wish>, screens: &Screens) -> bool {
        let screen = screens.main();
        let wish = wish.filter(|_| screen.is_some());
        let space = screen.map(space_of);
        let origin = screen.map_or((0.0, 0.0), |s| (s.place.x, s.place.y));
        if (&wish, space, origin) == (&self.wish, self.space, self.origin) {
            return false;
        }
        let same_controls = |a: &Wants, b: &Wants| {
            let of = |w: &Wants| {
                w.controls
                    .iter()
                    .map(|c| (c.id.clone(), c.shape))
                    .collect::<Vec<_>>()
            };
            of(a) == of(b)
        };
        // Who plays goes on if only a label is another one.
        let is_same = match (&self.wish, &wish) {
            (Some(old), Some(new)) => same_controls(&old.wants, &new.wants),
            _ => false,
        };
        if !is_same || space != self.space {
            self.hands.lift_all();
        }
        let old = std::mem::take(&mut self.layout);
        (self.wish, self.space, self.origin) = (wish, space, origin);
        self.place();
        old != self.layout || !is_same
    }

    fn place(&mut self) {
        let (Some(wish), Some(space)) = (&self.wish, &self.space) else {
            return;
        };
        self.layout = match wish.place {
            Place::Floating => {
                let (moved, size) = match &self.carry {
                    Some(carry) => {
                        let (at, size) = carry.now();
                        (Some(at), size)
                    }
                    None => (wish.moved, wish.size),
                };
                float(&wish.wants, space, size, moved)
            }
            place => lay_out(&wish.wants, place, space, wish.size),
        };
    }

    /// A finger on the bar of the floating one and so on. `None` if it is about the controls.
    pub fn carry(&mut self, kind: &str, props: &[Prop]) -> Option<Vec<Done>> {
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (
            of("client-x") - self.origin.0,
            of("client-y") - self.origin.1,
        );
        let id = get(props, "pointer-id").unwrap_or("1");
        if kind == "pointerdown" {
            let start = self.layout.panel?;
            let grip = start.grip(at)?;
            self.carry = Some(Carry {
                id: id.to_owned(),
                grip,
                from: at,
                start,
                at,
            });
            return Some(Vec::new());
        }
        let carry = self.carry.as_mut().filter(|c| c.id == id)?;
        match kind {
            "pointermove" | "pointerup" => carry.at = at,
            "pointercancel" | "lostpointercapture" => {}
            // Others, such as `gotpointercapture`, don't end it.
            _ => return Some(Vec::new()),
        }
        self.place();
        if kind == "pointermove" {
            return Some(Vec::new());
        }
        let carry = self.carry.take()?;
        let panel = self.layout.panel?;
        Some(match carry.grip {
            Grip::Close if kind == "pointerup" && panel.close().distance(at) <= 8.0 => {
                vec![Done::Closed]
            }
            Grip::Close => Vec::new(),
            _ if carry.by() == (0.0, 0.0) => Vec::new(),
            Grip::Move => vec![Done::Moved(panel.at.x, panel.at.y)],
            // It would be in the middle again, if nobody has moved it.
            Grip::Resize => vec![
                Done::Moved(panel.at.x, panel.at.y),
                Done::Resized(carry.now().1),
            ],
        })
    }

    /// A finger on it. Whether it is one of ours, and what is pressed now may be different.
    pub fn touch(&mut self, kind: &str, props: &[Prop], now: Instant) -> bool {
        let Some(wish) = &self.wish else {
            return false;
        };
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (
            of("client-x") - self.origin.0,
            of("client-y") - self.origin.1,
        );
        let id = get(props, "pointer-id").unwrap_or("1");
        let (hands, layout) = (&mut self.hands, &self.layout);
        match kind {
            "pointerdown" => {
                let is_it = hands.touch(id, at, layout, &wish.wants, now);
                if is_it {
                    self.is_by_mouse = !matches!(get(props, "pointer-type"), Some("touch" | "pen"));
                }
                return is_it;
            }
            "pointermove" => hands.slide(id, at, layout, &wish.wants, now),
            "pointerup" | "pointercancel" | "lostpointercapture" => hands.lift(id, now),
            _ => return false,
        }
        true
    }

    /// How much of each edge the safe area of a game has to leave out, if it fills the screen
    pub fn takes(&self) -> Edges {
        self.layout.takes
    }

    fn take_space(&mut self, out: &SharedOut) {
        let takes = self.layout.takes;
        let px = |v: f64| format!("{v:.0}");
        // Everything ends above one that is below all else, as above a keyboard that is always there.
        let inset =
            (takes.bottom > 0.0 && !self.is_over()).then(|| vec![val("bottom", px(takes.bottom))]);
        let has_sides = takes.left + takes.right > 0.0 && !self.is_over();
        let reserved = has_sides.then(|| {
            let sides = [("left", takes.left), ("right", takes.right)];
            let sides = sides.into_iter().filter(|(_, v)| *v > 0.0);
            let mut props: Vec<Prop> = sides.map(|(name, v)| val(name, px(v))).collect();
            props.push(flag("safe"));
            props
        });
        for (kind, id, old, new) in [
            ("screen-inset", INSET, &mut self.inset, inset),
            ("reserve", SPACE, &mut self.reserved, reserved),
        ] {
            if *old != new {
                out.batch(|em| match &new {
                    Some(props) => em.upsert(kind, id, props),
                    None => em.destroy(kind, id),
                });
                *old = new;
            }
        }
    }

    pub fn draw(&mut self, out: &SharedOut) {
        self.take_space(out);
        let Some(wish) = &self.wish else {
            if std::mem::take(&mut self.has_frame) {
                out.batch(|em| em.destroy("view", FRAME));
                self.panes.clear();
                self.controls.clear();
            }
            return;
        };
        let mut page = Page::new(());
        // Left is left on a controller in all languages.
        let class = "dir-ltr absolute left-0 top-0 w-full h-full overflow-clip pointer-events-none";
        let props = [
            val("order", ORDER),
            val("class", class),
            val("opacity", format!("{}", wish.opacity)),
        ];
        if !self.has_frame {
            page.put_with("view", FRAME, &props, |page| {
                let class = "absolute inset-0 pointer-events-none";
                page.view("panes", class, |_| ());
                page.view("controls", class, |_| ());
            });
        } else if wish.opacity != self.opacity {
            page.patch("view", FRAME, &props[2..]);
        }
        (self.has_frame, self.opacity) = (true, wish.opacity);
        let panes = draw::panes(&self.layout);
        self.panes.update("panes", panes, &mut page);
        let controls = draw::controls(&self.layout, &wish.wants, &self.hands, &wish.look);
        self.controls.update("controls", controls, &mut page);
        page.send(out);
    }
}
