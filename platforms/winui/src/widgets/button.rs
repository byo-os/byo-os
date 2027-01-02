//! `button`: one with the style of WinUI, the accent color for the most important one, or none if it is plain

use std::cell::RefCell;

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::{self as xaml, *};
use windows_core::{EventRevoker, IInspectable, Interface, Result};

use super::colors::{self, Colors};
use super::{Env, Kind, Words, resource, tell};
use crate::host::host;
use crate::xaml::{Xaml, canvas, edges};

/// How large an icon is
pub const ICON: f32 = 16.0;
/// Between an icon and words
const GAP: f32 = 8.0;
/// With the words below the icon
const TALL_GAP: f32 = 2.0;
const CAPTION: f64 = 12.0;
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

/// Whether it is in a toolbar, or above something else. Those only show their name if there is no symbol for them.
pub fn is_tool(props: Props) -> bool {
    props.has("toolbar") || is_bubble(props)
}

/// It is above something else, such as a map.
fn is_bubble(props: Props) -> bool {
    !props.has("toolbar") && (props.get("variant") == Some("bubble") || props.get("spot").is_some())
}

pub fn style(props: Props, env: &Env) -> String {
    let light = if env.is_dark { "dark" } else { "light" };
    let words = ["selected", "caption"].into_iter();
    // Those with a caption have other space around them.
    let more: String = words
        .filter(|word| props.has(word))
        .map(|word| format!(" {word}"))
        .collect();
    if is_tool(props) {
        return match props.get("tone") {
            Some("accent") => format!("accent {light}{more}"),
            Some("danger") => format!("danger {light}{more}"),
            Some("quiet") if !props.has("solid") => format!("quiet {light}{more}"),
            _ if props.has("solid") || is_bubble(props) => format!("covering {light}{more}"),
            _ => format!("subtle {light}{more}"),
        };
    }
    match props.get("variant") {
        Some("danger") => format!("danger {light}"),
        Some("plain") => format!("subtle {light}"),
        Some("primary") => "accent".to_owned(),
        _ if props.has("default") => "accent".to_owned(),
        _ => String::new(),
    }
}

/// The colors that it has instead of those of its style
fn own_colors(style: &str, env: &Env) -> Option<Colors> {
    let is_selected = style.split(' ').any(|word| word == "selected");
    match style.split(' ').next()? {
        "danger" => Some(colors::danger(env.is_dark)),
        "quiet" => Some(colors::quiet(env.is_dark, is_selected)),
        "covering" => Some(colors::covering(env.is_dark, is_selected)),
        "subtle" => Some(colors::subtle("Button", env.is_dark, is_selected)),
        _ => None,
    }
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

pub fn symbol(sign: &str, size: f32) -> Result<FontIcon> {
    let icon = FontIcon::new()?;
    icon.SetGlyph(sign)?;
    icon.SetFontSize(f64::from(size))?;
    Ok(icon)
}

impl Button {
    pub fn new(node: NodeId, style: &str, env: &Env) -> Result<Self> {
        let button = xaml::Button::new()?;
        let element = button.element()?;
        if style.starts_with("accent") || style.starts_with("danger") {
            let accent: Style = resource("AccentButtonStyle")?;
            button.framework()?.SetStyle(&accent)?;
        }
        if let Some(colors) = own_colors(style, env) {
            colors::recolor(&element, &colors)?;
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
            let icon = symbol(&sign.to_string(), ICON)?;
            icon.SetMirroredWhenRightToLeft(content.is_mirrored)?;
            parts.push(icon.cast()?);
        }
        if !content.label.is_empty() {
            let words = TextBlock::new()?;
            words.SetText(&content.label)?;
            if content.is_tall {
                words.SetFontSize(CAPTION)?;
                words
                    .framework()?
                    .SetHorizontalAlignment(HorizontalAlignment::Center)?;
            }
            words.SetTextTrimming(TextTrimming::CharacterEllipsis)?;
            words
                .framework()?
                .SetVerticalAlignment(VerticalAlignment::Center)?;
            parts.push(words.element()?);
        }
        if content.has_arrow {
            parts.push(symbol(ARROW, ARROW_SIZE)?.cast()?);
        }
        Ok(parts)
    }

    fn fill(&self, content: &Content) -> Result<()> {
        let parts = Self::parts(content)?;
        let content: IInspectable = match &parts[..] {
            [one] => one.cast()?,
            _ => {
                let row = StackPanel::new()?;
                let (way, gap) = match content.is_tall {
                    true => (Orientation::Vertical, TALL_GAP),
                    false => (Orientation::Horizontal, GAP),
                };
                row.SetOrientation(way)?;
                row.SetSpacing(f64::from(gap))?;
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
    /// The symbol points to where lines go to or come from.
    is_mirrored: bool,
    label: String,
    has_arrow: bool,
    /// The words are below the symbol.
    is_tall: bool,
}

impl Content {
    fn of(props: Props, env: &Env) -> Self {
        let has_space = props.has("drawn-icon");
        let sign = sign(props, env).filter(|_| !has_space);
        let has_sign = sign.is_some() || has_space;
        let is_tall = is_tool(props) && props.has("caption") && has_sign;
        let label = match props.label() {
            // Without a picture for it, there are words instead.
            "" if !has_sign => props.name(),
            _ if is_tool(props) && has_sign && !is_tall => "",
            label => label,
        };
        Self {
            has_space,
            sign,
            is_mirrored: props.has("mirrored-icon"),
            label: label.to_owned(),
            // There is only space for one next to the words.
            has_arrow: props.has("opens-menu") && !is_tall,
            is_tall,
        }
    }

    fn is_only_icon(&self) -> bool {
        self.label.is_empty() && !self.has_arrow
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
        let is_tall = is_tool(props) && props.has("caption");
        if is_tall {
            control.SetPadding(edges([7.0, 3.0, 7.0, 3.0]))?;
            control.SetVerticalContentAlignment(VerticalAlignment::Top)?;
        } else {
            // What is only measured was another one before.
            control.SetPadding(match props {
                // It is in the middle of a place that may be hardly larger.
                _ if is_tool(props) && Content::of(props, env).is_only_icon() => edges([0.0; 4]),
                _ if font < 14.0 => edges([8.0, 2.0, 8.0, 3.0]),
                _ => edges([11.0, 5.0, 11.0, 6.0]),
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

    fn fitted(&self, props: Props, size: [f32; 2], usual: [f32; 2]) -> [f32; 2] {
        // Those that are only an icon have no space around it themselves.
        let is_bare = is_tool(props) && !props.has("caption") && size[0] < usual[0];
        if is_bare { usual } else { size }
    }

    fn usual(&self, props: Props, env: &Env, words: Words) -> [f32; 2] {
        let content = Content::of(props, env);
        let icon = match content.has_space || content.sign.is_some() {
            true => ICON,
            false => 0.0,
        };
        let label = words(&content.label);
        if content.is_tall {
            let height = icon + TALL_GAP + label[1] + 8.0;
            return [label[0].max(icon) + 16.0, height];
        }
        let arrow = if content.has_arrow { ARROW_SIZE } else { 0.0 };
        let parts = [icon, label[0], arrow];
        let count = parts.iter().filter(|part| **part > 0.0).count();
        let gaps = GAP * count.saturating_sub(1) as f32;
        let (_, height) = size(props);
        [parts.iter().sum::<f32>() + gaps + AROUND, height]
    }
}
