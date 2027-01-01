//! What there is to draw with, and how each tool is set up. All windows share this.

use crate::brush::Brush;
use crate::letters::{Font, Letters};
use crate::pixels::{BLACK, Color, Image, WHITE};
use crate::shapes::{Fill, Kind};
use byo_kit::tr_later;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Lasso,
    Select,
    Eraser,
    Bucket,
    Picker,
    Magnifier,
    Pencil,
    Brush,
    Airbrush,
    Text,
    Line,
    Curve,
    Rectangle,
    Polygon,
    Ellipse,
    Rounded,
}

/// A tool: its name, icon and label
pub type About = (Tool, &'static str, &'static str, &'static str);

/// In the order of the toolbox, two next to each other
pub const TOOLS: [About; 16] = [
    (
        Tool::Lasso,
        "lasso",
        "sf:lasso fd:tool-lasso fd:edit-select-lasso",
        tr_later!("Freeform Selection"),
    ),
    (
        Tool::Select,
        "select",
        "sf:rectangle.dashed fd:tool-rect-selection fd:edit-select",
        tr_later!("Rectangular Selection"),
    ),
    (
        Tool::Eraser,
        "eraser",
        "sf:eraser fd:draw-eraser fd:edit-clear",
        tr_later!("Eraser"),
    ),
    (
        Tool::Bucket,
        "fill",
        "sf:drop.fill fd:fill-color fd:color-fill",
        // Translators: The verb: a tool that fills an area with a color
        tr_later!("Fill"),
    ),
    (
        Tool::Picker,
        "picker",
        "sf:eyedropper fd:color-picker",
        tr_later!("Pick Color"),
    ),
    (
        Tool::Magnifier,
        "magnifier",
        "sf:plus.magnifyingglass fd:zoom-in",
        tr_later!("Magnifier"),
    ),
    (
        Tool::Pencil,
        "pencil",
        "sf:pencil fd:draw-freehand fd:document-edit",
        tr_later!("Pencil"),
    ),
    (
        Tool::Brush,
        "brush",
        "sf:paintbrush.pointed sf:paintbrush fd:draw-brush",
        tr_later!("Brush"),
    ),
    (
        Tool::Airbrush,
        "airbrush",
        "sf:aqi.medium fd:draw-airbrush fd:tool-airbrush",
        tr_later!("Airbrush"),
    ),
    (
        Tool::Text,
        "text",
        "sf:textformat fd:draw-text fd:insert-text",
        tr_later!("Text"),
    ),
    (
        Tool::Line,
        "line",
        "sf:line.diagonal fd:draw-line",
        tr_later!("Line"),
    ),
    (
        Tool::Curve,
        "curve",
        "sf:scribble fd:draw-bezier-curves",
        tr_later!("Curve"),
    ),
    (
        Tool::Rectangle,
        "rectangle",
        "sf:rectangle fd:draw-rectangle",
        tr_later!("Rectangle"),
    ),
    (
        Tool::Polygon,
        "polygon",
        "sf:hexagon fd:draw-polygon",
        tr_later!("Polygon"),
    ),
    (
        Tool::Ellipse,
        "ellipse",
        "sf:oval sf:circle fd:draw-ellipse",
        tr_later!("Ellipse"),
    ),
    (
        Tool::Rounded,
        "rounded",
        "sf:app fd:draw-rectangle",
        tr_later!("Rounded Rectangle"),
    ),
];

impl Tool {
    pub fn by_name(name: &str) -> Option<Self> {
        let found = TOOLS.iter().find(|(_, n, ..)| *n == name);
        found.map(|(tool, ..)| *tool)
    }

    pub fn is_selecting(self) -> bool {
        matches!(self, Self::Lasso | Self::Select)
    }

    pub fn shape(self) -> Option<Kind> {
        Some(match self {
            Self::Line => Kind::Line,
            Self::Curve => Kind::Curve,
            Self::Rectangle => Kind::Rectangle,
            Self::Polygon => Kind::Polygon,
            Self::Ellipse => Kind::Ellipse,
            Self::Rounded => Kind::Rounded,
            _ => return None,
        })
    }

    pub fn cursor(self) -> &'static str {
        match self {
            Self::Magnifier => "zoom-in",
            Self::Text => "text",
            _ => "crosshair",
        }
    }

    /// Which sizes it can have, if any
    pub fn sizes(self) -> &'static [i32] {
        match self {
            Self::Eraser => &[4, 8, 16, 32],
            Self::Pencil => &[1, 2, 3, 4],
            Self::Brush => &[3, 5, 8, 12, 20, 40],
            Self::Airbrush => &[10, 20, 36, 64],
            _ if self.shape().is_some() => &[1, 2, 3, 5, 8],
            _ => &[],
        }
    }
}

/// How different colors can be that are filled as one
// Translators: Only areas of exactly the same color are filled
pub const TOLERANCES: [(u8, &str); 2] = [
    (0, tr_later!("Exact")),
    (40, tr_later!("colors", "Similar")),
];

/// 28 colors as they are on the oldest color screens, dark ones above their light ones
pub const PALETTE: [Color; 28] = [
    [0, 0, 0, 255],
    [128, 128, 128, 255],
    [128, 0, 0, 255],
    [128, 128, 0, 255],
    [0, 128, 0, 255],
    [0, 128, 128, 255],
    [0, 0, 128, 255],
    [128, 0, 128, 255],
    [122, 92, 52, 255],
    [18, 70, 58, 255],
    [30, 110, 180, 255],
    [70, 60, 140, 255],
    [150, 40, 80, 255],
    [140, 70, 20, 255],
    [255, 255, 255, 255],
    [192, 192, 192, 255],
    [255, 0, 0, 255],
    [255, 255, 0, 255],
    [0, 255, 0, 255],
    [0, 255, 255, 255],
    [0, 0, 255, 255],
    [255, 0, 255, 255],
    [250, 235, 170, 255],
    [120, 220, 160, 255],
    [150, 210, 250, 255],
    [170, 160, 245, 255],
    [255, 140, 170, 255],
    [255, 160, 70, 255],
];

pub struct Tools {
    pub tool: Tool,
    /// The one to go back to once a color was taken
    pub previous: Tool,
    /// The one for the left button, and that for the right one, which is also what is behind everything
    pub colors: [Color; 2],
    pub brush: Brush,
    pub fill: Fill,
    pub tolerance: u8,
    /// The second color isn't part of what is selected.
    pub leaves_out: bool,
    pub font: Font,
    pub is_smooth: bool,
    sizes: [i32; TOOLS.len()],
    /// Once they were needed
    letters: Option<Option<Letters>>,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: Tool::Pencil,
            previous: Tool::Pencil,
            colors: [BLACK, WHITE],
            brush: Brush::default(),
            fill: Fill::default(),
            tolerance: 0,
            leaves_out: false,
            font: Font::default(),
            is_smooth: true,
            sizes: TOOLS.map(|(tool, ..)| match tool {
                Tool::Eraser | Tool::Brush => tool.sizes()[1],
                _ => tool.sizes().first().copied().unwrap_or(1),
            }),
            letters: None,
        }
    }
}

impl Tools {
    fn place(&self) -> usize {
        let place = TOOLS.iter().position(|(tool, ..)| *tool == self.tool);
        place.unwrap_or(0)
    }

    /// How large the current tool is
    pub fn size(&self) -> i32 {
        self.sizes[self.place()]
    }

    /// All shapes have the same.
    pub fn set_size(&mut self, size: i32) {
        let is_shape = self.tool.shape().is_some();
        for ((tool, ..), old) in TOOLS.iter().zip(&mut self.sizes) {
            if *tool == self.tool || (is_shape && tool.shape().is_some()) {
                *old = size.clamp(1, 100);
            }
        }
    }

    /// The next one that there is
    pub fn step_size(&mut self, is_larger: bool) -> bool {
        let (sizes, size) = (self.tool.sizes(), self.size());
        let next = match is_larger {
            true => sizes.iter().find(|s| **s > size),
            false => sizes.iter().rev().find(|s| **s < size),
        };
        if let Some(next) = next {
            self.set_size(*next);
        }
        next.is_some()
    }

    pub fn choose(&mut self, tool: Tool) {
        if tool == Tool::Picker && self.tool != Tool::Picker {
            self.previous = self.tool;
        }
        self.tool = tool;
    }

    /// `None` if there are no fonts at all.
    pub fn write(&mut self, text: &str, size: (u32, u32)) -> Option<Image> {
        let letters = self.letters.get_or_insert_with(Letters::new).as_mut()?;
        Some(letters.draw(text, &self.font, size, self.colors[0], self.is_smooth))
    }
}

/// `#rrggbb`
pub fn hex([r, g, b, _]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn from_hex(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.is_ascii() {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?, 255])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let mut tools = Tools::default();
        assert_eq!(tools.size(), 1);
        tools.choose(Tool::Line);
        assert!(tools.step_size(true) && tools.step_size(true));
        // It is that of all shapes, but of nothing else.
        tools.choose(Tool::Ellipse);
        assert_eq!(tools.size(), 3);
        tools.choose(Tool::Pencil);
        assert_eq!(tools.size(), 1);
        assert!(!tools.step_size(false));
        tools.choose(Tool::Bucket);
        assert!(!tools.step_size(true));
    }

    #[test]
    fn names() {
        for (tool, name, icon, _) in TOOLS {
            assert_eq!(Tool::by_name(name), Some(tool));
            assert!(icon.contains("sf:") && icon.contains("fd:"));
        }
        let mut tools = Tools::default();
        tools.choose(Tool::Picker);
        tools.choose(Tool::Picker);
        assert_eq!(tools.previous, Tool::Pencil);
    }

    #[test]
    fn colors() {
        assert_eq!(hex([1, 171, 255, 255]), "#01abff");
        assert_eq!(from_hex("#01abff"), Some([1, 171, 255, 255]));
        assert_eq!(from_hex("#01abff80"), Some([1, 171, 255, 255]));
        assert_eq!(from_hex("red"), None);
        assert_eq!(from_hex("#ä1234"), None);
    }
}
