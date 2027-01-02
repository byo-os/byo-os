//! Controls of WinUI that stand for widgets, one file for each kind. See `platforms/WIDGETS.md` for what they get and answer.

pub mod button;
mod checks;
mod choices;
pub mod colors;
mod group;
mod range;
mod select;
mod sizes;
mod small;
mod source_item;
mod stepper;
mod text_frame;

use std::cell::OnceCell;
use std::rc::Rc;

use byo_compositor::engine::{Input, NodeId, Widget};
use byo_host_win32::theme::Theme;
use byo_host_win32::widgets::{Props, is_container};
use byo_winui_bindings::*;
use windows_collections::IMap;
use windows_core::{IInspectable, Interface, Result};

use crate::host::host;
use crate::signs::Pictures;
use crate::xaml::{Xaml, text};

pub use sizes::{Bench, Sizes};

/// Those that there are. `tabs` aren't among them, as both they and `segmented` are a `SelectorBar`, and rows of lists are ours, as
/// there can be too many of them.
const NAMES: [&str; 13] = [
    "button",
    "checkbox",
    "switch",
    "radio-group",
    "segmented",
    "select",
    "slider",
    "stepper",
    "progress-bar",
    "spinner",
    "hyperlink",
    "source-item",
    "text-frame",
];

/// WinUI draws nothing for the first two: a toolbar is only a part of the window, as one sees Mica through both, and buttons aren't joined.
/// The last one is another style of buttons.
const STYLES: [&str; 3] = ["toolbar", "button-group", "bubble"];

pub fn types() -> impl Iterator<Item = String> {
    NAMES.into_iter().chain(STYLES).map(str::to_owned)
}

/// Whether something of XAML stands for it. Of a `button-group`, that is its name.
pub fn is_native(name: &str, props: Props) -> bool {
    NAMES.contains(&name) || name == "button-group" && group::has_caption(props)
}

/// Whether that gets its own pointers. Those of the others go to the engine, as anything can be in them.
pub fn takes_pointers(name: &str) -> bool {
    NAMES.contains(&name) && !is_container(name)
}

/// What all of them have to know
#[derive(Clone)]
pub struct Env {
    /// It knows which symbols the font of Windows has.
    pub theme: Rc<Theme>,
    pub pictures: Rc<Pictures>,
    pub is_dark: bool,
    pub accent: [u8; 3],
    /// Whether lines begin at the right in the language of the app
    pub is_rtl: bool,
    /// What screen readers call the arrows of a `stepper`, once Windows has said it
    pub arrows: Rc<OnceCell<[String; 2]>>,
}

/// Where our layout has space in a widget for what it shows: `x y width height`. None if the app has something there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Boxes {
    pub start: Option<[f32; 4]>,
    pub label: Option<[f32; 4]>,
}

/// Where things begin
pub fn flow(is_rtl: bool) -> FlowDirection {
    match is_rtl {
        true => FlowDirection::RightToLeft,
        false => FlowDirection::LeftToRight,
    }
}

/// Says how large a text is.
type Words<'a> = &'a dyn Fn(&str) -> [f32; 2];

/// What a kind of widget does
trait Kind {
    fn element(&self) -> Result<UIElement>;

    /// What people press in it. Usually, that is all of it.
    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.element()?])
    }

    /// What shows that it has the focus
    fn focused(&self) -> Result<UIElement> {
        let first = self.controls()?.into_iter().next();
        first.map_or_else(|| self.element(), Ok)
    }

    /// What screen readers know by its name
    fn named(&self) -> Result<UIElement> {
        match &self.controls()?[..] {
            [one] => Ok(one.clone()),
            _ => self.element(),
        }
    }

    /// Whether XAML has to give it the focus if someone presses it
    fn needs_focus(&self) -> bool {
        false
    }

    fn set(&self, props: Props, env: &Env) -> Result<()>;

    /// Where it has space. This comes after the props, and again if only that is different.
    fn place(&self, _boxes: &Boxes) {}

    /// The pointer is in it now, or not any more, for one that doesn't get any.
    fn hover(&self, _is_over: bool) -> Result<()> {
        Ok(())
    }

    /// Open its menu, if it has one.
    fn open(&self) -> Result<()> {
        Ok(())
    }

    /// How large it is without its template, which only comes once there is a window
    fn usual(&self, props: Props, env: &Env, words: Words) -> [f32; 2];

    /// Whether XAML is asked for its size
    fn is_measured(&self) -> bool {
        true
    }

    /// What has to be different about its size, after it was measured
    fn fitted(&self, _props: Props, size: [f32; 2], _usual: [f32; 2]) -> [f32; 2] {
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
        "stepper" => stepper::style(props, env),
        "source-item" | "button-group" => colors::style(env),
        "slider" => range::style(props, env),
        "hyperlink" => small::style(props, env),
        "text-frame" => text_frame::style(props, env),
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
            "radio-group" => Box::new(choices::Radio::new(node)?),
            "segmented" => Box::new(choices::Segmented::new(node)?),
            "select" => Box::new(select::Select::new(node)?),
            "slider" => Box::new(range::Slide::new(node, &style, env)?),
            "button-group" => Box::new(group::Group::new()?),
            "progress-bar" => Box::new(range::Progress::new()?),
            "spinner" => Box::new(small::Spinner::new()?),
            "hyperlink" => Box::new(small::Link::new(node, &style, env)?),
            "stepper" => Box::new(stepper::Stepper::new(node, &style, env)?),
            "source-item" => Box::new(source_item::SourceItem::new(env)?),
            "text-frame" => Box::new(text_frame::TextFrame::new(&style, env)?),
            _ => Box::new(button::Button::new(node, &style, env)?),
        };
        if !kind.needs_focus() {
            // The engine decides what has the focus.
            for control in kind.controls()? {
                control.framework()?.SetAllowFocusOnInteraction(false)?;
            }
        }
        if !takes_pointers(name) {
            kind.element()?.ui()?.SetIsHitTestVisible(false)?;
        }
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

    pub fn focused(&self) -> Result<UIElement> {
        self.kind.focused()
    }

    pub fn takes_pointers(&self) -> bool {
        takes_pointers(&self.name)
    }

    pub fn hover(&self, is_over: bool) -> Result<()> {
        self.kind.hover(is_over)
    }

    pub fn open(&self) -> Result<()> {
        self.kind.open()
    }

    /// The pointer that holds it down isn't for it any more.
    pub fn let_go(&self) -> Result<()> {
        let mut all = self.kind.controls()?.into_iter();
        all.try_for_each(|control| control.ui()?.ReleasePointerCaptures())
    }

    pub fn set(&self, widget: &Widget, boxes: &Boxes, env: &Env) -> Result<()> {
        let props = Props(&widget.props);
        for control in self.kind.controls()? {
            control.control()?.SetIsEnabled(!props.has("disabled"))?;
        }
        self.kind.set(props, env)?;
        self.kind.place(boxes);
        let name = match props.name() {
            "" => props.get("url").unwrap_or_default(),
            name => name,
        };
        AutomationProperties::SetName(&self.kind.named()?, name)?;
        let element = self.element()?;
        element
            .framework()?
            .SetFlowDirection(flow(props.has("rtl")))?;
        // Nobody sees the name of one with only a symbol.
        let is_unnamed =
            button::is_tool(props) && props.get("icon").is_some() && !props.has("caption");
        let hint = props.hint().or(is_unnamed.then(|| props.name()));
        match hint.filter(|hint| !hint.is_empty()) {
            Some(hint) => ToolTipService::SetToolTip(&element, &text(hint)?),
            None => ToolTipService::SetToolTip(&element, None::<&IInspectable>),
        }
    }
}

/// Someone has done something with a widget.
pub fn tell(node: NodeId, event: &str, props: Vec<(String, String)>) {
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

/// It was pressed, and is there.
fn press(node: NodeId) {
    let rect = host().and_then(|host| host.place(node));
    let from = rect.map(|[x, y, w, h]| ("from".to_owned(), format!("{x} {y} {w} {h}")));
    tell(node, "press", from.into_iter().collect());
}

/// What the daemon has to know if one misses the symbol for the icon of one, so that it puts one of ours there
pub fn missing_icon(node: NodeId, widget: &Widget, env: &Env) -> Option<Input> {
    let props = Props(&widget.props);
    let is_about_it = match widget.name.as_str() {
        // Those next to it have one.
        "source-item" => true,
        "button" => button::is_tool(props) || props.label().is_empty(),
        _ => false,
    };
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
pub fn resource<T: Interface>(name: &str) -> Result<T> {
    let all = Application::Current()?
        .cast::<IApplication>()?
        .Resources()?;
    all.cast::<IMap<IInspectable, IInspectable>>()?
        .Lookup(&text(name)?)?
        .cast()
}
