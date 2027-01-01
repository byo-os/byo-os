//! What each element is for those who don't see it. Widgets say it with their name, and what we draw with `role` and the
//! other props of ARIA.

use byo_compositor::engine::{Element, Look, NodeId, Typing, Widget};
use windows::Win32::UI::Accessibility::*;

use crate::host::State;
use crate::scene::Scene;
use crate::widgets::{Props, can_close, is_tool};

/// What one has to know for that. The host for WinUI has it elsewhere.
pub trait Seen {
    fn scene(&self) -> &Scene;
    fn typing(&self) -> &Typing;
    /// What a widget shows now
    fn value<'a>(&'a self, id: NodeId, widget: &'a Widget) -> Option<&'a str>;
}

impl Seen for State {
    fn scene(&self) -> &Scene {
        &self.scene
    }

    fn typing(&self) -> &Typing {
        &self.typing
    }

    fn value<'a>(&'a self, id: NodeId, widget: &'a Widget) -> Option<&'a str> {
        self.widgets.value(id, widget)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Is {
    Window,
    Text,
    Heading,
    Image,
    Button,
    Link,
    Checkbox,
    Radio,
    /// With things that belong together, or that one can choose from
    Group,
    /// Something one can type in
    Field,
    List,
    /// One of a list
    Item,
    Menu,
    MenuBar,
    MenuItem,
    Progress,
    ScrollBar,
    Select,
    Separator,
    Slider,
    Stepper,
    Tab,
    Tabs,
    Toolbar,
    /// A row of a sidebar
    Row,
}

impl Is {
    /// None for one that only is around others, or is only some space
    fn of_widget(widget: &Widget) -> Option<Self> {
        let props = Props(&widget.props);
        let has_name = !props.name().is_empty();
        Some(match widget.name.as_str() {
            "toolbar" => Self::Toolbar,
            "button-group" | "bubble" if !has_name => return None,
            "text-frame" => return None,
            "source-item" if props.has("heading") && !can_close(props) => {
                return has_name.then_some(Self::Heading);
            }
            "source-item" => Self::Row,
            "button" => Self::Button,
            "checkbox" => Self::Checkbox,
            "select" => Self::Select,
            "scroll-bar" => Self::ScrollBar,
            "slider" => Self::Slider,
            "stepper" => Self::Stepper,
            "progress-bar" => Self::Progress,
            "tabs" => Self::Tabs,
            _ => Self::Group,
        })
    }

    /// The words of ARIA
    fn of_role(role: &str) -> Option<Self> {
        Some(match role {
            "button" => Self::Button,
            "checkbox" | "switch" => Self::Checkbox,
            "combobox" => Self::Select,
            "dialog" | "alertdialog" | "group" | "radiogroup" | "region" => Self::Group,
            "heading" => Self::Heading,
            "img" => Self::Image,
            "link" => Self::Link,
            "list" | "listbox" => Self::List,
            "listitem" | "option" => Self::Item,
            "menu" => Self::Menu,
            "menubar" => Self::MenuBar,
            "menuitem" | "menuitemcheckbox" | "menuitemradio" => Self::MenuItem,
            "progressbar" => Self::Progress,
            "radio" => Self::Radio,
            "scrollbar" => Self::ScrollBar,
            "separator" => Self::Separator,
            "slider" => Self::Slider,
            "spinbutton" => Self::Stepper,
            "tab" => Self::Tab,
            "tablist" => Self::Tabs,
            "textbox" | "searchbox" => Self::Field,
            "toolbar" => Self::Toolbar,
            _ => return None,
        })
    }

    pub fn control_type(self) -> UIA_CONTROLTYPE_ID {
        match self {
            Self::Window => UIA_WindowControlTypeId,
            Self::Text | Self::Heading => UIA_TextControlTypeId,
            Self::Image => UIA_ImageControlTypeId,
            Self::Button => UIA_ButtonControlTypeId,
            Self::Link => UIA_HyperlinkControlTypeId,
            Self::Checkbox => UIA_CheckBoxControlTypeId,
            Self::Radio => UIA_RadioButtonControlTypeId,
            Self::Group => UIA_GroupControlTypeId,
            Self::Field => UIA_EditControlTypeId,
            Self::List => UIA_ListControlTypeId,
            Self::Item => UIA_ListItemControlTypeId,
            Self::Menu => UIA_MenuControlTypeId,
            Self::MenuBar => UIA_MenuBarControlTypeId,
            Self::MenuItem => UIA_MenuItemControlTypeId,
            Self::Progress => UIA_ProgressBarControlTypeId,
            Self::ScrollBar => UIA_ScrollBarControlTypeId,
            Self::Select => UIA_ComboBoxControlTypeId,
            Self::Separator => UIA_SeparatorControlTypeId,
            Self::Slider => UIA_SliderControlTypeId,
            Self::Stepper => UIA_SpinnerControlTypeId,
            Self::Tab => UIA_TabItemControlTypeId,
            Self::Tabs => UIA_TabControlTypeId,
            Self::Toolbar => UIA_ToolBarControlTypeId,
            Self::Row => UIA_TreeItemControlTypeId,
        }
    }

    /// The text in it says what it is called.
    pub fn is_named_by_text(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Checkbox
                | Self::Heading
                | Self::Item
                | Self::Link
                | Self::MenuItem
                | Self::Radio
                | Self::Tab
        )
    }

    /// The text in it is its value.
    pub fn has_text_as_value(self) -> bool {
        matches!(self, Self::Field | Self::Select)
    }

    /// Whether one that we draw has the focus itself. Tabs, for example, don't, as their row has it.
    fn takes_focus(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Checkbox
                | Self::Field
                | Self::Link
                | Self::List
                | Self::Select
                | Self::Slider
                | Self::Stepper
                | Self::Tabs
        )
    }
}

fn is_hidden(element: &Element) -> bool {
    element.aria.get("aria-hidden").is_some_and(|v| v == "true")
}

/// Its widget, unless that is only behind what the app has there
fn own_widget(element: &Element) -> Option<&Widget> {
    match &element.look {
        Look::Widget(widget) if widget.name != "list-item" => Some(widget),
        _ => None,
    }
}

/// None if there is nothing to say about it, except for what is in it
pub fn kind(state: &impl Seen, element: &Element) -> Option<Is> {
    if element.is_inert || is_hidden(element) {
        return None;
    }
    if let Some(widget) = own_widget(element) {
        return Is::of_widget(widget);
    }
    if let Some(is) = element.aria.get("role").and_then(|role| Is::of_role(role)) {
        return Some(is);
    }
    // Fields don't say what they are, but the engine knows where someone types.
    if state.typing().is_on && state.typing().node == Some(element.id) {
        return Some(Is::Field);
    }
    let has_text = matches!(&element.look, Look::Text(text) if !text.content.trim().is_empty());
    has_text.then_some(Is::Text)
}

/// Whether text in it is read on its own
fn is_read(is: Option<Is>) -> bool {
    !is.is_some_and(|is| is.is_named_by_text() || is.has_text_as_value())
}

/// What is directly in something, in the order in which it is drawn
pub fn children(state: &impl Seen, id: NodeId) -> Vec<NodeId> {
    let mut all = Vec::new();
    if let Some(element) = state.scene().get(id) {
        gather(state, element, is_read(kind(state, element)), &mut all);
    }
    all
}

fn gather(state: &impl Seen, element: &Element, reads: bool, all: &mut Vec<NodeId>) {
    for child in element
        .children
        .iter()
        .filter_map(|id| state.scene().get(*id))
    {
        if is_hidden(child) {
            continue;
        }
        match kind(state, child) {
            Some(Is::Text) if !reads => {}
            Some(_) => all.push(child.id),
            None => gather(state, child, reads, all),
        }
    }
}

/// What something is directly in. None if that is the window.
pub fn parent(state: &impl Seen, id: NodeId) -> Option<NodeId> {
    let mut next = state.scene().get(id)?.parent;
    while let Some(id) = next {
        let element = state.scene().get(id)?;
        element.parent?;
        if kind(state, element).is_some() {
            return Some(id);
        }
        next = element.parent;
    }
    None
}

/// The item that an element belongs to
pub fn item_of(state: &impl Seen, id: NodeId) -> Option<NodeId> {
    let element = state.scene().get(id)?;
    element.parent?;
    let around = parent(state, id);
    let outer = around.and_then(|id| state.scene().get(id));
    let reads = is_read(outer.and_then(|outer| kind(state, outer)));
    match kind(state, element) {
        None => around,
        Some(Is::Text) if !reads => around,
        Some(_) => Some(id),
    }
}

/// Whether the engine can give it the focus
pub fn takes_focus(state: &impl Seen, id: NodeId) -> bool {
    let Some(element) = state.scene().get(id) else {
        return false;
    };
    if let Look::Widget(widget) = &element.look {
        let props = Props(&widget.props);
        return props.has("focusable") && !props.has("disabled");
    }
    let is_disabled = element
        .aria
        .get("aria-disabled")
        .is_some_and(|v| v == "true");
    let is_group = element
        .aria
        .get("role")
        .is_some_and(|role| role == "radiogroup");
    let takes = kind(state, element).is_some_and(Is::takes_focus);
    (takes || is_group) && !is_disabled
}

/// All text in something
pub fn text_in(state: &impl Seen, id: NodeId) -> String {
    fn add(state: &impl Seen, element: &Element, all: &mut Vec<String>) {
        if is_hidden(element) {
            return;
        }
        if let Look::Text(text) = &element.look {
            all.push(text.content.trim().to_owned());
        }
        for child in element
            .children
            .iter()
            .filter_map(|id| state.scene().get(*id))
        {
            add(state, child, all);
        }
    }
    let mut all = Vec::new();
    if let Some(element) = state.scene().get(id) {
        add(state, element, &mut all);
    }
    all.retain(|text| !text.is_empty());
    all.join(" ")
}

pub fn name(state: &impl Seen, id: NodeId) -> Option<String> {
    let element = state.scene().get(id)?;
    if let Some(widget) = own_widget(element) {
        return Some(Props(&widget.props).name().to_owned());
    }
    if let Some(label) = element.aria.get("aria-label") {
        return Some(label.clone());
    }
    let is = kind(state, element)?;
    let is_text = is == Is::Text || is.is_named_by_text();
    Some(if is_text {
        text_in(state, id)
    } else {
        String::new()
    })
}

/// Where the focus is, if that is something that we know
pub fn focused(state: &impl Seen) -> Option<NodeId> {
    let typing = state.typing().node.filter(|_| state.typing().is_on);
    state.scene().focused().or(typing)
}

/// The part of an element that changes most, which screen readers say when it does
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    Checked(ToggleState),
    Selected(bool),
    /// Which of its options is chosen
    Chosen(usize),
    Expanded(bool),
    Number(f64),
}

pub fn shows(state: &impl Seen, id: NodeId) -> Option<Shows> {
    let element = state.scene().get(id)?;
    let is = kind(state, element)?;
    if let Look::Widget(widget) = &element.look {
        let value = state.value(id, widget);
        let props = Props(&widget.props);
        return match is {
            Is::Checkbox => Some(Shows::Checked(toggle_state(value))),
            Is::Button if is_tool(props) => {
                let is_down = props.has("selected");
                Some(Shows::Checked(toggle_state(is_down.then_some("true"))))
            }
            Is::Row if can_close(props) => Some(Shows::Expanded(!props.has("collapsed"))),
            Is::Row => Some(Shows::Selected(props.has("selected"))),
            Is::Group | Is::Tabs => {
                let choices = props.choices();
                let chosen = choices.iter().position(|(own, _)| Some(*own) == value);
                chosen.map(Shows::Chosen)
            }
            Is::Slider | Is::Stepper | Is::Progress => value?.parse().ok().map(Shows::Number),
            _ => None,
        };
    }
    let get = |name: &str| element.aria.get(name).map(String::as_str);
    let checked = get("aria-checked");
    if checked.is_some() {
        return Some(match is {
            Is::Radio => Shows::Selected(checked == Some("true")),
            _ => Shows::Checked(toggle_state(checked)),
        });
    }
    if let Some(selected) = get("aria-selected") {
        return Some(Shows::Selected(selected == "true"));
    }
    if let Some(expanded) = get("aria-expanded") {
        return Some(Shows::Expanded(expanded == "true"));
    }
    get("aria-valuenow")?.parse().ok().map(Shows::Number)
}

pub fn toggle_state(value: Option<&str>) -> ToggleState {
    match value {
        Some("true") => ToggleState_On,
        Some("mixed") => ToggleState_Indeterminate,
        _ => ToggleState_Off,
    }
}

/// A prop of the widget, or for screen readers
pub fn prop<'a>(state: &'a impl Seen, id: NodeId, name: &str) -> Option<&'a str> {
    let element = state.scene().get(id)?;
    let props = match &element.look {
        Look::Widget(widget) => &widget.props,
        _ => &element.aria,
    };
    props.get(name).map(String::as_str)
}

/// `name` is that of a widget. ARIA has the same numbers with other names.
pub fn number(state: &impl Seen, id: NodeId, name: &str) -> Option<f64> {
    let number = match state.scene().widget(id) {
        Some(_) => prop(state, id, name),
        None => prop(state, id, &format!("aria-value{name}")),
    };
    number?.parse().ok()
}

/// What a number can be: the least, the most, and what one step is
pub fn range(state: &impl Seen, id: NodeId, is: Is) -> [f64; 3] {
    let (least, most) = match is {
        Is::Stepper => (f64::from(i32::MIN), f64::from(i32::MAX)),
        _ => (0.0, 1.0),
    };
    let min = number(state, id, "min").unwrap_or(least);
    let max = number(state, id, "max").unwrap_or(most);
    let step = number(state, id, "step").filter(|step| *step > 0.0);
    let usual = match is {
        Is::Stepper => 1.0,
        _ => (max - min) / 100.0,
    };
    [min, max, step.unwrap_or(usual)]
}

pub fn is_enabled(state: &impl Seen, id: NodeId) -> bool {
    let is_off = |name| prop(state, id, name).is_some_and(|v| v != "false");
    !is_off("disabled") && !is_off("aria-disabled")
}

/// Nobody may read what is in it.
pub fn is_password(state: &impl Seen, id: NodeId) -> bool {
    let typing = state.typing();
    typing.is_on && typing.node == Some(id) && typing.purpose.as_deref() == Some("password")
}

/// Whether something that we draw has a menu or so, and that is open
pub fn is_open(state: &impl Seen, id: NodeId) -> Option<bool> {
    match prop(state, id, "aria-expanded") {
        Some(expanded) => Some(expanded == "true"),
        None => prop(state, id, "aria-haspopup")
            .filter(|v| *v != "false")
            .map(|_| false),
    }
}

/// Nobody knows of a button that isn't down whether it could stay there.
pub fn can_toggle(is: Is, shows: Option<Shows>) -> bool {
    match shows {
        Some(Shows::Checked(state)) => is != Is::Button || state == ToggleState_On,
        _ => false,
    }
}

/// Whether pressing it does something, and nothing else says what that is
pub fn can_invoke(is: Is, shows: Option<Shows>) -> bool {
    matches!(is, Is::Button | Is::Link) || is == Is::MenuItem && shows.is_none()
}

/// From 1 to 9
pub fn heading_level(state: &impl Seen, id: NodeId) -> i32 {
    // Without a level, ARIA has the second one.
    let level = prop(state, id, "aria-level").and_then(|v| v.parse::<i32>().ok());
    level.unwrap_or(2).clamp(1, 9)
}

/// How deep a row of a sidebar is. The first level is 1.
pub fn row_level(state: &impl Seen, id: NodeId) -> i32 {
    let level = prop(state, id, "level").and_then(|v| v.parse::<f64>().ok());
    level.unwrap_or(0.0).clamp(0.0, 100.0) as i32 + 1
}

/// What is less important in a row, or next to its name: the first of these props that it has
pub fn row_text<'a>(state: &'a impl Seen, id: NodeId, names: &[&str]) -> Option<&'a str> {
    let mut all = names.iter().filter_map(|name| prop(state, id, name));
    all.find(|text| !text.is_empty())
}

pub fn is_dialog(state: &impl Seen, id: NodeId) -> bool {
    matches!(prop(state, id, "role"), Some("dialog" | "alertdialog"))
}

/// The middle of what one sees of something, if nothing else is on top of it there
pub fn middle(scene: &Scene, window: NodeId, id: NodeId) -> Option<(f32, f32)> {
    let [x, y, w, h] = scene.visible(id)?;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    let front = scene.at(window, x, y)?;
    scene.is_in(front, id).then_some((x, y))
}
