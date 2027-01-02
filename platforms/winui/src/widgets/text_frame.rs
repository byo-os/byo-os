//! `text-frame`: a `TextBox` without any text, as what is around that of a field. The text daemon has the text.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Kind, Words, colors};
use crate::xaml::{OrSay, Xaml};

/// One that only shows something, and that nobody can get into
pub fn frame() -> Result<TextBox> {
    let field = TextBox::new()?;
    field.SetIsReadOnly(true)?;
    // A number is where the text of this language would be.
    field.SetTextReadingOrder(TextReadingOrder::UseFlowDirection)?;
    let framework = field.framework()?;
    framework.SetMinWidth(0.0)?;
    framework.SetMinHeight(0.0)?;
    framework.SetVerticalAlignment(VerticalAlignment::Stretch)?;
    framework.SetAllowFocusOnInteraction(false)?;
    let ui = field.ui()?;
    ui.SetIsTabStop(false)?;
    ui.SetIsHitTestVisible(false)?;
    Ok(field)
}

pub struct TextFrame {
    field: TextBox,
    /// The text in it has the focus.
    is_focused: Arc<AtomicBool>,
    _loaded: EventRevoker,
}

fn show(field: &Control, is_focused: bool) -> Result<()> {
    let state = match (field.control()?.IsEnabled()?, is_focused) {
        (false, _) => "Disabled",
        (_, true) => "Focused",
        _ => "Normal",
    };
    // Without its template, it can't yet. That comes before it is loaded.
    VisualStateManager::GoToState(field, state, false)?;
    Ok(())
}

/// With what isn't right in it, it has another color. WinUI itself leaves that to apps.
pub fn style(props: Props, env: &Env) -> String {
    match props.has("invalid") && !props.has("disabled") {
        true => format!("invalid {}", colors::style(env)),
        false => String::new(),
    }
}

impl TextFrame {
    pub fn new(style: &str, env: &Env) -> Result<Self> {
        let field = frame()?;
        if style.starts_with("invalid") {
            let red = colors::solid(colors::critical(env.is_dark));
            let states = ["", "PointerOver", "Focused"];
            let edges = states.map(|state| (format!("TextControlBorderBrush{state}"), red));
            colors::recolor(&field.element()?, &edges.into())?;
        }
        let is_focused = Arc::new(AtomicBool::new(false));
        let loaded = field.framework()?.Loaded({
            let is_focused = is_focused.clone();
            move |sender, _| {
                if let Some(Ok(field)) = sender.as_ref().map(|s| s.cast::<Control>()) {
                    show(&field, is_focused.load(Ordering::Relaxed)).or_say("show a field");
                }
            }
        })?;
        AutomationProperties::SetAccessibilityView(&field.element()?, AccessibilityView::Raw)?;
        Ok(Self {
            field,
            is_focused,
            _loaded: loaded,
        })
    }
}

impl Kind for TextFrame {
    fn element(&self) -> Result<UIElement> {
        self.field.element()
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        let is_focused = props.has("focused");
        self.is_focused.store(is_focused, Ordering::Relaxed);
        show(&self.field.cast()?, is_focused)
    }

    /// The daemon says how large it is.
    fn usual(&self, _props: Props, _env: &Env, _words: Words) -> [f32; 2] {
        [0.0; 2]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
