//! How the map looks, and what is on it. All of it is data: colors, and a row for each kind of thing.
//!
//! It is calm on purpose: a soft ground, white streets, few names. What isn't in a row isn't on the map.
//! `layer` and `classes` are those of OpenMapTiles, see <https://openmaptiles.org/schema/>. A class can also be a
//! subclass. If several rows fit, the last one counts. Levels are those of our tiles, which have 256 px.

use byo_kit::tr_later;
/// Something for some levels. In between, it is in between, and before the first and after the last it stays.
pub type Steps = &'static [(f32, f32)];

pub fn at(steps: Steps, level: f32) -> f32 {
    let after = steps.iter().position(|(from, _)| *from > level);
    match after.unwrap_or(steps.len()) {
        0 => steps.first().map_or(0.0, |s| s.1),
        i if i == steps.len() => steps[i - 1].1,
        i => {
            let ((from, a), (to, b)) = (steps[i - 1], steps[i]);
            a + (b - a) * (level - from) / (to - from)
        }
    }
}

/// What has a color of its own
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Ground,
    Built,
    Grass,
    Park,
    Wood,
    Sand,
    Ice,
    Water,
    Pitch,
    Hospital,
    School,
    Airport,
    Runway,
    Street,
    StreetEdge,
    Trunk,
    TrunkEdge,
    Motorway,
    MotorwayEdge,
    Tunnel,
    Path,
    Rail,
    Ferry,
    Country,
    State,
    House,
    HouseEdge,
    LitWall,
    DarkWall,
    Text,
    FaintText,
    StreetText,
    WaterText,
    GreenText,
    Shield,
    Dot,
}

/// Which colors the map has, and what is left out
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Theme {
    pub is_dark: bool,
    /// Only gray
    pub is_quiet: bool,
    /// Other colors, see [`Paint`]
    paints: [Option<[u8; 3]>; PAINTS.len()],
    /// What isn't there: a bit for each [`Layer`]
    hidden: u16,
}

/// What an app can give another color. All that belongs to it gets one that fits, such as the edges of streets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    Land,
    Water,
    Green,
    Streets,
    Roads,
    Buildings,
    Borders,
    Text,
}

/// Their names, in their order
const PAINTS: [(Paint, &str); 8] = [
    (Paint::Land, "land"),
    (Paint::Water, "water"),
    (Paint::Green, "green"),
    (Paint::Streets, "streets"),
    (Paint::Roads, "roads"),
    (Paint::Buildings, "buildings"),
    (Paint::Borders, "borders"),
    (Paint::Text, "text"),
];

/// How a color is made from that of a [`Paint`]
enum Shade {
    Same,
    /// With so much less light
    Darker(f32),
    /// With such a share of the ground
    Fainter(f32),
}

impl Ink {
    /// What decides about its color, if an app wants that
    fn paint(self) -> Option<(Paint, Shade)> {
        use Shade::{Darker, Fainter, Same};
        Some(match self {
            Self::Ground => (Paint::Land, Same),
            Self::Built | Self::School | Self::Hospital => (Paint::Land, Darker(0.02)),
            Self::Airport => (Paint::Land, Darker(0.05)),
            Self::Tunnel => (Paint::Land, Darker(0.04)),
            Self::Water => (Paint::Water, Same),
            Self::Ferry => (Paint::Water, Darker(0.15)),
            Self::WaterText => (Paint::Water, Darker(0.45)),
            Self::Park | Self::Wood | Self::Pitch => (Paint::Green, Same),
            Self::Grass => (Paint::Green, Fainter(0.4)),
            Self::GreenText => (Paint::Green, Darker(0.5)),
            Self::Street | Self::Dot => (Paint::Streets, Same),
            Self::StreetEdge => (Paint::Streets, Darker(0.14)),
            Self::Path | Self::Runway => (Paint::Streets, Darker(0.1)),
            Self::Trunk | Self::Motorway | Self::Shield => (Paint::Roads, Same),
            Self::TrunkEdge | Self::MotorwayEdge => (Paint::Roads, Darker(0.14)),
            Self::House => (Paint::Buildings, Same),
            Self::HouseEdge | Self::LitWall => (Paint::Buildings, Darker(0.08)),
            Self::DarkWall => (Paint::Buildings, Darker(0.2)),
            Self::Country => (Paint::Borders, Same),
            Self::State => (Paint::Borders, Fainter(0.5)),
            Self::Text => (Paint::Text, Same),
            Self::StreetText => (Paint::Text, Fainter(0.2)),
            Self::FaintText => (Paint::Text, Fainter(0.3)),
            Self::Rail | Self::Sand | Self::Ice => return None,
        })
    }
}

/// What can be left out. Houses and points aren't here, as they have switches of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    PlaceNames,
    StreetNames,
    WaterNames,
    ParkNames,
    RoadNumbers,
    Roads,
    Paths,
    Rails,
    Ferries,
    Airports,
    Borders,
    Water,
    Green,
}

const LAYERS: [(Layer, &str); 13] = [
    (Layer::PlaceNames, "place-names"),
    (Layer::StreetNames, "street-names"),
    (Layer::WaterNames, "water-names"),
    (Layer::ParkNames, "park-names"),
    (Layer::RoadNumbers, "road-numbers"),
    (Layer::Roads, "roads"),
    (Layer::Paths, "paths"),
    (Layer::Rails, "rails"),
    (Layer::Ferries, "ferries"),
    (Layer::Airports, "airports"),
    (Layer::Borders, "borders"),
    (Layer::Water, "water"),
    (Layer::Green, "green"),
];

/// In the order of [`Ink`]: light, dark, quiet and light, quiet and dark
const COLORS: [(Ink, [u32; 4]); 36] = [
    (Ink::Ground, [0xf7f4ee, 0x26282c, 0xf5f5f5, 0x272727]),
    (Ink::Built, [0xf2eee6, 0x2a2c31, 0xf1f1f1, 0x2b2b2b]),
    (Ink::Grass, [0xe4efd8, 0x28332c, 0xeeeeee, 0x2c2c2c]),
    (Ink::Park, [0xd3e8c3, 0x2a3b2e, 0xe8e8e8, 0x303030]),
    (Ink::Wood, [0xd9e9cb, 0x27352c, 0xebebeb, 0x2e2e2e]),
    (Ink::Sand, [0xf4ecd4, 0x34322b, 0xf1f1f1, 0x2d2d2d]),
    (Ink::Ice, [0xf3f8fa, 0x2f353b, 0xfafafa, 0x303030]),
    (Ink::Water, [0xb4dbee, 0x18303f, 0xdcdcdc, 0x1b1b1b]),
    (Ink::Pitch, [0xc9e2b8, 0x2f4334, 0xe4e4e4, 0x343434]),
    (Ink::Hospital, [0xf7e6e3, 0x37292c, 0xeeeeee, 0x2f2f2f]),
    (Ink::School, [0xf3ecdb, 0x312e29, 0xefefef, 0x2d2d2d]),
    (Ink::Airport, [0xeaeaf0, 0x2d2e36, 0xededed, 0x2e2e2e]),
    (Ink::Runway, [0xd8d9e2, 0x3b3d47, 0xdddddd, 0x3c3c3c]),
    (Ink::Street, [0xffffff, 0x494d54, 0xffffff, 0x4a4a4a]),
    (Ink::StreetEdge, [0xe3ded4, 0x1f2125, 0xe1e1e1, 0x202020]),
    (Ink::Trunk, [0xfdeec8, 0x544d38, 0xffffff, 0x4b4b4b]),
    (Ink::TrunkEdge, [0xead8a8, 0x201f1c, 0xd2d2d2, 0x1f1f1f]),
    (Ink::Motorway, [0xfbdd9b, 0x6c5b36, 0xffffff, 0x585858]),
    (Ink::MotorwayEdge, [0xe9c479, 0x211f1a, 0xc4c4c4, 0x1d1d1d]),
    (Ink::Tunnel, [0xeeeae1, 0x2f3136, 0xececec, 0x303030]),
    (Ink::Path, [0xe0d8ca, 0x3a3c41, 0xdedede, 0x393939]),
    (Ink::Rail, [0xcfcac3, 0x484b51, 0xcfcfcf, 0x484848]),
    (Ink::Ferry, [0x8fbfd9, 0x305468, 0xc2c2c2, 0x3a3a3a]),
    (Ink::Country, [0xb3a8b5, 0x6d6673, 0xaaaaaa, 0x6a6a6a]),
    (Ink::State, [0xd6cdd6, 0x47444d, 0xd2d2d2, 0x454545]),
    (Ink::House, [0xebe6dc, 0x303338, 0xeaeaea, 0x323232]),
    (Ink::HouseEdge, [0xded7ca, 0x3a3d43, 0xdddddd, 0x3c3c3c]),
    (Ink::LitWall, [0xded7c9, 0x2a2c31, 0xdedede, 0x2b2b2b]),
    (Ink::DarkWall, [0xc6bdac, 0x1d1e22, 0xc6c6c6, 0x1e1e1e]),
    (Ink::Text, [0x3b3936, 0xe6e4df, 0x3a3a3a, 0xe4e4e4]),
    (Ink::FaintText, [0x7d7770, 0x9c9992, 0x7b7b7b, 0x999999]),
    (Ink::StreetText, [0x6b655d, 0xaeaba4, 0x6a6a6a, 0xababab]),
    (Ink::WaterText, [0x4a8cb0, 0x6ea7c6, 0x7d7d7d, 0x8c8c8c]),
    (Ink::GreenText, [0x557f48, 0x83ae7a, 0x727272, 0x9a9a9a]),
    (Ink::Shield, [0xfbdd9b, 0x6c5b36, 0xffffff, 0x585858]),
    (Ink::Dot, [0xffffff, 0x494d54, 0xffffff, 0x4a4a4a]),
];

impl Theme {
    /// With all there is, in our colors
    pub const fn new(is_dark: bool, is_quiet: bool) -> Self {
        Self {
            is_dark,
            is_quiet,
            paints: [None; PAINTS.len()],
            hidden: 0,
        }
    }

    pub fn color(self, ink: Ink) -> [u8; 3] {
        if let Some((paint, shade)) = ink.paint()
            && let Some(color) = self.paints[paint as usize]
        {
            let towards = |to: [u8; 3], share| blend(color, to, share);
            return match shade {
                Shade::Same => color,
                Shade::Darker(share) => towards([0; 3], share),
                Shade::Fainter(share) => towards(self.color(Ink::Ground), share),
            };
        }
        let i = usize::from(self.is_dark) + 2 * usize::from(self.is_quiet);
        let [_, r, g, b] = COLORS[ink as usize].1[i].to_be_bytes();
        [r, g, b]
    }

    /// With other colors: names such as `water`, each with one
    pub fn painted<'a>(mut self, colors: impl Iterator<Item = (&'a str, [u8; 3])>) -> Self {
        for (name, color) in colors {
            if let Some((paint, _)) = PAINTS.iter().find(|(_, n)| *n == name) {
                self.paints[*paint as usize] = Some(color);
            }
        }
        self
    }

    /// Without these: names such as `roads`
    pub fn without<'a>(mut self, names: impl Iterator<Item = &'a str>) -> Self {
        for name in names {
            if let Some((layer, _)) = LAYERS.iter().find(|(_, n)| *n == name) {
                self.hidden |= 1 << *layer as u16;
            }
        }
        self
    }

    pub fn hides(self, layer: Option<Layer>) -> bool {
        layer.is_some_and(|layer| self.hidden & 1 << layer as u16 != 0)
    }

    /// The first one with a share of the second one, from 0 to 1
    pub fn mix(self, from: Ink, to: Ink, share: f32) -> [u8; 3] {
        blend(self.color(from), self.color(to), share)
    }

    /// For a prop
    pub fn hex(self, ink: Ink) -> String {
        let [r, g, b] = self.color(ink);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

fn blend(from: [u8; 3], to: [u8; 3], share: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| {
        let (from, to) = (f32::from(from[i]), f32::from(to[i]));
        (from + (to - from) * share).round() as u8
    })
}

fn fits(row: (&str, &[&str]), layer: &str, classes: [&str; 2]) -> bool {
    row.0 == layer && classes.iter().any(|c| row.1.contains(c))
}

// -- Areas ----------------------------------------------------------------------

/// The first ones are below the others.
pub struct Area {
    layer: &'static str,
    classes: &'static [&'static str],
    pub ink: Ink,
    pub from: u8,
}

impl Area {
    pub fn layer(&self) -> Option<Layer> {
        match self.ink {
            Ink::Water => Some(Layer::Water),
            Ink::Grass | Ink::Park | Ink::Wood | Ink::Pitch => Some(Layer::Green),
            Ink::Airport | Ink::Runway => Some(Layer::Airports),
            // Such as squares
            Ink::Street => Some(Layer::Roads),
            _ => None,
        }
    }
}

const fn area(layer: &'static str, classes: &'static [&'static str], ink: Ink, from: u8) -> Area {
    Area {
        layer,
        classes,
        ink,
        from,
    }
}

pub static AREAS: &[Area] = &[
    area(
        "landuse",
        &[
            "residential",
            "commercial",
            "industrial",
            "retail",
            "railway",
        ],
        Ink::Built,
        8,
    ),
    area(
        "landuse",
        &["school", "college", "university"],
        Ink::School,
        14,
    ),
    area("landuse", &["hospital"], Ink::Hospital, 14),
    area("park", &["national_park"], Ink::Grass, 6),
    area("landcover", &["ice"], Ink::Ice, 0),
    area("landcover", &["sand"], Ink::Sand, 9),
    area("landcover", &["grass"], Ink::Grass, 9),
    area("landcover", &["wood"], Ink::Wood, 7),
    area("landuse", &["cemetery"], Ink::Wood, 12),
    area(
        "landcover",
        &["park", "garden", "village_green", "recreation_ground"],
        Ink::Park,
        11,
    ),
    area(
        "landuse",
        &["pitch", "playground", "stadium", "track"],
        Ink::Pitch,
        15,
    ),
    area(
        "aeroway",
        &["aerodrome", "apron", "heliport"],
        Ink::Airport,
        11,
    ),
    area(
        "aeroway",
        &["runway", "taxiway", "helipad"],
        Ink::Runway,
        11,
    ),
    area(
        "water",
        &["ocean", "sea", "lake", "river", "pond", "dock", "reservoir"],
        Ink::Water,
        0,
    ),
    area("water", &["swimming_pool"], Ink::Water, 17),
    area("transportation", &["pier", "bridge"], Ink::Ground, 13),
    area(
        "transportation",
        &["path", "pedestrian", "platform"],
        Ink::Street,
        15,
    ),
];

/// The place of the row for something. Classes that it doesn't have are empty.
pub fn area_of(layer: &str, classes: [&str; 2]) -> Option<usize> {
    AREAS
        .iter()
        .rposition(|a| fits((a.layer, a.classes), layer, classes))
}

// -- Lines ----------------------------------------------------------------------

/// The first ones are below the others, except for bridges and tunnels.
pub struct Line {
    layer: &'static str,
    classes: &'static [&'static str],
    pub ink: Ink,
    /// What is a bit wider below it
    pub edge: Option<Ink>,
    pub from: u8,
    /// In px
    pub width: Steps,
    pub dash: Option<[f32; 2]>,
}

const fn line(
    layer: &'static str,
    classes: &'static [&'static str],
    ink: Ink,
    from: u8,
    width: Steps,
) -> Line {
    Line {
        layer,
        classes,
        ink,
        edge: None,
        from,
        width,
        dash: None,
    }
}

impl Line {
    pub fn layer(&self) -> Option<Layer> {
        match self.ink {
            Ink::Water => Some(Layer::Water),
            Ink::Ferry => Some(Layer::Ferries),
            Ink::Runway => Some(Layer::Airports),
            Ink::Rail => Some(Layer::Rails),
            Ink::Path => Some(Layer::Paths),
            Ink::Country | Ink::State => Some(Layer::Borders),
            _ => Some(Layer::Roads),
        }
    }

    const fn edge(mut self, ink: Ink) -> Self {
        self.edge = Some(ink);
        self
    }

    const fn dash(mut self, dash: [f32; 2]) -> Self {
        self.dash = Some(dash);
        self
    }
}

/// From this level on, there is enough space for edges.
pub const EDGES_FROM: u8 = 11;
/// How wide they are on each side, in px
pub const EDGE: f32 = 0.75;

const STREET: Steps = &[
    (13.0, 0.6),
    (15.0, 2.4),
    (17.0, 8.0),
    (19.0, 16.0),
    (20.0, 26.0),
];

pub static LINES: &[Line] = &[
    line(
        "waterway",
        &["river", "canal"],
        Ink::Water,
        9,
        &[(9.0, 0.6), (14.0, 2.0), (18.0, 8.0)],
    ),
    line(
        "waterway",
        &["stream", "drain", "ditch"],
        Ink::Water,
        14,
        &[(14.0, 0.6), (18.0, 2.5)],
    ),
    line(
        "transportation",
        &["ferry"],
        Ink::Ferry,
        9,
        &[(9.0, 0.7), (16.0, 1.2)],
    )
    .dash([4.0, 4.0]),
    line(
        "aeroway",
        &["runway"],
        Ink::Runway,
        11,
        &[(11.0, 1.5), (14.0, 8.0), (17.0, 50.0)],
    ),
    line(
        "aeroway",
        &["taxiway"],
        Ink::Runway,
        13,
        &[(13.0, 0.8), (17.0, 12.0)],
    ),
    line(
        "transportation",
        &["path", "track"],
        Ink::Path,
        16,
        &[(16.0, 0.8), (19.0, 2.5)],
    ),
    line(
        "transportation",
        &["rail"],
        Ink::Rail,
        11,
        &[(11.0, 0.6), (15.0, 1.0), (19.0, 2.0)],
    ),
    line(
        "transportation",
        &["service"],
        Ink::Street,
        16,
        &[(16.0, 1.8), (18.0, 6.0), (20.0, 14.0)],
    )
    .edge(Ink::StreetEdge),
    line("transportation", &["pedestrian"], Ink::Street, 15, STREET).edge(Ink::StreetEdge),
    line("transportation", &["minor"], Ink::Street, 13, STREET).edge(Ink::StreetEdge),
    line(
        "transportation",
        &["tertiary"],
        Ink::Street,
        12,
        &[
            (12.0, 0.8),
            (14.0, 2.4),
            (16.0, 6.5),
            (18.0, 15.0),
            (20.0, 30.0),
        ],
    )
    .edge(Ink::StreetEdge),
    line(
        "transportation",
        &["secondary"],
        Ink::Street,
        10,
        &[
            (10.0, 0.7),
            (13.0, 2.2),
            (15.0, 5.0),
            (17.0, 11.0),
            (20.0, 32.0),
        ],
    )
    .edge(Ink::StreetEdge),
    line(
        "transportation",
        &["primary"],
        Ink::Street,
        9,
        &[
            (9.0, 0.8),
            (11.0, 1.6),
            (13.0, 3.0),
            (15.0, 6.0),
            (17.0, 13.0),
            (20.0, 36.0),
        ],
    )
    .edge(Ink::StreetEdge),
    line(
        "transportation",
        &["trunk"],
        Ink::Trunk,
        7,
        &[
            (7.0, 0.6),
            (9.0, 1.2),
            (12.0, 2.6),
            (14.0, 4.5),
            (16.0, 9.0),
            (20.0, 38.0),
        ],
    )
    .edge(Ink::TrunkEdge),
    line(
        "transportation",
        &["motorway"],
        Ink::Motorway,
        6,
        &[
            (6.0, 0.7),
            (8.0, 1.4),
            (11.0, 2.4),
            (14.0, 5.0),
            (16.0, 10.0),
            (20.0, 40.0),
        ],
    )
    .edge(Ink::MotorwayEdge),
    line(
        "boundary",
        &["state"],
        Ink::State,
        5,
        &[(5.0, 0.7), (12.0, 1.2)],
    ),
    line(
        "boundary",
        &["disputed"],
        Ink::Country,
        0,
        &[(2.0, 0.6), (10.0, 1.6)],
    )
    .dash([4.0, 3.0]),
    line(
        "boundary",
        &["country"],
        Ink::Country,
        0,
        &[(2.0, 0.6), (10.0, 1.6)],
    ),
];

pub fn line_of(layer: &str, classes: [&str; 2]) -> Option<usize> {
    LINES
        .iter()
        .rposition(|l| fits((l.layer, l.classes), layer, classes))
}

/// How much narrower the ways onto a motorway are
pub const RAMP: f32 = 0.6;

// -- Buildings --------------------------------------------------------------------

pub const HOUSES_FROM: u8 = 15;
/// How much of their color they have. The rest is that of the ground.
pub const HOUSES: Steps = &[(15.0, 0.6), (16.0, 1.0)];
pub const HOUSE_EDGES_FROM: u8 = 16;
/// How dark the shadow next to them is, on a light and on a dark map
pub const SHADOWS: [f32; 2] = [0.1, 0.27];

// -- Names ------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// At a point
    Flat,
    /// Along a line
    Along,
    /// The number of a road in a box
    Shield,
    /// With an icon in a dot
    Dot(&'static str),
}

/// Names and points. The first ones are the most important.
pub struct Name {
    layer: &'static str,
    classes: &'static [&'static str],
    pub shape: Shape,
    /// What it is, for points
    pub what: &'static str,
    pub from: u8,
    pub until: u8,
    /// The rank says how unimportant something is among others of its kind. This is the most that is shown.
    pub rank: Steps,
    /// In px
    pub size: Steps,
    /// Classes of the text
    pub class: &'static str,
    pub ink: Ink,
}

const ALL: Steps = &[(0.0, f32::MAX)];

const fn name(
    layer: &'static str,
    classes: &'static [&'static str],
    (from, until): (u8, u8),
    size: Steps,
    ink: Ink,
) -> Name {
    Name {
        layer,
        classes,
        shape: Shape::Flat,
        what: "",
        from,
        until,
        rank: ALL,
        size,
        class: "font-medium",
        ink,
    }
}

impl Name {
    const fn rank(mut self, rank: Steps) -> Self {
        self.rank = rank;
        self
    }

    const fn class(mut self, class: &'static str) -> Self {
        self.class = class;
        self
    }

    const fn shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    const fn along(self) -> Self {
        self.shape(Shape::Along)
    }

    pub fn layer(&self) -> Option<Layer> {
        match (self.shape, self.ink) {
            (Shape::Dot(_), _) => None,
            (Shape::Shield, _) => Some(Layer::RoadNumbers),
            (_, Ink::WaterText) => Some(Layer::WaterNames),
            (_, Ink::GreenText) => Some(Layer::ParkNames),
            (_, Ink::StreetText) => Some(Layer::StreetNames),
            _ => Some(Layer::PlaceNames),
        }
    }

    pub fn icon(&self) -> Option<&'static str> {
        match self.shape {
            Shape::Dot(icon) => Some(icon),
            _ => None,
        }
    }
}

/// How large what is written next to points is
const SMALL: Steps = &[(0.0, 11.0)];

/// A point that is there with *Few*
const fn point(
    layer: &'static str,
    classes: &'static [&'static str],
    icon: &'static str,
    what: &'static str,
    from: u8,
) -> Name {
    let mut name = name(layer, classes, (from, u8::MAX), SMALL, Ink::FaintText);
    name.shape = Shape::Dot(icon);
    name.what = what;
    name.rank = &[
        (13.0, 3.0),
        (14.0, 6.0),
        (15.0, 12.0),
        (16.0, 30.0),
        (17.0, 1000.0),
    ];
    name
}

/// One that is only there with *All*
const fn other(classes: &'static [&'static str], icon: &'static str, what: &'static str) -> Name {
    let mut name = point("poi", classes, icon, what, 15);
    name.rank = &[
        (15.0, 4.0),
        (16.0, 12.0),
        (17.0, 40.0),
        (18.0, 150.0),
        (19.0, 1000.0),
    ];
    name
}

const STREET_NAME: Steps = &[(14.0, 10.0), (17.0, 12.0), (19.0, 13.0)];
const STREETS: &str = "transportation_name";
const FAR: u8 = u8::MAX;

pub static NAMES: &[Name] = &[
    name(
        "place",
        &["country"],
        (2, 7),
        &[(2.0, 11.0), (6.0, 15.0)],
        Ink::Text,
    )
    .rank(&[(2.0, 2.0), (3.0, 3.0), (4.0, 5.0), (5.0, 8.0), (6.0, 99.0)])
    .class("font-semibold"),
    name(
        "place",
        &["city"],
        (4, 13),
        &[(4.0, 11.0), (8.0, 14.0), (12.0, 18.0)],
        Ink::Text,
    )
    .rank(&[
        (4.0, 2.0),
        (5.0, 4.0),
        (6.0, 7.0),
        (7.0, 10.0),
        (8.0, 13.0),
        (10.0, 99.0),
    ]),
    name(
        "water_name",
        &["ocean"],
        (2, 8),
        &[(2.0, 11.0), (5.0, 14.0)],
        Ink::WaterText,
    )
    .class("font-medium italic"),
    name(
        "place",
        &["state", "province"],
        (5, 8),
        SMALL,
        Ink::FaintText,
    )
    .rank(&[(5.0, 4.0), (6.0, 7.0), (7.0, 99.0)]),
    name(
        "place",
        &["town"],
        (9, 15),
        &[(9.0, 11.0), (13.0, 15.0)],
        Ink::Text,
    )
    .rank(&[(9.0, 13.0), (10.0, 17.0), (11.0, 99.0)]),
    point(
        "aerodrome_label",
        &["international"],
        "sf:airplane",
        tr_later!("Airport"),
        10,
    ),
    point(
        "aerodrome_label",
        &["public", "regional", "military", "private", "other"],
        "sf:airplane",
        tr_later!("Airfield"),
        13,
    ),
    name(
        "water_name",
        &["sea", "bay", "strait"],
        (6, FAR),
        &[(6.0, 11.0), (12.0, 13.0)],
        Ink::WaterText,
    )
    .class("font-medium italic"),
    name(
        "place",
        &["village"],
        (11, 16),
        &[(11.0, 10.0), (14.0, 14.0)],
        Ink::Text,
    )
    .rank(&[(11.0, 12.0), (12.0, 18.0), (13.0, 99.0)]),
    name(
        "place",
        &["suburb", "borough"],
        (12, 16),
        &[(12.0, 11.0), (15.0, 13.0)],
        Ink::FaintText,
    )
    .rank(&[(12.0, 20.0), (13.0, 40.0), (14.0, 99.0)])
    .class("font-semibold"),
    name("place", &["island"], (10, FAR), SMALL, Ink::FaintText).rank(&[
        (10.0, 3.0),
        (12.0, 8.0),
        (14.0, 99.0),
    ]),
    name(
        "water_name",
        &["lake", "river", "reservoir", "pond"],
        (11, FAR),
        SMALL,
        Ink::WaterText,
    )
    .class("font-medium italic"),
    name(
        STREETS,
        &["motorway", "trunk"],
        (9, FAR),
        &[(0.0, 10.0)],
        Ink::Text,
    )
    .shape(Shape::Shield)
    .class("font-semibold"),
    point(
        "poi",
        &["station", "halt", "subway"],
        "sf:tram.fill",
        // Translators: A railway or bus station on the map
        tr_later!("Station"),
        13,
    ),
    point(
        "poi",
        &["bus_station"],
        "sf:bus.fill",
        tr_later!("Bus station"),
        14,
    ),
    point(
        "poi",
        &["ferry_terminal"],
        "sf:ferry.fill",
        tr_later!("Ferry"),
        14,
    ),
    point(
        "poi",
        &["hospital"],
        "sf:cross.fill",
        tr_later!("Hospital"),
        13,
    ),
    point(
        "poi",
        &["museum"],
        "sf:building.columns.fill",
        tr_later!("Museum"),
        14,
    ),
    point("poi", &["castle"], "sf:crown.fill", tr_later!("Castle"), 14),
    point(
        "poi",
        &["monument", "memorial"],
        "sf:building.columns.fill",
        tr_later!("Monument"),
        15,
    ),
    point(
        "poi",
        &["attraction", "theme_park", "zoo", "aquarium"],
        "sf:camera.fill",
        // Translators: A sight for tourists, on a map
        tr_later!("Attraction"),
        14,
    ),
    point(
        "poi",
        &["viewpoint"],
        "sf:binoculars.fill",
        // Translators: A place on the map with a nice view
        tr_later!("Viewpoint"),
        15,
    ),
    point(
        "poi",
        &["stadium"],
        "sf:sportscourt.fill",
        tr_later!("Stadium"),
        14,
    ),
    point(
        "poi",
        &["theatre"],
        "sf:theatermasks.fill",
        tr_later!("Theater"),
        15,
    ),
    point(
        "mountain_peak",
        &["peak", "volcano"],
        "sf:mountain.2.fill",
        tr_later!("Mountain"),
        12,
    )
    .rank(&[(12.0, 1.0), (13.0, 2.0), (14.0, 5.0), (15.0, 99.0)]),
    name(
        "poi",
        &["park"],
        (14, FAR),
        &[(14.0, 11.0), (17.0, 13.0)],
        Ink::GreenText,
    )
    .rank(&[(14.0, 4.0), (15.0, 8.0), (16.0, 20.0), (17.0, 1000.0)]),
    name("park", &["national_park"], (8, 12), SMALL, Ink::GreenText).rank(&[
        (8.0, 1.0),
        (10.0, 3.0),
        (11.0, 99.0),
    ]),
    name(
        STREETS,
        &["trunk", "primary"],
        (13, FAR),
        STREET_NAME,
        Ink::StreetText,
    )
    .along(),
    name(
        "place",
        &["quarter", "neighbourhood"],
        (15, 17),
        SMALL,
        Ink::FaintText,
    )
    .rank(&[(15.0, 45.0), (16.0, 99.0)]),
    name(
        STREETS,
        &["secondary", "tertiary"],
        (14, FAR),
        STREET_NAME,
        Ink::StreetText,
    )
    .along(),
    name(
        "waterway",
        &["river", "canal"],
        (13, FAR),
        SMALL,
        Ink::WaterText,
    )
    .along()
    .class("font-medium italic"),
    name(
        STREETS,
        &["minor", "pedestrian"],
        (16, FAR),
        STREET_NAME,
        Ink::StreetText,
    )
    .along(),
    other(&["bus_stop"], "sf:bus.fill", tr_later!("Bus stop")),
    other(&["tram_stop"], "sf:tram.fill", tr_later!("Tram stop")),
    other(
        &["library"],
        "sf:books.vertical.fill",
        tr_later!("map", "Library"),
    ),
    other(
        &["town_hall", "courthouse"],
        "sf:building.columns.fill",
        tr_later!("Government building"),
    ),
    other(
        &["place_of_worship"],
        "sf:building.2.fill",
        tr_later!("Place of worship"),
    ),
    other(
        &["college", "school"],
        "sf:graduationcap.fill",
        tr_later!("School"),
    ),
    other(&["police"], "sf:shield.fill", tr_later!("Police")),
    other(
        &["fire_station"],
        "sf:flame.fill",
        tr_later!("Fire station"),
    ),
    other(&["pharmacy"], "sf:pills.fill", tr_later!("Pharmacy")),
    other(
        &["clinic", "doctors", "dentist"],
        "sf:stethoscope",
        tr_later!("Doctor"),
    ),
    other(&["cinema"], "sf:film.fill", tr_later!("Movie theater")),
    other(
        &["gallery", "arts_centre"],
        "sf:photo.artframe",
        tr_later!("Art gallery"),
    ),
    other(&["lodging"], "sf:bed.double.fill", tr_later!("Hotel")),
    other(
        &["restaurant", "fast_food"],
        "sf:fork.knife",
        tr_later!("Restaurant"),
    ),
    other(&["cafe"], "sf:cup.and.saucer.fill", tr_later!("Café")),
    // Translators: A place where people drink, on a map
    other(&["bar", "beer"], "sf:wineglass.fill", tr_later!("Bar")),
    other(&["grocery"], "sf:cart.fill", tr_later!("Groceries")),
    other(
        &["shop", "clothing_store", "bakery", "alcohol_shop"],
        "sf:bag.fill",
        // Translators: A kind of place on the map
        tr_later!("Shop"),
    ),
    other(
        &["post_office"],
        "sf:envelope.fill",
        tr_later!("Post office"),
    ),
    // Translators: A bank for money, on a map
    other(&["bank"], "sf:banknote.fill", tr_later!("Bank")),
    other(&["fuel"], "sf:fuelpump.fill", tr_later!("Gas station")),
    // Translators: A kind of place on the map: where cars can park
    other(&["parking"], "sf:parkingsign", tr_later!("Parking")),
    other(&["sports_centre"], "sf:dumbbell.fill", tr_later!("Sports")),
    other(
        &["swimming_pool", "swimming_area"],
        "sf:figure.pool.swim",
        // Translators: A swimming pool on the map
        tr_later!("Swimming"),
    ),
    other(&["playground"], "sf:figure.play", tr_later!("Playground")),
    name(
        STREETS,
        &["service", "path", "track"],
        (17, FAR),
        SMALL,
        Ink::StreetText,
    )
    .along(),
];

/// The first one of these that is only there with *All*
const OTHERS: &str = tr_later!("Bus stop");

/// All rows for something, as roads can have a name and a number
pub fn names_of<'a>(layer: &'a str, classes: [&'a str; 2]) -> impl Iterator<Item = usize> + 'a {
    let rows = NAMES.iter().enumerate();
    let own = rows.filter(move |(_, n)| fits((n.layer, n.classes), layer, classes));
    // Something with a subclass that has its own row is that, and not one of the others.
    let is_special = |n: &Name| !classes[1].is_empty() && n.classes.contains(&classes[1]);
    let special = NAMES
        .iter()
        .position(|n| layer == "poi" && n.layer == layer && is_special(n));
    own.map(|(i, _)| i)
        .filter(move |i| special.is_none_or(|s| s == *i))
}

/// Which points there are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Points {
    None,
    #[default]
    Few,
    All,
}

impl Points {
    pub fn by_name(name: &str) -> Self {
        match name {
            "none" => Self::None,
            "all" => Self::All,
            _ => Self::Few,
        }
    }

    pub fn has(self, row: usize) -> bool {
        let first = NAMES.iter().position(|n| n.what == OTHERS);
        match self {
            Self::None => NAMES[row].icon().is_none(),
            Self::Few => NAMES[row].icon().is_none() || first.is_none_or(|first| row < first),
            Self::All => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        let steps: Steps = &[(10.0, 1.0), (12.0, 3.0)];
        assert_eq!(
            [9.0, 10.0, 11.0, 12.0, 20.0].map(|l| at(steps, l)),
            [1.0, 1.0, 2.0, 3.0, 3.0]
        );
        assert_eq!(at(&[], 3.0), 0.0);
        let all = LINES.iter().map(|l| l.width);
        let all = all.chain(NAMES.iter().flat_map(|n| [n.rank, n.size]));
        for steps in all {
            assert!(steps.is_sorted_by(|a, b| a.0 < b.0), "{steps:?}");
        }
    }

    #[test]
    fn every_color_is_at_its_place() {
        for (i, (ink, _)) in COLORS.iter().enumerate() {
            assert_eq!(*ink as usize, i, "{ink:?}");
        }
        let light = Theme::default();
        assert_eq!(light.hex(Ink::Street), "#ffffff");
        // One can read names on the ground, whatever the theme.
        for (is_dark, is_quiet) in [(false, false), (true, false), (false, true), (true, true)] {
            let theme = Theme::new(is_dark, is_quiet);
            let light = |ink| theme.color(ink).map(i32::from).iter().sum::<i32>() / 3;
            for ink in [Ink::Text, Ink::FaintText, Ink::StreetText, Ink::WaterText] {
                assert!(
                    (light(ink) - light(Ink::Ground)).abs() > 80,
                    "{theme:?} {ink:?}"
                );
            }
        }
    }

    #[test]
    fn colors_of_an_app() {
        for (i, (paint, _)) in PAINTS.iter().enumerate() {
            assert_eq!(*paint as usize, i);
        }
        for (i, (layer, _)) in LAYERS.iter().enumerate() {
            assert_eq!(*layer as usize, i);
        }
        let plain = Theme::default();
        let red = [0xff, 0, 0];
        let theme = plain.painted([("streets", red), ("nothing", [0; 3])].into_iter());
        assert_eq!(theme.color(Ink::Street), red);
        let [r, g, b] = theme.color(Ink::StreetEdge);
        assert!(r < 0xff && r > 0xc0 && (g, b) == (0, 0), "a bit darker");
        assert_eq!(theme.color(Ink::Water), plain.color(Ink::Water));

        let theme = plain.without("roads water-names oops".split(' '));
        let line = |class| line_of("transportation", [class, ""]).map(|i| LINES[i].layer());
        assert!(theme.hides(line("primary").unwrap()));
        assert!(!theme.hides(line("rail").unwrap()));
        let name = |layer, class| names_of(layer, [class, ""]).next().unwrap();
        assert!(theme.hides(NAMES[name("water_name", "sea")].layer()));
        assert!(!theme.hides(NAMES[name("place", "city")].layer()));
        assert!(!theme.hides(NAMES[name("poi", "museum")].layer()));
    }

    #[test]
    fn which_row() {
        let ink = |layer, class, subclass| area_of(layer, [class, subclass]).map(|i| AREAS[i].ink);
        assert_eq!(ink("landcover", "grass", "meadow"), Some(Ink::Grass));
        assert_eq!(ink("landcover", "grass", "park"), Some(Ink::Park));
        assert_eq!(ink("landcover", "farmland", ""), None);
        assert_eq!(
            line_of("transportation", ["motorway_construction", ""]),
            None
        );
        let what = |class, subclass| {
            let rows = names_of("poi", [class, subclass]);
            rows.map(|i| NAMES[i].what).collect::<Vec<_>>()
        };
        assert_eq!(what("railway", "station"), ["Station"]);
        assert_eq!(what("hospital", "clinic"), ["Doctor"]);
        assert_eq!(what("shop", "books"), ["Shop"]);
        assert!(what("art_gallery", "artwork").is_empty());
        assert_eq!(names_of("transportation_name", ["trunk", ""]).count(), 2);
    }

    #[test]
    fn few_and_all() {
        let row = |what| NAMES.iter().position(|n| n.what == what).unwrap();
        assert!(Points::Few.has(row("Museum")) && !Points::Few.has(row("Bar")));
        assert!(Points::All.has(row("Bar")) && !Points::None.has(row("Museum")));
        assert!(Points::None.has(0), "names of places aren't points");
        assert!(Points::Few.has(NAMES.len() - 1));
    }
}
