//! Controls of WinUI that stand for widgets, one file for each kind. See `platforms/WIDGETS.md` for what they get and answer.

mod button;
mod checks;
mod sizes;

use std::rc::Rc;

use byo_compositor::engine::{Input, NodeId, Widget};
use byo_host_win32::theme::Theme;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_collections::IMap;
use windows_core::{IInspectable, Interface, Result};

use crate::host::host;
use crate::xaml::{Xaml, text};

pub use sizes::{Bench, Sizes};

/// Those that there are
const NAMES: [&str; 3] = ["button", "checkbox", "switch"];

pub fn types() -> impl Iterator<Item = String> {
    NAMES.into_iter().map(str::to_owned)
}

/// Whether a control stands for it, which gets its own pointers
pub fn is_native(name: &str) -> bool {
    NAMES.contains(&name)
}

/// What all of them have to know
#[derive(Clone)]
pub struct Env {
    /// It knows which symbols the font of Windows has.
    pub theme: Rc<Theme>,
    pub is_dark: bool,
}

/// What a kind of widget does
trait Kind {
    fn element(&self) -> Result<UIElement>;

    fn set(&self, props: Props, env: &Env) -> Result<()>;

    /// How large it is without its template, which only comes once there is a window. `words` is the size of its label.
    fn usual(&self, props: Props, env: &Env, words: [f32; 2]) -> [f32; 2];

    /// What has to be different about its size, after it was measured
    fn fitted(&self, _props: Props, size: [f32; 2]) -> [f32; 2] {
        size
    }
}

pub struct Native {
    kind: Box<dyn Kind>,
    name: String,
    /// If this is another one, the control has to be made again.
    style: String,
}

fn style(name: &str, props: Props, env: &Env) -> String {
    match name {
        "button" => button::style(props, env),
        _ => String::new(),
    }
}

impl Native {
    /// `node` is who sends events. Nobody hears those of 0, which is only for measuring.
    pub fn new(widget: &Widget, node: NodeId, env: &Env) -> Result<Self> {
        Self::of(&widget.name, Props(&widget.props), node, env)
    }

    fn of(name: &str, props: Props, node: NodeId, env: &Env) -> Result<Self> {
        let style = style(name, props, env);
        let kind: Box<dyn Kind> = match name {
            "checkbox" => Box::new(checks::Checkbox::new(node)?),
            "switch" => Box::new(checks::Switch::new(node)?),
            _ => Box::new(button::Button::new(node, &style, env)?),
        };
        // The engine decides what has the focus.
        kind.element()?
            .framework()?
            .SetAllowFocusOnInteraction(false)?;
        Ok(Self {
            kind,
            name: name.to_owned(),
            style,
        })
    }

    pub fn fits(&self, widget: &Widget, env: &Env) -> bool {
        self.name == widget.name && self.style == style(&widget.name, Props(&widget.props), env)
    }

    pub fn element(&self) -> Result<UIElement> {
        self.kind.element()
    }

    pub fn set(&self, widget: &Widget, env: &Env) -> Result<()> {
        let props = Props(&widget.props);
        self.kind.set(props, env)?;
        let element = self.element()?;
        element.control()?.SetIsEnabled(!props.has("disabled"))?;
        AutomationProperties::SetName(&element, props.name())?;
        match props.hint() {
            Some(hint) => ToolTipService::SetToolTip(&element, &text(hint)?),
            None => ToolTipService::SetToolTip(&element, None::<&IInspectable>),
        }
    }
}

/// Someone has done something with a widget.
fn tell(node: NodeId, event: &str, props: Vec<(String, String)>) {
    if node == 0 {
        return;
    }
    if let Some(host) = host() {
        host.input(Input::Widget {
            node,
            event: event.to_owned(),
            props,
        });
    }
}

/// What the daemon has to know if there is no symbol for the icon of one, and no words either, so that it puts one of ours there
pub fn missing_icon(node: NodeId, widget: &Widget, env: &Env) -> Option<Input> {
    let props = Props(&widget.props);
    let is_about_it = widget.name == "button" && props.label().is_empty();
    let icon = props.get("icon").filter(|i| is_about_it && !i.is_empty())?;
    if props.has("drawn-icon") || env.theme.sign(icon, 96).is_some() {
        return None;
    }
    let all = [
        ("icon", icon.to_owned()),
        ("size", button::ICON.to_string()),
    ];
    Some(Input::Widget {
        node,
        event: "no-icon".to_owned(),
        props: all.map(|(k, v)| (k.to_owned(), v)).into(),
    })
}

/// Something from the styles of WinUI
fn resource<T: Interface>(name: &str) -> Result<T> {
    let all = Application::Current()?
        .cast::<IApplication>()?
        .Resources()?;
    all.cast::<IMap<IInspectable, IInspectable>>()?
        .Lookup(&text(name)?)?
        .cast()
}

/// Give a control other colors than its style has.
fn recolor(element: &UIElement, colors: &[(&str, Color)]) -> Result<()> {
    let own = element.framework()?.Resources()?;
    let own = own.cast::<IMap<IInspectable, IInspectable>>()?;
    for (name, color) in colors {
        let brush = SolidColorBrush::CreateInstanceWithColor(*color)?;
        own.Insert(&text(name)?, &brush.cast::<IInspectable>()?)?;
    }
    Ok(())
}
