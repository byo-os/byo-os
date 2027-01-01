//! What makes calls to XAML shorter. Its classes only have the methods that are new in them, so all others need the interface of the
//! class that has them.

use byo_winui_bindings::*;
use windows_core::{IInspectable, Interface, Ref, Result};
use windows_reference::IReference;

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
    brush(Color::default())
}

/// Hear about a pointer, also if a control has used it already.
pub fn hear_pointer(
    ui: &IUIElement,
    event: &RoutedEvent,
    hear: impl Fn(Ref<IInspectable>, Ref<PointerRoutedEventArgs>) + Send + Sync + 'static,
) -> Result<()> {
    let handler = PointerEventHandler::new(hear);
    let handler: IInspectable = IReference::<PointerEventHandler>::from(handler).cast()?;
    ui.AddHandler(event, &handler, true)
}

pub fn brush(color: Color) -> Result<Brush> {
    SolidColorBrush::CreateInstanceWithColor(color)?.cast()
}

/// `left top right bottom`
pub fn edges([left, top, right, bottom]: [f64; 4]) -> Thickness {
    Thickness {
        left,
        top,
        right,
        bottom,
    }
}

pub fn corners(radius: f64) -> CornerRadius {
    CornerRadius {
        top_left: radius,
        top_right: radius,
        bottom_right: radius,
        bottom_left: radius,
    }
}

/// Say what didn't work, and go on.
pub trait OrSay<T> {
    fn or_say(self, what: &str) -> Option<T>;

    /// Say which part of something didn’t work, as errors of Windows don’t know that, and leave the rest to the caller.
    fn part(self, what: &str) -> Result<T>;
}

impl<T> OrSay<T> for Result<T> {
    fn or_say(self, what: &str) -> Option<T> {
        self.part(what).ok()
    }

    fn part(self, what: &str) -> Result<T> {
        self.inspect_err(|e| eprintln!("can’t {what}: {e}"))
    }
}
