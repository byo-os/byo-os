//! What makes calls to XAML shorter. Its classes only have the methods that are new in them, so all others need the interface of the
//! class that has them.

use byo_winui_bindings::*;
use windows_core::{IInspectable, Interface, Result};

pub trait Xaml: Interface {
    fn ui(&self) -> Result<IUIElement> {
        self.cast()
    }

    fn element(&self) -> Result<UIElement> {
        self.cast()
    }

    fn framework(&self) -> Result<IFrameworkElement> {
        self.cast()
    }

    fn control(&self) -> Result<IControl> {
        self.cast()
    }

    fn children(&self) -> Result<UIElementCollection> {
        self.cast::<IPanel>()?.Children()
    }

    fn visual(&self) -> Result<IVisual> {
        self.cast()
    }
}

impl<T: Interface> Xaml for T {}

pub fn text(text: &str) -> Result<IInspectable> {
    PropertyValue::CreateString(text)
}

/// Something that draws nothing, in which others have their own places
pub fn canvas() -> Result<Canvas> {
    let canvas = Canvas::new()?;
    // Otherwise, it would be moved to whole pixels by itself.
    canvas.ui()?.SetUseLayoutRounding(false)?;
    Ok(canvas)
}

/// Pointers only see what has a background.
pub fn nothing() -> Result<Brush> {
    SolidColorBrush::CreateInstanceWithColor(Color::default())?.cast()
}

/// Say what didn't work, and go on.
pub trait OrSay<T> {
    fn or_say(self, what: &str) -> Option<T>;
}

impl<T> OrSay<T> for Result<T> {
    fn or_say(self, what: &str) -> Option<T> {
        self.inspect_err(|e| eprintln!("can’t {what}: {e}")).ok()
    }
}
