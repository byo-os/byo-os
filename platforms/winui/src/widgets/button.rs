//! `button`: one with the style of WinUI, the accent color for the most important one, or none if it is plain

use std::cell::RefCell;

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::{self as xaml, *};
use windows_core::{EventRevoker, IInspectable, Interface, Result};

use super::{Env, Kind, recolor, resource, tell};
use crate::host::host;
use crate::xaml::{Xaml, canvas};

/// How large an icon is
pub const ICON: f32 = 16.0;
/// Between an icon and words
const GAP: f32 = 8.0;
/// An arrow for those that open a menu, as `DropDownButton` has it
const ARROW: &str = "\u{e70d}";
const ARROW_SIZE: f32 = 8.0;
/// What WinUI has at both sides of the content, with its border
const AROUND: f32 = 24.0;

pub struct Button {
    button: xaml::Button,
    /// What is on it now. It is only made again if that is different.
    content: RefCell<Option<Content>>,
    _click: EventRevoker,
}

pub fn style(props: Props, env: &Env) -> String {
    match props.get("variant") {
        Some(variant @ ("danger" | "plain")) => match env.is_dark {
            true => format!("{variant} dark"),
            false => variant.to_owned(),
        },
        Some("primary") => "accent".to_owned(),
        _ if props.has("default") => "accent".to_owned(),
        _ => String::new(),
    }
}

/// `SystemFillColorCritical`, with black text in the dark as on the accent color
fn danger(is_dark: bool) -> Vec<(&'static str, Color)> {
    let [r, g, b] = match is_dark {
        true => [0xff, 0x99, 0xa4],
        false => [0xc4, 0x2b, 0x1c],
    };
    let back = |a: u8| Color { a, r, g, b };
    let ink = if is_dark { 0 } else { 0xff };
    let front = |a: u8| Color {
        a,
        r: ink,
        g: ink,
        b: ink,
    };
    vec![
        ("AccentButtonBackground", back(0xff)),
        ("AccentButtonBackgroundPointerOver", back(0xe6)),
        ("AccentButtonBackgroundPressed", back(0xcc)),
        ("AccentButtonForeground", front(0xff)),
        ("AccentButtonForegroundPointerOver", front(0xff)),
        ("AccentButtonForegroundPressed", front(0xb3)),
    ]
}

/// As `SubtleFillColor`, which buttons in toolbars have
fn plain(is_dark: bool) -> Vec<(&'static str, Color)> {
    let none = Color::default();
    let tone = |light: u8, dark: u8| match is_dark {
        true => Color {
            a: dark,
            r: 0xff,
            g: 0xff,
            b: 0xff,
        },
        false => Color {
            a: light,
            ..Color::default()
        },
    };
    vec![
        ("ButtonBackground", none),
        ("ButtonBackgroundPointerOver", tone(0x09, 0x0f)),
        ("ButtonBackgroundPressed", tone(0x06, 0x0a)),
        ("ButtonBackgroundDisabled", none),
        ("ButtonBorderBrush", none),
        ("ButtonBorderBrushPointerOver", none),
        ("ButtonBorderBrushPressed", none),
        ("ButtonBorderBrushDisabled", none),
    ]
}

/// Font and height of those in other sizes
fn size(props: Props) -> (f64, f32) {
    match props.get("size") {
        Some("sm") => (12.0, 24.0),
        Some("lg") => (14.0, 40.0),
        Some("xl") => (16.0, 48.0),
        _ => (14.0, 32.0),
    }
}

fn symbol(sign: &str, size: f32) -> Result<UIElement> {
    let icon = FontIcon::new()?;
    icon.SetGlyph(sign)?;
    icon.SetFontSize(f64::from(size))?;
    icon.cast()
}

impl Button {
    pub fn new(node: NodeId, style: &str, env: &Env) -> Result<Self> {
        let button = xaml::Button::new()?;
        let element = button.element()?;
        if style == "accent" || style.starts_with("danger") {
            let accent: Style = resource("AccentButtonStyle")?;
            button.framework()?.SetStyle(&accent)?;
        }
        if style.starts_with("danger") {
            recolor(&element, &danger(env.is_dark))?;
        } else if style.starts_with("plain") {
            recolor(&element, &plain(env.is_dark))?;
        }
        let click = button.cast::<IButtonBase>()?.Click(move |_, _| {
            let rect = host().and_then(|host| host.place(node));
            let from = rect.map(|[x, y, w, h]| ("from".to_owned(), format!("{x} {y} {w} {h}")));
            tell(node, "press", from.into_iter().collect());
        })?;
        Ok(Self {
            button,
            content: RefCell::new(None),
            _click: click,
        })
    }

    /// What is on it, from the left to the right
    fn parts(content: &Content) -> Result<Vec<UIElement>> {
        let mut parts = Vec::new();
        if content.has_space {
            let space = canvas()?;
            space.framework()?.SetWidth(f64::from(ICON))?;
            space.framework()?.SetHeight(f64::from(ICON))?;
            parts.push(space.element()?);
        } else if let Some(sign) = content.sign {
            parts.push(symbol(&sign.to_string(), ICON)?);
        }
        if !content.label.is_empty() {
            let words = TextBlock::new()?;
            words.SetText(&content.label)?;
            words.SetTextTrimming(TextTrimming::CharacterEllipsis)?;
            words
                .framework()?
                .SetVerticalAlignment(VerticalAlignment::Center)?;
            parts.push(words.element()?);
        }
        if content.has_arrow {
            parts.push(symbol(ARROW, ARROW_SIZE)?);
        }
        Ok(parts)
    }

    fn fill(&self, content: &Content) -> Result<()> {
        let parts = Self::parts(content)?;
        let content: IInspectable = match &parts[..] {
            [one] => one.cast()?,
            _ => {
                let row = StackPanel::new()?;
                row.SetOrientation(Orientation::Horizontal)?;
                row.SetSpacing(f64::from(GAP))?;
                let children = row.children()?;
                for part in &parts {
                    children.Append(part)?;
                }
                row.cast()?
            }
        };
        self.button.cast::<IContentControl>()?.SetContent(&content)
    }
}

#[derive(PartialEq)]
struct Content {
    /// One of our icons is on top of it, which only needs the space.
    has_space: bool,
    sign: Option<char>,
    label: String,
    has_arrow: bool,
}

impl Content {
    fn of(props: Props, env: &Env) -> Self {
        let has_space = props.has("drawn-icon");
        let sign = sign(props, env).filter(|_| !has_space);
        let label = match props.label() {
            // Without a picture for it, there are words instead.
            "" if sign.is_none() && !has_space => props.name(),
            label => label,
        };
        Self {
            has_space,
            sign,
            label: label.to_owned(),
            has_arrow: props.has("opens-menu"),
        }
    }
}

fn sign(props: Props, env: &Env) -> Option<char> {
    let icon = props.get("icon").filter(|icon| !icon.is_empty())?;
    env.theme.sign(icon, 96)
}

impl Kind for Button {
    fn element(&self) -> Result<UIElement> {
        self.button.element()
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        let (font, height) = size(props);
        let control = self.button.control()?;
        control.SetFontSize(font)?;
        self.button.framework()?.SetMinHeight(f64::from(height))?;
        if font < 14.0 {
            control.SetPadding(Thickness {
                left: 8.0,
                top: 2.0,
                right: 8.0,
                bottom: 3.0,
            })?;
        }
        let base = self.button.cast::<IButtonBase>()?;
        // A menu comes as soon as the pointer is down.
        base.SetClickMode(match props.has("opens-menu") {
            true => ClickMode::Press,
            false => ClickMode::Release,
        })?;
        let content = Content::of(props, env);
        if self.content.borrow().as_ref() != Some(&content) {
            self.fill(&content)?;
            self.content.replace(Some(content));
        }
        // Its state goes on from there when the pointer comes or leaves.
        let state = match (props.has("disabled"), props.has("pressed")) {
            (true, _) => "Disabled",
            (_, true) => "Pressed",
            _ if base.IsPressed()? => "Pressed",
            _ if base.IsPointerOver()? => "PointerOver",
            _ => "Normal",
        };
        VisualStateManager::GoToState(&self.button.cast::<Control>()?, state, true)?;
        Ok(())
    }

    fn usual(&self, props: Props, env: &Env, words: [f32; 2]) -> [f32; 2] {
        let has_icon = props.has("drawn-icon") || sign(props, env).is_some();
        let parts = [
            if has_icon { ICON } else { 0.0 },
            words[0],
            if props.has("opens-menu") {
                ARROW_SIZE
            } else {
                0.0
            },
        ];
        let count = parts.iter().filter(|part| **part > 0.0).count();
        let gaps = GAP * count.saturating_sub(1) as f32;
        let (_, height) = size(props);
        [parts.iter().sum::<f32>() + gaps + AROUND, height]
    }
}
