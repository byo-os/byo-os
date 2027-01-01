//! What screen readers get to know: all of a window that means something, in the order in which it is drawn, and what one
//! can do with it.

mod what;

use std::collections::HashMap;

use byo_compositor::engine::{Input, Look, NodeId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::EndMenu;
use windows::core::{BOOL, BSTR, Error, HRESULT, IUnknown, PCWSTR, Result, implement};

use self::what::{Is, Shows, children, kind, shows, toggle_state};
use crate::host::{Host, State, host};
use crate::widgets::{Props, is_container, is_tool};

/// What screen readers know already
#[derive(Default)]
pub struct Told {
    focused: Option<NodeId>,
    shown: HashMap<NodeId, Shows>,
}

impl Told {
    pub fn removed(&mut self, id: NodeId) {
        self.shown.remove(&id);
    }
}

/// A window, or something in it
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider,
    IValueProvider,
    ISelectionProvider,
    ISelectionItemProvider,
    IExpandCollapseProvider,
    // Only the thread of the windows knows anything about them.
    Agile = false
)]
#[derive(Clone)]
struct Provider {
    /// Its `HWND`, as a number, which can be in any thread
    handle: isize,
    root: NodeId,
    item: Item,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Window,
    /// A text, a widget or something with a role
    Node(NodeId),
    /// One of the options of a widget
    Option(NodeId, usize),
}

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn unsupported() -> Error {
    Error::from_hresult(HRESULT(UIA_E_NOTSUPPORTED as i32))
}

fn disabled() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32))
}

/// Without an error, but there is nothing.
fn nothing() -> Error {
    Error::empty()
}

/// The answer to `WM_GETOBJECT`
pub fn provide(host: &Host, id: NodeId, window: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    host.handle(id)?;
    let provider: IRawElementProviderSimple = Provider {
        handle: window.0 as isize,
        root: id,
        item: Item::Window,
    }
    .into();
    // SAFETY: these are the values that came with the message.
    Some(unsafe { UiaReturnRawElementProvider(window, w, l, &provider) })
}

pub fn is_heard() -> bool {
    // SAFETY: only a call
    unsafe { UiaClientsAreListening() }.as_bool()
}

/// How to call something in a window
fn provider(state: &State, id: NodeId, item: Item) -> Option<Provider> {
    let root = state.scene.window_of(id)?;
    let handle = state.windows.get(&root)?.handle.0 as isize;
    Some(Provider { handle, root, item })
}

/// Say where the focus is, and what is checked, chosen and so on now.
pub fn changed(host: &Host, changed: &[NodeId]) {
    let mut focused = None;
    let mut news = Vec::new();
    {
        let mut state = host.state.borrow_mut();
        let now = what::focused(&state);
        if now != state.told.focused {
            state.told.focused = now;
            focused = now.and_then(|id| provider(&state, id, Item::Node(id)));
        }
        for id in changed {
            let Some(new) = shows(&state, *id) else {
                continue;
            };
            let old = state.told.shown.insert(*id, new);
            // Nobody has to hear about what has just come.
            if old.is_none_or(|old| old == new) {
                continue;
            }
            let item = match new {
                Shows::Chosen(i) => Item::Option(*id, i),
                _ => Item::Node(*id),
            };
            news.extend(provider(&state, *id, item).map(|provider| (provider, new)));
        }
    }
    if let Some(focused) = focused {
        raise(focused, UIA_AutomationFocusChangedEventId);
    }
    for (provider, new) in news {
        match new {
            Shows::Selected(true) | Shows::Chosen(_) => {
                raise(provider, UIA_SelectionItem_ElementSelectedEventId);
            }
            Shows::Selected(false) => {}
            Shows::Checked(state) => {
                let state = VARIANT::from(state.0);
                raise_property(provider, UIA_ToggleToggleStatePropertyId, &state);
            }
            Shows::Expanded(is_open) => raise_expanded(provider, is_open),
            Shows::Number(value) => {
                let value = VARIANT::from(value);
                raise_property(provider, UIA_RangeValueValuePropertyId, &value);
            }
        }
    }
}

/// The menu of a `select` has opened or closed.
pub fn opened(host: &Host, node: NodeId, is_open: bool) {
    if is_heard() {
        let provider = {
            let state = host.state.borrow();
            provider(&state, node, Item::Node(node))
        };
        if let Some(provider) = provider {
            raise_expanded(provider, is_open);
        }
    }
}

fn raise(provider: Provider, event: UIA_EVENT_ID) {
    let provider: IRawElementProviderSimple = provider.into();
    // SAFETY: only a call
    let _ = unsafe { UiaRaiseAutomationEvent(&provider, event) };
}

fn raise_property(provider: Provider, property: UIA_PROPERTY_ID, new: &VARIANT) {
    let provider: IRawElementProviderSimple = provider.into();
    let old = VARIANT::default();
    // SAFETY: both values live longer than the call.
    let _ = unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, property, &old, new) };
}

fn raise_expanded(provider: Provider, is_open: bool) {
    let state = VARIANT::from(expanded(is_open).0);
    raise_property(
        provider,
        UIA_ExpandCollapseExpandCollapseStatePropertyId,
        &state,
    );
}

fn expanded(is_open: bool) -> ExpandCollapseState {
    match is_open {
        true => ExpandCollapseState_Expanded,
        false => ExpandCollapseState_Collapsed,
    }
}

fn list(numbers: &[i32]) -> Result<*mut SAFEARRAY> {
    // SAFETY: there are as many numbers as it says, and whoever gets the list frees it.
    unsafe {
        let list = SafeArrayCreateVector(VT_I4, 0, numbers.len() as u32);
        if list.is_null() {
            return Err(gone());
        }
        for (i, number) in numbers.iter().enumerate() {
            let from: *const i32 = number;
            SafeArrayPutElement(list, &(i as i32), from.cast())?;
        }
        Ok(list)
    }
}

impl Provider {
    fn window(&self) -> HWND {
        HWND(self.handle as _)
    }

    fn with<T>(&self, then: impl FnOnce(&State) -> Option<T>) -> Result<T> {
        let host = host().ok_or_else(gone)?;
        let state = host.state.try_borrow().map_err(|_| gone())?;
        then(&state).ok_or_else(gone)
    }

    fn other(&self, item: Item) -> Self {
        Self {
            item,
            ..self.clone()
        }
    }

    fn node(&self) -> Option<NodeId> {
        match self.item {
            Item::Window => None,
            Item::Node(id) | Item::Option(id, _) => Some(id),
        }
    }

    fn what(&self) -> Result<Is> {
        self.with(|state| match self.item {
            Item::Window => Some(Is::Window),
            Item::Option(..) => Some(Is::Radio),
            Item::Node(id) => kind(state, state.scene.get(id)?),
        })
    }

    fn is_widget(&self) -> bool {
        self.with(|state| Some(state.scene.widget(self.node()?).is_some()))
            .unwrap_or(false)
    }

    /// A widget with others in it, whose pointers the engine gets
    fn is_container(&self) -> bool {
        self.with(|state| Some(is_container(&state.scene.widget(self.node()?)?.name)))
            .unwrap_or(false)
    }

    /// Whether a button in a toolbar opens a menu, and that is open
    fn tool_menu(&self) -> Option<bool> {
        self.with(|state| {
            let props = Props(&state.scene.widget(self.node()?)?.props);
            let has_menu = is_tool(props) && props.has("opens-menu");
            has_menu.then(|| props.has("pressed"))
        })
        .ok()
    }

    /// What is less important in a row, or next to its name: the first of these props that it has
    fn row_text(&self, names: &[&str]) -> VARIANT {
        let all = names.iter().filter_map(|name| self.prop(name));
        let mut all = all.filter(|text| !text.is_empty());
        all.next()
            .map_or_else(VARIANT::default, |text| VARIANT::from(text.as_str()))
    }

    /// It is the window of a dialog.
    fn is_dialog(&self) -> bool {
        let is_owned =
            self.with(|state| Some(state.windows.get(&self.root)?.state.parent.is_some()));
        self.item == Item::Window && is_owned.unwrap_or(false)
    }

    fn name(&self) -> Result<String> {
        self.with(|state| match self.item {
            Item::Window => state.windows.get(&self.root).map(|w| w.state.title.clone()),
            Item::Node(id) => what::name(state, id),
            Item::Option(id, i) => {
                let choices = Props(&state.scene.widget(id)?.props).choices();
                choices.get(i).map(|(_, label)| (*label).to_owned())
            }
        })
    }

    /// A prop of the widget, or for screen readers
    fn prop(&self, name: &str) -> Option<String> {
        self.with(|state| {
            let element = state.scene.get(self.node()?)?;
            match &element.look {
                Look::Widget(widget) => widget.props.get(name).cloned(),
                _ => element.aria.get(name).cloned(),
            }
        })
        .ok()
    }

    /// `name` is that of a widget. ARIA has the same numbers with other names.
    fn number(&self, name: &str) -> Option<f64> {
        let number = match self.is_widget() {
            true => self.prop(name),
            false => self.prop(&format!("aria-value{name}")),
        };
        number?.parse().ok()
    }

    fn shows(&self) -> Option<Shows> {
        self.with(|state| shows(state, self.node()?)).ok()
    }

    fn is_select(&self) -> bool {
        self.what().is_ok_and(|is| is == Is::Select)
    }

    /// Whether it has a menu or so, and that is open
    fn is_open(&self) -> Option<bool> {
        if self.is_widget() {
            if let Some(Shows::Expanded(is_open)) = self.shows() {
                return Some(is_open);
            }
            return match self.is_select() {
                true => Some(host().is_some_and(|host| host.menu.get() == self.node())),
                false => self.tool_menu(),
            };
        }
        match self.prop("aria-expanded") {
            Some(expanded) => Some(expanded == "true"),
            None => self
                .prop("aria-haspopup")
                .filter(|v| v != "false")
                .map(|_| false),
        }
    }

    /// One of several that can be chosen
    fn is_choice(&self) -> bool {
        match self.item {
            Item::Window => false,
            Item::Option(..) => true,
            Item::Node(_) => matches!(self.shows(), Some(Shows::Selected(_))),
        }
    }

    /// What the widget shows now
    fn value(&self) -> Option<String> {
        self.with(|state| {
            let id = self.node()?;
            let widget = state.scene.widget(id)?;
            state.widgets.value(id, widget).map(str::to_owned)
        })
        .ok()
    }

    fn is_enabled(&self) -> bool {
        let is_off = |name| self.prop(name).is_some_and(|v| v != "false");
        !is_off("disabled") && !is_off("aria-disabled")
    }

    /// What we draw has nothing that would take a value.
    fn is_read_only(&self) -> Result<bool> {
        let can = self.is_widget() && self.what()? != Is::Progress && self.is_enabled();
        Ok(!can)
    }

    fn need_enabled(&self) -> Result<()> {
        if self.is_enabled() {
            Ok(())
        } else {
            Err(disabled())
        }
    }

    /// Nobody may read what is in it.
    fn is_password(&self) -> bool {
        self.with(|state| {
            let is_it = state.typing.is_on && state.typing.node == self.node();
            Some(is_it && state.typing.purpose.as_deref() == Some("password"))
        })
        .unwrap_or(false)
    }

    fn choices(&self) -> Result<Vec<(String, String)>> {
        self.with(|state| {
            let choices = Props(&state.scene.widget(self.node()?)?.props).choices();
            let own = |(value, label): (&str, &str)| (value.to_owned(), label.to_owned());
            Some(choices.into_iter().map(own).collect())
        })
    }

    /// Do what a press on it does.
    fn press(&self, part: usize) -> Result<()> {
        let id = self.node().ok_or_else(gone)?;
        self.need_enabled()?;
        if !self.is_widget() || self.is_container() {
            return self.click(id);
        }
        let host = host().ok_or_else(gone)?;
        let said = host.with(
            |parts, around| parts.widgets.used(around, id, part),
            Some(id),
        );
        host.say(said.ok_or_else(gone)?);
        Ok(())
    }

    /// What we draw only knows pointers, so one presses its middle.
    fn click(&self, id: NodeId) -> Result<()> {
        let at = self.with(|state| {
            let at = state
                .scene
                .visible(id)
                .map(|[x, y, w, h]| (x + w / 2.0, y + h / 2.0));
            let front = at.and_then(|(x, y)| state.scene.at(self.root, x, y));
            // Something else can be on top of it.
            Some(at.filter(|_| front.is_some_and(|front| state.scene.is_in(front, id))))
        })?;
        let (x, y) = at.ok_or_else(unsupported)?;
        let host = host().ok_or_else(gone)?;
        let window = self.root;
        host.input(Input::Pointer { window, x, y });
        for down in [true, false] {
            host.input(Input::Button {
                window,
                button: "left".to_owned(),
                down,
            });
        }
        Ok(())
    }

    fn choose(&self, value: String) -> Result<()> {
        let id = self.node().ok_or_else(gone)?;
        self.need_enabled()?;
        let host = host().ok_or_else(gone)?;
        let said = host.with(|parts, _| parts.widgets.choose(id, value), Some(id));
        host.say(said.ok_or_else(gone)?);
        Ok(())
    }

    fn open(&self, is_open: bool) -> Result<()> {
        let was_open = self.is_open().ok_or_else(unsupported)?;
        if was_open == is_open {
            return Ok(());
        }
        self.need_enabled()?;
        if !is_open && self.is_widget() && self.is_select() {
            // SAFETY: only a call. This is the thread that has the menu.
            return unsafe { EndMenu() };
        }
        self.press(0)
    }

    fn parent(&self) -> Result<Option<Item>> {
        Ok(match self.item {
            Item::Window => None,
            Item::Node(id) => {
                let around = self.with(|state| Some(what::parent(state, id)))?;
                Some(around.map_or(Item::Window, Item::Node))
            }
            Item::Option(id, _) => Some(Item::Node(id)),
        })
    }

    /// All that is directly in one of these
    fn inside(&self, item: Item) -> Result<Vec<Item>> {
        self.with(|state| {
            let id = match item {
                Item::Window => self.root,
                Item::Node(id) => id,
                Item::Option(..) => return Some(Vec::new()),
            };
            let widget = state.scene.widget(id);
            if let Some(widget) = widget.filter(|w| !is_container(&w.name)) {
                let is_group = kind(state, state.scene.get(id)?) == Some(Is::Group);
                let count = if is_group {
                    Props(&widget.props).choices().len()
                } else {
                    0
                };
                return Some((0..count).map(|i| Item::Option(id, i)).collect());
            }
            Some(children(state, id).into_iter().map(Item::Node).collect())
        })
    }

    /// What is next to it, or in it
    #[allow(non_upper_case_globals)]
    fn go(&self, direction: NavigateDirection) -> Result<Option<Item>> {
        let parent = self.parent()?;
        let sibling = |is_next: bool| -> Result<Option<Item>> {
            let Some(parent) = parent else {
                return Ok(None);
            };
            let all = self.inside(parent)?;
            let at = all.iter().position(|item| *item == self.item);
            let next = at.and_then(|i| {
                if is_next {
                    Some(i + 1)
                } else {
                    i.checked_sub(1)
                }
            });
            Ok(next.and_then(|i| all.get(i).copied()))
        };
        Ok(match direction {
            NavigateDirection_Parent => parent,
            NavigateDirection_NextSibling => sibling(true)?,
            NavigateDirection_PreviousSibling => sibling(false)?,
            NavigateDirection_FirstChild => self.inside(self.item)?.first().copied(),
            NavigateDirection_LastChild => self.inside(self.item)?.last().copied(),
            _ => None,
        })
    }
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        let both = ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0;
        Ok(ProviderOptions(both))
    }

    #[allow(non_upper_case_globals)]
    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let what = self.what()?;
        let is_widget = self.is_widget();
        let has = match pattern {
            UIA_InvokePatternId => {
                matches!(what, Is::Button | Is::Link)
                    || what == Is::MenuItem && self.shows().is_none()
            }
            // Nobody knows of a button that isn't down whether it could stay there.
            UIA_TogglePatternId => match self.shows() {
                Some(Shows::Checked(state)) => what != Is::Button || state == ToggleState_On,
                _ => false,
            },
            UIA_RangeValuePatternId => matches!(self.shows(), Some(Shows::Number(_))),
            UIA_ValuePatternId => what.has_text_as_value() && !self.is_password(),
            UIA_SelectionPatternId => match is_widget {
                true => what == Is::Group && !self.is_container(),
                false => matches!(what, Is::List | Is::Tabs),
            },
            UIA_SelectionItemPatternId => self.is_choice(),
            UIA_ExpandCollapsePatternId => self.is_open().is_some(),
            _ => false,
        };
        match has {
            true => Ok(Provider::clone(self).into()),
            false => Err(nothing()),
        }
    }

    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let what = self.what()?;
        Ok(match property {
            UIA_NamePropertyId => VARIANT::from(self.name()?.as_str()),
            UIA_ControlTypePropertyId => VARIANT::from(what.control_type().0),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            UIA_IsEnabledPropertyId if what != Is::Window => VARIANT::from(self.is_enabled()),
            UIA_HasKeyboardFocusPropertyId if what != Is::Window => {
                let is_focused = |id| self.with(|state| Some(what::focused(state) == Some(id)));
                VARIANT::from(match self.item {
                    Item::Node(id) => is_focused(id)?,
                    _ => false,
                })
            }
            UIA_IsKeyboardFocusablePropertyId if what != Is::Window => {
                VARIANT::from(match self.item {
                    Item::Node(id) => self.with(|state| Some(what::takes_focus(state, id)))?,
                    _ => false,
                })
            }
            UIA_IsOffscreenPropertyId if what != Is::Window => {
                let is_visible =
                    self.with(|state| Some(state.scene.visible(self.node()?).is_some()));
                VARIANT::from(!is_visible?)
            }
            UIA_IsPasswordPropertyId => VARIANT::from(self.is_password()),
            UIA_IsDialogPropertyId => {
                let role = self.prop("role");
                let is_it = matches!(role.as_deref(), Some("dialog" | "alertdialog"));
                VARIANT::from(is_it || self.is_dialog())
            }
            UIA_HeadingLevelPropertyId if what == Is::Heading => {
                // Without a level, ARIA has the second one.
                let level = self.prop("aria-level").and_then(|v| v.parse::<i32>().ok());
                VARIANT::from(HeadingLevel1.0 + level.unwrap_or(2).clamp(1, 9) - 1)
            }
            UIA_ItemStatusPropertyId if what == Is::Row => self.row_text(&["badge", "count"]),
            UIA_FullDescriptionPropertyId if what == Is::Row => self.row_text(&["detail"]),
            UIA_LevelPropertyId if what == Is::Row => {
                // The first level is 1 here.
                let level = self.prop("level").and_then(|v| v.parse::<f64>().ok());
                VARIANT::from(level.unwrap_or(0.0).clamp(0.0, 100.0) as i32 + 1)
            }
            UIA_HelpTextPropertyId => match self.prop("tooltip") {
                Some(text) => VARIANT::from(text.as_str()),
                None => VARIANT::default(),
            },
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        match self.item {
            // SAFETY: only a call
            Item::Window => unsafe { UiaHostProviderFromHwnd(self.window()) },
            _ => Err(nothing()),
        }
    }
}

impl IRawElementProviderFragment_Impl for Provider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let next = self.go(direction)?.ok_or_else(nothing)?;
        Ok(self.other(next).into())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let (id, part) = match self.item {
            // Windows knows it by its handle.
            Item::Window => return Err(nothing()),
            Item::Node(id) => (id, 0),
            Item::Option(id, i) => (id, i as i32 + 1),
        };
        list(&[
            UiaAppendRuntimeId as i32,
            (id >> 32) as i32,
            id as i32,
            part,
        ])
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let Some(id) = self.node() else {
            return Ok(UiaRect::default());
        };
        let part = match self.item {
            Item::Option(_, i) => {
                let host = host().ok_or_else(gone)?;
                let all = host.with(|parts, around| parts.widgets.places(around, id), Some(id));
                all.and_then(|all| all.get(i).copied())
            }
            _ => None,
        };
        let (rect, scale) = self.with(|state| {
            let scale = state.windows.get(&self.root)?.scale;
            Some((state.scene.place(id)?.rect(), scale))
        })?;
        let mut corner = POINT::default();
        // SAFETY: the structure is ours.
        let _ = unsafe { ClientToScreen(self.window(), &mut corner) };
        let [mut x, mut y, mut w, mut h] = rect.map(|v| f64::from(v * scale));
        if let Some(part) = part {
            let [left, top, width, height] = part.map(f64::from);
            (x, y, w, h) = (x + left, y + top, width, height);
        }
        Ok(UiaRect {
            left: x + f64::from(corner.x),
            top: y + f64::from(corner.y),
            width: w,
            height: h,
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(nothing())
    }

    fn SetFocus(&self) -> Result<()> {
        // Windows does that for the window itself.
        let Some(node) = self.node() else {
            return Ok(());
        };
        if !self.with(|state| Some(what::takes_focus(state, node)))? {
            return Err(unsupported());
        }
        host().ok_or_else(gone)?.input(Input::TakeFocus { node });
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.other(Item::Window).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Provider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: the structure is ours.
        let _ = unsafe { ScreenToClient(self.window(), &mut at) };
        let found = self.with(|state| {
            let scale = state.windows.get(&self.root)?.scale;
            let (x, y) = (at.x as f32 / scale, at.y as f32 / scale);
            let id = state.scene.at(self.root, x, y);
            Some(id.and_then(|id| what::item_of(state, id)))
        })?;
        Ok(self.other(found.map_or(Item::Window, Item::Node)).into())
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let focused = self.with(|state| {
            let id = what::focused(state)?;
            (state.scene.window_of(id) == Some(self.root)).then_some(id)
        });
        let id = focused.map_err(|_| nothing())?;
        Ok(self.other(Item::Node(id)).into())
    }
}

impl IInvokeProvider_Impl for Provider_Impl {
    fn Invoke(&self) -> Result<()> {
        self.press(0)
    }
}

impl IToggleProvider_Impl for Provider_Impl {
    fn Toggle(&self) -> Result<()> {
        self.press(0)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(match self.shows() {
            Some(Shows::Checked(state)) => state,
            _ => toggle_state(None),
        })
    }
}

impl IRangeValueProvider_Impl for Provider_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        if self.is_read_only()? {
            return Err(unsupported());
        }
        let (min, max) = (self.Minimum()?, self.Maximum()?);
        self.choose(value.max(min).min(max).to_string())
    }

    fn Value(&self) -> Result<f64> {
        Ok(match self.shows() {
            Some(Shows::Number(value)) => value,
            _ => 0.0,
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(self.is_read_only()?.into())
    }

    fn Maximum(&self) -> Result<f64> {
        let without = if self.what()? == Is::Stepper {
            f64::from(i32::MAX)
        } else {
            1.0
        };
        Ok(self.number("max").unwrap_or(without))
    }

    fn Minimum(&self) -> Result<f64> {
        let without = if self.what()? == Is::Stepper {
            f64::from(i32::MIN)
        } else {
            0.0
        };
        Ok(self.number("min").unwrap_or(without))
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(self.SmallChange()? * 10.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        let step = self.number("step").filter(|step| *step > 0.0);
        let without = match self.what()? {
            Is::Stepper => 1.0,
            _ => (self.Maximum()? - self.Minimum()?) / 100.0,
        };
        Ok(step.unwrap_or(without))
    }
}

impl IValueProvider_Impl for Provider_Impl {
    /// People read the label, so that is what comes, but the value is fine as well.
    fn SetValue(&self, text: &PCWSTR) -> Result<()> {
        if self.is_read_only()? {
            return Err(unsupported());
        }
        // SAFETY: it is a text that ends with a zero.
        let text = unsafe { text.to_string() }.map_err(|_| unsupported())?;
        let choices = self.choices()?;
        let is_it = |(value, label): &&(String, String)| *label == text || *value == text;
        let (value, _) = choices.iter().find(is_it).ok_or_else(unsupported)?;
        self.choose(value.clone())
    }

    fn Value(&self) -> Result<BSTR> {
        if !self.is_widget() {
            if self.is_password() {
                return Err(unsupported());
            }
            let text = self.with(|state| Some(what::text_in(state, self.node()?)))?;
            return Ok(BSTR::from(text.as_str()));
        }
        let value = self.value();
        let choices = self.choices()?;
        let chosen = choices.iter().find(|(own, _)| Some(own) == value.as_ref());
        Ok(BSTR::from(chosen.map_or("", |(_, label)| label.as_str())))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(self.is_read_only()?.into())
    }
}

impl ISelectionProvider_Impl for Provider_Impl {
    /// Each option says itself whether it is chosen.
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        Err(nothing())
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok(self.value().is_some().into())
    }
}

impl ISelectionItemProvider_Impl for Provider_Impl {
    fn Select(&self) -> Result<()> {
        match self.item {
            Item::Option(_, i) => self.press(i),
            Item::Node(_) => self.press(0),
            Item::Window => Err(unsupported()),
        }
    }

    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(unsupported())
    }

    fn IsSelected(&self) -> Result<BOOL> {
        let is_selected = match (self.item, self.shows()) {
            (Item::Option(_, i), Some(Shows::Chosen(chosen))) => chosen == i,
            (Item::Node(_), Some(Shows::Selected(is_selected))) => is_selected,
            _ => false,
        };
        Ok(is_selected.into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let around = self.parent()?.ok_or_else(nothing)?;
        Ok(self.other(around).into())
    }
}

impl IExpandCollapseProvider_Impl for Provider_Impl {
    /// Without waiting for the menu, which stays until someone has chosen something
    fn Expand(&self) -> Result<()> {
        self.open(true)
    }

    fn Collapse(&self) -> Result<()> {
        self.open(false)
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        Ok(expanded(self.is_open() == Some(true)))
    }
}
