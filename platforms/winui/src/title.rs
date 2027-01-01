//! The title bar, with the icon and the name of a window. Windows only draws the buttons, so what is behind the window goes up to its edge.

use byo_compositor::engine::Picture;
use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use crate::signs;
use crate::xaml::{OrSay, Xaml, edges};

/// The usual height, which the buttons of Windows have, too
pub const HEIGHT: f32 = 32.0;
const ICON: f64 = 16.0;
/// Also above, below and after the icon
const PADDING: f64 = 16.0;
/// Of windows that don’t have the focus
const FAINT: f64 = 0.55;

pub struct Title {
    pub row: StackPanel,
    text: TextBlock,
    icon: ImageIcon,
}

/// The picture in an `.ico` that is at least that large, or else the largest one. Ours are all PNG.
fn picture_in(ico: &[u8], side: u32) -> Option<Picture> {
    let number = |at: usize, count: usize| {
        let bytes = ico.get(at..at + count)?;
        Some(bytes.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b)))
    };
    let all = (0..number(4, 2)?).filter_map(|i| {
        let at = 6 + 16 * i;
        // 0 is 256.
        let width = match number(at, 1)? {
            0 => 256,
            width => width as u32,
        };
        let (length, start) = (number(at + 8, 4)?, number(at + 12, 4)?);
        Some((width, ico.get(start..start.checked_add(length)?)?))
    });
    let (_, data) = all.min_by_key(|(width, _)| match *width >= side {
        true => (0, *width),
        false => (1, u32::MAX - width),
    })?;
    let image = image::load_from_memory_with_format(data, image::ImageFormat::Png).ok()?;
    let image = image.into_rgba8();
    let (width, height) = image.dimensions();
    Some(Picture {
        width,
        height,
        pixels: image.into_raw().into(),
    })
}

impl Title {
    pub fn new() -> Result<Self> {
        let row = StackPanel::new()?;
        row.SetOrientation(Orientation::Horizontal)?;
        row.SetSpacing(PADDING)?;
        // What is there moves the window.
        row.ui()?.SetIsHitTestVisible(false)?;
        let place = row.framework()?;
        place.SetHeight(f64::from(HEIGHT))?;
        place.SetMargin(edges([PADDING, 0.0, 0.0, 0.0]))?;
        let icon = ImageIcon::new()?;
        icon.ui()?.SetVisibility(Visibility::Collapsed)?;
        let text = TextBlock::new()?;
        text.SetFontSize(12.0)?;
        for part in [icon.framework()?, text.framework()?] {
            part.SetVerticalAlignment(VerticalAlignment::Center)?;
            row.children()?.Append(&part.cast::<UIElement>()?)?;
        }
        let place = icon.framework()?;
        place.SetWidth(ICON)?;
        place.SetHeight(ICON)?;
        Ok(Self { row, text, icon })
    }

    /// Show the icon of the app.
    pub fn set_icon(&self, scale: f32) -> Result<()> {
        let data = byo_host_win32::window::icon_file().and_then(|file| std::fs::read(file).ok());
        let side = (ICON as f32 * scale).ceil() as u32;
        let Some(picture) = data.and_then(|data| picture_in(&data, side)) else {
            return Ok(());
        };
        self.icon.SetSource(&signs::source(&picture)?)?;
        self.icon.ui()?.SetVisibility(Visibility::Visible)
    }

    pub fn set_text(&self, text: &str) -> Result<()> {
        self.text.SetText(text)
    }

    pub fn set_active(&self, is_active: bool) {
        let set = self
            .text
            .ui()
            .and_then(|text| text.SetOpacity(if is_active { 1.0 } else { FAINT }));
        set.or_say("show whether a window has the focus");
    }
}
