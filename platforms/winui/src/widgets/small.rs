//! `spinner` and `hyperlink`

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::colors::{self, Colors};
use super::range::words;
use super::{Env, Kind, Words, press};
use crate::xaml::{Xaml, edges};

/// Between the ring and its label
const GAP: f32 = 8.0;

/// Something goes on, and may have a label next to it.
pub struct Spinner {
    row: StackPanel,
    ring: ProgressRing,
    label: TextBlock,
}

fn ring_size(props: Props) -> f32 {
    match props.get("size") {
        Some("sm") => 16.0,
        Some("lg") => 32.0,
        Some("xl") => 48.0,
        _ => 20.0,
    }
}

impl Spinner {
    pub fn new() -> Result<Self> {
        let ring = ProgressRing::new()?;
        let label = words()?;
        let row = StackPanel::new()?;
        row.SetOrientation(Orientation::Horizontal)?;
        row.SetSpacing(f64::from(GAP))?;
        let children = row.children()?;
        children.Append(&ring.element()?)?;
        children.Append(&label.element()?)?;
        // It is called what the label says.
        AutomationProperties::SetAccessibilityView(&label.element()?, AccessibilityView::Raw)?;
        Ok(Self { row, ring, label })
    }
}

impl Kind for Spinner {
    fn element(&self) -> Result<UIElement> {
        self.row.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.ring.element()?])
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        let size = f64::from(ring_size(props));
        let place = self.ring.framework()?;
        // Its style doesn't let it be as small as that.
        place.SetMinWidth(0.0)?;
        place.SetMinHeight(0.0)?;
        place.SetWidth(size)?;
        place.SetHeight(size)?;
        place.SetVerticalAlignment(VerticalAlignment::Center)?;
        // One that isn't active can't be seen. So a part of the ring stands still.
        self.ring.SetIsIndeterminate(!props.has("paused"))?;
        self.ring.SetValue(25.0)?;
        self.label.SetText(props.label())?;
        self.label.ui()?.SetVisibility(match props.label() {
            "" => Visibility::Collapsed,
            _ => Visibility::Visible,
        })
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let ring = ring_size(props);
        let [width, height] = words(props.label());
        let gap = if width > 0.0 { GAP } else { 0.0 };
        [ring + gap + width, ring.max(height)]
    }

    /// The ring has its size from us.
    fn is_measured(&self) -> bool {
        false
    }
}

/// Words that lead somewhere, or that are explained. Only the app opens that, so the button never has the address.
pub struct Link {
    button: HyperlinkButton,
    label: TextBlock,
    _click: EventRevoker,
}

/// What a link is that isn't an ordinary one
pub fn style(props: Props, env: &Env) -> String {
    let kind = match props.get("variant") {
        Some("term") => "term",
        _ if props.has("visited") => "visited",
        _ => return String::new(),
    };
    format!("{kind} {}", colors::style(env))
}

fn own_colors(style: &str, is_dark: bool) -> Option<Colors> {
    let color = match style.split(' ').next()? {
        "term" => colors::ink(is_dark)[0],
        "visited" => colors::visited(is_dark),
        _ => return None,
    };
    let states = ["", "PointerOver", "Pressed"];
    let named = states.map(|state| (format!("HyperlinkButtonForeground{state}"), color));
    Some(named.into())
}

impl Link {
    pub fn new(node: NodeId, style: &str, env: &Env) -> Result<Self> {
        let button = HyperlinkButton::new()?;
        if let Some(colors) = own_colors(style, env.is_dark) {
            colors::recolor(&button.element()?, &colors)?;
        }
        let control = button.control()?;
        // It is in a line with other text.
        control.SetPadding(edges([0.0; 4]))?;
        control.SetHorizontalContentAlignment(HorizontalAlignment::Left)?;
        let label = words()?;
        button.cast::<IContentControl>()?.SetContent(&label)?;
        let click = button
            .cast::<IButtonBase>()?
            .Click(move |_, _| press(node))?;
        Ok(Self {
            button,
            label,
            _click: click,
        })
    }
}

fn label(props: Props<'_>) -> &str {
    match props.label() {
        "" => props.get("url").unwrap_or_default(),
        label => label,
    }
}

impl Kind for Link {
    fn element(&self) -> Result<UIElement> {
        self.button.element()
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        self.label.SetTextDecorations(match props.get("variant") {
            Some("term") => TextDecorations::Underline,
            _ => TextDecorations::None,
        })?;
        self.label.SetText(label(props))
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        // With its border
        words(label(props)).map(|v| v + 2.0)
    }
}
