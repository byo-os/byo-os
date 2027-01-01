//! The switchboard: what gives sound is at the left, what takes it at the right, and cables are between them.
//! This only knows where everything is.

use crate::model::{Model, Port};
use byo_kit::tr;

pub type Point = (f64, f64);

/// How wide a card is, unless there is less space, and how high without its channels
pub const CARD: (f64, f64) = (232.0, 48.0);
/// How high the line of a channel is
pub const ROW: f64 = 22.0;
/// Between cards, and around all of them
const GAP: f64 = 12.0;
/// Between both sides, for the cables
const BETWEEN: f64 = 64.0;
pub const SIDE: f64 = 24.0;
/// Where the first card is, below the titles
const TOP: f64 = 48.0;

/// How close the pointer has to be to a socket, and to a cable
const NEAR: f64 = 16.0;
const NEAR_CABLE: f64 = 7.0;

/// A program, a microphone or a loudspeaker
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// The ID of the stream or device
    pub id: String,
    pub title: String,
    pub detail: String,
    pub icon: String,
    pub is_left: bool,
    pub at: Point,
    pub height: f64,
}

/// Where a cable can be plugged in
#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    /// The ID of the port, or that of the card if all of its channels are one
    pub id: String,
    /// The card
    pub of: usize,
    pub is_out: bool,
    /// The middle
    pub at: Point,
    /// Empty if it stands for all
    pub label: String,
}

/// From one socket to another
#[derive(Debug, Clone, PartialEq)]
pub struct Cable {
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Board {
    pub cards: Vec<Card>,
    pub sockets: Vec<Socket>,
    pub cables: Vec<Cable>,
    /// How wide the cards are
    pub wide: f64,
    pub height: f64,
}

const SPEAKER: &str = "sf:hifispeaker.fill sf:hifispeaker fd:audio-speakers";
const MICROPHONE: &str = "sf:mic.fill fd:audio-input-microphone";

/// Everything that belongs at a side, without its place
fn cards(model: &Model, is_left: bool) -> Vec<Card> {
    let card = |id: &str, title: &str, detail: &str, icon: &str| Card {
        id: id.to_owned(),
        title: title.to_owned(),
        detail: detail.to_owned(),
        icon: icon.to_owned(),
        is_left,
        at: (0.0, 0.0),
        height: CARD.1,
    };
    let streams = model.streams.iter().filter(|s| s.is_output == is_left);
    let streams = streams.map(|s| card(&s.id, &s.name, &s.detail, &s.icon));
    let icon = if is_left { MICROPHONE } else { SPEAKER };
    let devices = model.devices(!is_left);
    let devices = devices.map(|d| card(&d.id, &d.name, "", icon));
    let mut all: Vec<_> = match is_left {
        true => streams.chain(devices).collect(),
        false => devices.chain(streams).collect(),
    };
    if is_left && needs_monitors(model) {
        let monitors = model.devices(true);
        // Translators: What a loudspeaker plays, as a source of sound to record
        all.extend(monitors.map(|d| card(&d.id, &d.name, tr!("Monitor"), SPEAKER)));
    }
    all
}

/// What loudspeakers play is only of interest if something could record it, or does.
fn needs_monitors(model: &Model) -> bool {
    let is_monitor = |id: &String| model.ports.iter().any(|p| p.is_monitor && p.id == *id);
    model.streams.iter().any(|s| !s.is_output)
        || model.links.iter().any(|(from, _)| is_monitor(from))
}

impl Board {
    pub fn new(model: &Model, width: f64, has_channels: bool) -> Self {
        let space = (width - 2.0 * SIDE - BETWEEN) / 2.0;
        let wide = match width > 0.0 {
            true => space.clamp(96.0, CARD.0).floor(),
            false => CARD.0,
        };
        let mut board = Self {
            wide,
            ..Self::default()
        };
        for is_left in [true, false] {
            let mut y = TOP;
            for mut card in cards(model, is_left) {
                let x = if is_left {
                    SIDE
                } else {
                    (width - SIDE - wide).max(SIDE + wide)
                };
                card.at = (x, y);
                board.add(card, model, has_channels);
                let height = board.cards.last().map_or(0.0, |c| c.height);
                y += height + GAP;
            }
            board.height = board.height.max(y + GAP);
        }
        board.cables = board.cables(model, has_channels);
        board
    }

    fn add(&mut self, mut card: Card, model: &Model, has_channels: bool) {
        let of = self.cards.len();
        let x = card.at.0 + if card.is_left { self.wide } else { 0.0 };
        let socket = |id: &str, y: f64, label: &str| Socket {
            id: id.to_owned(),
            of,
            is_out: card.is_left,
            at: (x, card.at.1 + y),
            label: label.to_owned(),
        };
        let fits = |p: &&Port| p.of == card.id && p.is_out == card.is_left;
        let ports: Vec<_> = model.ports.iter().filter(fits).collect();
        let mut height = CARD.1;
        if has_channels {
            let y = |i: usize| CARD.1 + ROW * (i as f64 + 0.5) - 2.0;
            let sockets = ports.iter().enumerate();
            let sockets = sockets.map(|(i, p)| socket(&p.id, y(i), &p.label));
            self.sockets.extend(sockets);
            if !ports.is_empty() {
                height += ROW * ports.len() as f64 + 4.0;
            }
        } else {
            self.sockets.push(socket(&card.id, CARD.1 / 2.0, ""));
        }
        card.height = height;
        self.cards.push(card);
    }

    fn cables(&self, model: &Model, has_channels: bool) -> Vec<Cable> {
        let of = |port: &str| {
            let port = model.ports.iter().find(|p| p.id == port)?;
            Some(port.of.as_str())
        };
        let mut all = Vec::new();
        for (from, to) in &model.links {
            let ends = match has_channels {
                true => Some((from.as_str(), to.as_str())),
                false => of(from).zip(of(to)),
            };
            let sockets = ends
                .and_then(|(from, to)| Some((self.socket(from, true)?, self.socket(to, false)?)));
            // Those of all channels are one.
            let cable = sockets.map(|(from, to)| Cable { from, to });
            all.extend(cable.filter(|c| !all.contains(c)));
        }
        all
    }

    pub fn socket(&self, id: &str, is_out: bool) -> Option<usize> {
        let mut sockets = self.sockets.iter();
        sockets.position(|s| s.id == id && s.is_out == is_out)
    }

    /// The closest socket to a point, out of some
    fn closest(&self, at: Point, fits: impl Fn(&Socket) -> bool) -> Option<(usize, f64)> {
        let sockets = self.sockets.iter().enumerate().filter(|(_, s)| fits(s));
        let far = sockets.map(|(i, s)| (i, distance(s.at, at)));
        far.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The one that the pointer is on
    pub fn hit(&self, at: Point) -> Option<usize> {
        let closest = self.closest(at, |_| true);
        closest.filter(|(_, far)| *far <= NEAR).map(|(i, _)| i)
    }

    /// Where a cable would be plugged in that someone lets go of. All of a card counts.
    pub fn target(&self, from: usize, at: Point) -> Option<usize> {
        let is_out = !self.sockets.get(from)?.is_out;
        let closest = self.closest(at, |s| s.is_out == is_out);
        if let Some((i, _)) = closest.filter(|(_, far)| *far <= NEAR * 1.5) {
            return Some(i);
        }
        let is_in = |c: &Card| {
            let (x, y) = (at.0 - c.at.0, at.1 - c.at.1);
            c.is_left == is_out && (0.0..=self.wide).contains(&x) && (0.0..=c.height).contains(&y)
        };
        let card = self.cards.iter().position(is_in)?;
        self.closest(at, |s| s.of == card).map(|(i, _)| i)
    }

    pub fn curve_of(&self, cable: &Cable) -> [Point; 4] {
        curve(self.sockets[cable.from].at, self.sockets[cable.to].at)
    }

    pub fn hit_cable(&self, at: Point) -> Option<usize> {
        let far = |c: &Cable| {
            let points = points(self.curve_of(c));
            let pieces = points.windows(2).map(|p| distance_to_line(at, p[0], p[1]));
            pieces.fold(f64::MAX, f64::min)
        };
        let far = self.cables.iter().map(far).enumerate();
        let closest = far.min_by(|a, b| a.1.total_cmp(&b.1));
        closest
            .filter(|(_, far)| *far <= NEAR_CABLE)
            .map(|(i, _)| i)
    }

    /// The number of its color. Each source has its own.
    pub fn color_of(&self, socket: usize) -> usize {
        self.sockets.get(socket).map_or(0, |s| s.of)
    }
}

/// A line that leaves both ends straight to the side: the ends, and two points that pull it
pub fn curve(from: Point, to: Point) -> [Point; 4] {
    let pull = ((to.0 - from.0).abs() / 2.0).max(40.0);
    [from, (from.0 + pull, from.1), (to.0 - pull, to.1), to]
}

/// Points on a curve
fn points([a, b, c, d]: [Point; 4]) -> Vec<Point> {
    const COUNT: usize = 32;
    let at = |t: f64| {
        let s = 1.0 - t;
        let parts = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        let of = |a: f64, b: f64, c: f64, d: f64| {
            parts[0] * a + parts[1] * b + parts[2] * c + parts[3] * d
        };
        (of(a.0, b.0, c.0, d.0), of(a.1, b.1, c.1, d.1))
    };
    (0..=COUNT).map(|i| at(i as f64 / COUNT as f64)).collect()
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn distance_to_line(at: Point, from: Point, to: Point) -> f64 {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let length = x * x + y * y;
    let along = (at.0 - from.0) * x + (at.1 - from.1) * y;
    let part = if length > 0.0 {
        (along / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(at, (from.0 + part * x, from.1 + part * y))
}
