//! One of the things that choose a color, as a view of its own in an app: `color-slider`, `color-wheel`,
//! `color-spectrum`, `color-crayons` and `color-swatches`.

use byo::Prop;
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::color::Color;
use crate::cx::{Answer, Cx, Frame, Item, Pictures, Step, Told};
use crate::link::Link;
use crate::palettes::Palette;
use crate::pieces::{self, Drag, Drawn, Look, Surface};
use crate::tone::{Channel, Tone};

/// The types, and what they do
pub const TYPES: [&str; 5] = [
    "color-slider",
    "color-wheel",
    "color-spectrum",
    "color-crayons",
    "color-swatches",
];

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Surface(Surface),
    Crayons,
    /// Those of the app, or else those of a palette
    Swatches {
        own: Option<Vec<Color>>,
        palette: String,
        columns: usize,
    },
}

pub struct Piece {
    link: Link,
    tone: Tone,
    kind: Kind,
    props: Vec<Prop>,
    drag: Drag,
    has_chosen: bool,
    pictures: Pictures,
    frame: Frame,
}

impl Kind {
    fn new(kind: &str, props: &[Prop]) -> Self {
        match kind {
            "color-slider" => {
                let channel = get(props, "channel").and_then(Channel::from_name);
                Self::Surface(Surface::Slider {
                    channel: channel.unwrap_or(Channel::Hue),
                    is_vertical: get(props, "orientation") == Some("vertical"),
                })
            }
            "color-wheel" => Self::Surface(Surface::Wheel),
            "color-spectrum" => Self::Surface(Surface::Spectrum),
            "color-crayons" => Self::Crayons,
            _ => {
                let own = get(props, "colors").map(|all| {
                    let all = all.split([',', ' ', '\n']);
                    all.filter_map(Color::parse).collect()
                });
                Self::Swatches {
                    own,
                    palette: get(props, "palette").unwrap_or("basic").to_owned(),
                    columns: number(props, "columns").map_or(1, |n| n.max(1.0) as usize),
                }
            }
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Surface(Surface::Slider { channel, .. }) => channel.label(),
            Self::Surface(Surface::Wheel) => tr!("Hue and saturation"),
            Self::Surface(Surface::Spectrum) => tr!("Spectrum"),
            Self::Crayons => tr!("Crayons"),
            Self::Swatches { .. } => tr!("Colors"),
        }
    }
}

impl Piece {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            link: Link::new(number, object),
            tone: Color::BLACK.into(),
            kind: Kind::Crayons,
            props: Vec::new(),
            drag: Drag::default(),
            has_chosen: false,
            pictures: Pictures::default(),
            frame: Frame::new("view", format!("p{number}-piece")),
        }
    }

    fn colors(&self, cx: &Cx) -> Vec<Color> {
        match &self.kind {
            Kind::Swatches { own: Some(own), .. } => own.clone(),
            Kind::Swatches { palette, .. } => Palette::find(palette, &cx.saved)
                .map_or_else(Vec::new, |palette| palette.colors(&cx.saved)),
            _ => Vec::new(),
        }
    }

    fn draw(&mut self, cx: &Cx) -> Drawn {
        self.pictures.begin();
        let colors = self.colors(cx);
        let number = self.link.number;
        let look = Look {
            id: format!("p{number}-piece"),
            label: get(&self.props, "label").unwrap_or(self.kind.label()),
            class: get(&self.props, "class").unwrap_or_default(),
            is_disabled: has(&self.props, "disabled"),
        };
        let (pictures, out, tone) = (&mut self.pictures, &cx.out, &self.tone);
        match &self.kind {
            Kind::Surface(Surface::Slider {
                channel,
                is_vertical,
            }) => pieces::slider(pictures, out, tone, *channel, *is_vertical, &look),
            Kind::Surface(Surface::Wheel) => pieces::wheel(pictures, out, tone, &look),
            Kind::Surface(Surface::Spectrum) => pieces::spectrum(pictures, out, tone, &look),
            Kind::Crayons => pieces::crayons(pictures, out, &cx.saved, tone, &look),
            Kind::Swatches { .. } => {
                let id = format!("p{number}-swatch");
                let size = "w-5 h-5";
                let all = pieces::swatches(&id, &colors, tone, size, look.is_disabled);
                (pieces::swatches_root(&look), all)
            }
        }
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.pictures.end(&cx.out);
    }

    /// What an event makes of the color
    fn choose(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        cx: &mut Cx,
    ) -> Option<(Answer, Told, Tone)> {
        let changed = |tone| Some((Answer::Yes, Told::Change, tone));
        match (&self.kind, part, kind) {
            (Kind::Surface(surface), "piece", _) => {
                self.drag.event(*surface, kind, &self.tone, props)
            }
            (Kind::Crayons, "piece", _) => {
                changed(pieces::take_crayon(kind, props, &self.tone, cx)?)
            }
            (Kind::Swatches { columns, .. }, "piece", "keydown") => {
                let colors = self.colors(cx);
                let color = pieces::step_swatch(&colors, &self.tone, *columns, props)?;
                changed(self.tone.with(color))
            }
            (Kind::Swatches { .. }, _, "pointerdown") => {
                let i: usize = part.strip_prefix("swatch-")?.parse().ok()?;
                let is_left = number(props, "button").unwrap_or(0.0) == 0.0;
                let color = self.colors(cx).get(i).copied().filter(|_| is_left)?;
                changed(self.tone.with(color))
            }
            _ => None,
        }
    }
}

impl Item for Piece {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.kind = Kind::new(get(props, "kind").unwrap_or_default(), props);
        self.props = props.to_vec();
        if let Some(tone) = self.link.props(props, &self.tone, cx) {
            self.tone = tone;
            self.has_chosen = false;
        }
        let (props, parts) = self.draw(cx);
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.pictures.end(&cx.out);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        if has(&self.props, "disabled") {
            return Answer::No;
        }
        let Some((answer, told, tone)) = self.choose(kind, part, props, cx) else {
            return Answer::No;
        };
        self.tone = tone;
        if told == Told::Change {
            cx.saved.note(tone.color, self.has_chosen);
            self.has_chosen = true;
            cx.save_colors();
        }
        self.redraw(cx);
        self.link.tell(told, tone, cx);
        answer
    }

    fn message(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) {
        if kind == "focus" {
            let id = format!("p{}-piece", self.link.number);
            cx.page(|page| page.focus(&id, get(props, "seat").unwrap_or_default()));
        }
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if let Some(tone) = self.link.follow(step, cx) {
            self.tone = tone;
            self.redraw(cx);
        }
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        if matches!(self.kind, Kind::Crayons | Kind::Swatches { .. }) {
            self.redraw(cx);
        }
    }

    fn group(&self) -> Option<&str> {
        Some(&self.link.group)
    }

    fn end(&mut self, cx: &mut Cx) {
        self.pictures.clear(&cx.out);
    }
}
