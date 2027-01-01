//! `button-group`: WinUI draws nothing around buttons, so this is only its name below them, in toolbars that have names

use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::Result;

use super::range::words;
use super::{Env, Kind, Words, colors};
use crate::xaml::{Xaml, brush};

const TEXT: f64 = 12.0;
/// How large the texts are that `Words` measures
const USUAL: f32 = 14.0;
/// How much space the name takes below the buttons: one line
pub const CAPTION: f32 = 16.0;

fn caption<'a>(props: Props<'a>) -> Option<&'a str> {
    let label = props.label().trim_end_matches('…');
    Some(label).filter(|label| props.has("caption") && !label.is_empty())
}

/// Whether there is anything to see of it
pub fn has_caption(props: Props) -> bool {
    caption(props).is_some()
}

pub struct Group {
    around: Border,
    name: TextBlock,
}

impl Group {
    pub fn new() -> Result<Self> {
        let around = Border::new()?;
        let name = words()?;
        name.SetFontSize(TEXT)?;
        let place = name.framework()?;
        place.SetHorizontalAlignment(HorizontalAlignment::Center)?;
        place.SetVerticalAlignment(VerticalAlignment::Bottom)?;
        around.SetChild(&name.element()?)?;
        Ok(Self { around, name })
    }
}

impl Kind for Group {
    fn element(&self) -> Result<UIElement> {
        self.around.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(Vec::new())
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        let [ink, _, weak] = colors::ink(env.is_dark);
        let color = if props.has("disabled") { weak } else { ink };
        self.name.SetForeground(&brush(color)?)?;
        self.name.SetText(caption(props).unwrap_or_default())
    }

    /// The buttons say how high it is.
    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let [width, _] = words(caption(props).unwrap_or_default());
        [width * TEXT as f32 / USUAL, CAPTION]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
