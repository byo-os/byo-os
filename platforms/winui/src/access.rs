//! What screen readers get to know of what we draw. The grid that is around the content of a window says what is in it: peers of ours
//! for what is drawn, and between them those of the controls of WinUI, in the order in which all of it is drawn. What each thing is and
//! can do is in `what.rs` of the host for Win32.
//!
//! Screen readers ask from the loop of the windows, but also while we call XAML. What is borrowed then is as good as gone for them, and
//! they ask again. We only say that something has changed at the end of a step.

use std::cell::{Ref, RefCell};
use std::collections::{HashMap, HashSet};

use byo_compositor::engine::{Input, NodeId, Typing, Widget};
use byo_host_win32::access::what::{self, Is, Seen, Shows};
use byo_host_win32::scene::Scene;
use byo_winui_bindings::*;
use windows::Win32::UI::Accessibility::{
    UIA_E_ELEMENTNOTAVAILABLE, UIA_E_ELEMENTNOTENABLED, UIA_E_NOTSUPPORTED,
};
use windows_collections::{IIterable, IVector, IVectorView};
use windows_core::{
    Array, ComObjectInterface, Error, HRESULT, HSTRING, IInspectable, Interface, Ref as Given,
    Result, implement_decl,
};

use crate::host::{Host, host};
use crate::values::{in_content, in_pixels};
use crate::widgets::takes_pointers;
use crate::xaml::{OrSay, Xaml, text};

/// The grid around the content of a window
pub struct Area(pub NodeId);
implement_decl! { #[compose] impl Area as pub Area_Impl: [IUIElementOverrides] }

/// A window, or something that is drawn in it
struct Peer {
    window: NodeId,
    /// None for the window
    node: Option<NodeId>,
}
implement_decl! {
    #[compose]
    impl Peer as Peer_Impl: [
        IAutomationPeerOverrides,
        IInvokeProvider,
        IToggleProvider,
        IRangeValueProvider,
        IValueProvider,
        ISelectionProvider,
        ISelectionItemProvider,
        IExpandCollapseProvider,
    ]
}

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn unsupported() -> Error {
    Error::from_hresult(HRESULT(UIA_E_NOTSUPPORTED as i32))
}

/// Without an error, but there is nothing.
fn nothing() -> Error {
    Error::empty()
}

/// How the class that one of ours is derived from does something
macro_rules! base {
    ($outer:ident: $interface:ident) => {
        impl $outer {
            fn base(&self) -> Result<$interface> {
                let mut found = std::ptr::null_mut();
                // SAFETY: nothing of ours is offered, so this is that of the inner object, which lives as long as this one.
                unsafe {
                    self.__com
                        .query_interface::<IInspectable>(
                            &$interface::IID,
                            &mut found,
                            false,
                            None,
                            |_| None,
                        )
                        .ok()?;
                    Ok($interface::from_raw(found))
                }
            }
        }
    };
}
base!(Area_Impl: IUIElementOverrides);
base!(Peer_Impl: IAutomationPeerOverrides);

impl IUIElementOverrides_Impl for Area_Impl {
    fn OnCreateAutomationPeer(&self) -> Result<AutomationPeer> {
        let host = host().ok_or_else(nothing)?;
        // Before the window is known, and after that, there is none, which is no error for XAML.
        host.peer_of_window(self.0).map_err(|_| nothing())
    }

    fn OnDisconnectVisualChildren(&self) -> Result<()> {
        self.base()?.OnDisconnectVisualChildren()
    }

    fn FindSubElementsForTouchTargeting(
        &self,
        point: &Point,
        around: &Rect,
    ) -> Result<IIterable<IIterable<Point>>> {
        self.base()?
            .FindSubElementsForTouchTargeting(*point, *around)
    }

    fn GetChildrenInTabFocusOrder(&self) -> Result<IIterable<DependencyObject>> {
        self.base()?.GetChildrenInTabFocusOrder()
    }

    fn OnKeyboardAcceleratorInvoked(
        &self,
        args: Given<KeyboardAcceleratorInvokedEventArgs>,
    ) -> Result<()> {
        self.base()?.OnKeyboardAcceleratorInvoked(args.as_ref())
    }

    fn OnProcessKeyboardAccelerators(
        &self,
        args: Given<ProcessKeyboardAcceleratorEventArgs>,
    ) -> Result<()> {
        self.base()?.OnProcessKeyboardAccelerators(args.as_ref())
    }

    fn OnBringIntoViewRequested(&self, args: Given<BringIntoViewRequestedEventArgs>) -> Result<()> {
        self.base()?.OnBringIntoViewRequested(args.as_ref())
    }

    fn PopulatePropertyInfoOverride(
        &self,
        name: &HSTRING,
        info: Given<AnimationPropertyInfo>,
    ) -> Result<()> {
        self.base()?
            .PopulatePropertyInfoOverride(&name.to_string_lossy(), info.as_ref())
    }
}

/// What is known about the scene now
pub struct Known<'a> {
    scene: Ref<'a, Scene>,
    typing: Ref<'a, Typing>,
}

impl Seen for Known<'_> {
    fn scene(&self) -> &Scene {
        &self.scene
    }

    fn typing(&self) -> &Typing {
        &self.typing
    }

    /// Controls have peers of their own, which know better.
    fn value<'a>(&'a self, _id: NodeId, widget: &'a Widget) -> Option<&'a str> {
        widget.props.get("value").map(String::as_str)
    }
}

/// Whether a control of WinUI says itself what it is
fn is_control(scene: &Scene, id: NodeId) -> bool {
    scene.widget(id).is_some_and(|w| takes_pointers(&w.name))
}

/// What screen readers can hear about something
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    shows: Option<Shows>,
    name: String,
    value: Option<String>,
}

/// What screen readers know already
#[derive(Default)]
struct Told {
    is_heard: bool,
    /// The window that is active, and what has the focus in it
    focused: Option<(NodeId, NodeId)>,
    typing: Option<NodeId>,
    said: HashMap<NodeId, Said>,
    /// What has a control now
    controls: HashSet<NodeId>,
}

/// What is different since screen readers have heard something
#[derive(Default)]
pub struct News {
    changed: HashSet<NodeId>,
    /// They have others in them than before.
    rebuilt: HashSet<NodeId>,
    removed: Vec<NodeId>,
}

impl News {
    /// An element will be there, and maybe it was there before with other children.
    pub fn put(&mut self, scene: &Scene, element: &byo_compositor::engine::Element) {
        self.changed.insert(element.id);
        let old = scene.get(element.id);
        if old.is_none_or(|old| old.children != element.children) {
            self.rebuilt.insert(element.id);
        }
    }

    pub fn remove(&mut self, id: NodeId) {
        self.changed.remove(&id);
        self.rebuilt.remove(&id);
        self.removed.push(id);
    }
}

#[derive(Default)]
pub struct Peers {
    /// The grid of each window, which all peers belong to, as XAML finds the window with it
    owners: RefCell<HashMap<NodeId, FrameworkElement>>,
    windows: RefCell<HashMap<NodeId, AutomationPeer>>,
    nodes: RefCell<HashMap<NodeId, AutomationPeer>>,
    told: RefCell<Told>,
    pub news: RefCell<News>,
    /// Windows that have just come. What has the focus there has to point to us once they are shown.
    opened: RefCell<HashSet<NodeId>>,
}

impl Peers {
    pub fn opened(&self, window: NodeId, grid: &Grid) -> Result<()> {
        self.owners.borrow_mut().insert(window, grid.cast()?);
        self.opened.borrow_mut().insert(window);
        Ok(())
    }

    pub fn closed(&self, window: NodeId) {
        // XAML may call us when the last one lets go of them, so nothing is borrowed then.
        self.opened.borrow_mut().remove(&window);
        let owner = self.owners.borrow_mut().remove(&window);
        let peer = self.windows.borrow_mut().remove(&window);
        drop((owner, peer));
    }

    fn forget(&self, nodes: &[NodeId]) {
        let gone: Vec<AutomationPeer> = {
            let mut all = self.nodes.borrow_mut();
            nodes.iter().filter_map(|id| all.remove(id)).collect()
        };
        drop(gone);
    }

    fn make(&self, window: NodeId, node: Option<NodeId>) -> Result<AutomationPeer> {
        let owner = self.owners.try_borrow().map_err(|_| gone())?;
        let owner = owner.get(&window).cloned().ok_or_else(gone)?;
        let peer = Peer { window, node };
        FrameworkElementAutomationPeer::CreateInstanceWithOwner_compose(&owner, peer)?.cast()
    }
}

/// The peers of an element, or of what is in it if it has none itself
fn peers_in(element: &UIElement, all: &mut Vec<AutomationPeer>) -> Result<()> {
    if element.ui()?.Visibility()? != Visibility::Visible {
        return Ok(());
    }
    if let Ok(peer) = FrameworkElementAutomationPeer::CreatePeerForElement(element) {
        all.push(peer);
        return Ok(());
    }
    for i in 0..VisualTreeHelper::GetChildrenCount(element)? {
        if let Ok(child) = VisualTreeHelper::GetChild(element, i)?.cast() {
            peers_in(&child, all)?;
        }
    }
    Ok(())
}

fn control_type(is: Is) -> AutomationControlType {
    match is {
        Is::Window => AutomationControlType::Window,
        Is::Text | Is::Heading => AutomationControlType::Text,
        Is::Image => AutomationControlType::Image,
        Is::Button => AutomationControlType::Button,
        Is::Link => AutomationControlType::Hyperlink,
        Is::Checkbox => AutomationControlType::CheckBox,
        Is::Radio => AutomationControlType::RadioButton,
        Is::Group => AutomationControlType::Group,
        Is::Field => AutomationControlType::Edit,
        Is::List => AutomationControlType::List,
        Is::Item => AutomationControlType::ListItem,
        Is::Menu => AutomationControlType::Menu,
        Is::MenuBar => AutomationControlType::MenuBar,
        Is::MenuItem => AutomationControlType::MenuItem,
        Is::Progress => AutomationControlType::ProgressBar,
        Is::ScrollBar => AutomationControlType::ScrollBar,
        Is::Select => AutomationControlType::ComboBox,
        Is::Separator => AutomationControlType::Separator,
        Is::Slider => AutomationControlType::Slider,
        Is::Stepper => AutomationControlType::Spinner,
        Is::Tab => AutomationControlType::TabItem,
        Is::Tabs => AutomationControlType::Tab,
        Is::Toolbar => AutomationControlType::ToolBar,
        Is::Row => AutomationControlType::TreeItem,
    }
}

fn expanded(is_open: bool) -> ExpandCollapseState {
    match is_open {
        true => ExpandCollapseState::Expanded,
        false => ExpandCollapseState::Collapsed,
    }
}

/// Whether it has a menu or so, and that is open
fn is_open(known: &Known, id: NodeId) -> Option<bool> {
    match what::shows(known, id) {
        Some(Shows::Expanded(is_open)) => Some(is_open),
        _ if known.scene.widget(id).is_some() => None,
        _ => what::is_open(known, id),
    }
}

fn said(known: &Known, id: NodeId) -> Option<Said> {
    let is = what::kind(known, known.scene.get(id)?)?;
    let has_value = is.has_text_as_value() && !what::is_password(known, id);
    Some(Said {
        shows: what::shows(known, id),
        name: what::name(known, id).unwrap_or_default(),
        value: has_value.then(|| what::text_in(known, id)),
    })
}

impl Host {
    /// Only what calls XAML has the scene for itself, and that never lasts.
    pub fn known(&self) -> Result<Known<'_>> {
        Ok(Known {
            scene: self.scene.try_borrow().map_err(|_| gone())?,
            typing: self.writing.typing().ok_or_else(gone)?,
        })
    }

    /// It is the same one for as long as the window is there.
    fn peer_of_window(&self, window: NodeId) -> Result<AutomationPeer> {
        let all = self.peers.windows.try_borrow().map_err(|_| gone())?;
        if let Some(peer) = all.get(&window) {
            return Ok(peer.clone());
        }
        drop(all);
        let peer = self.peers.make(window, None)?;
        let mut all = self.peers.windows.try_borrow_mut().map_err(|_| gone())?;
        all.insert(window, peer.clone());
        Ok(peer)
    }

    /// The peer of something that we draw
    fn peer_of_node(&self, id: NodeId) -> Result<AutomationPeer> {
        let all = self.peers.nodes.try_borrow().map_err(|_| gone())?;
        if let Some(peer) = all.get(&id) {
            return Ok(peer.clone());
        }
        drop(all);
        let window = self.known()?.scene.window_of(id).ok_or_else(gone)?;
        // The first one that there is counts as that of the grid.
        self.peer_of_window(window)?;
        let peer = self.peers.make(window, Some(id))?;
        let mut all = self.peers.nodes.try_borrow_mut().map_err(|_| gone())?;
        all.insert(id, peer.clone());
        Ok(peer)
    }

    /// The peer of what something is in
    fn peer_around(&self, window: NodeId, id: NodeId) -> Result<AutomationPeer> {
        let around = what::parent(&self.known()?, id);
        match around {
            Some(id) => self.peer_of_node(id),
            None => self.peer_of_window(window),
        }
    }

    /// Those that stand for one element. A control can have several, such as the field and the arrows of a stepper.
    fn peers_of(&self, window: NodeId, id: NodeId) -> Result<Vec<AutomationPeer>> {
        let control = {
            let windows = self.windows.try_borrow().map_err(|_| gone())?;
            let is_control = is_control(&self.known()?.scene, id);
            let view = windows.get(&window).map(|w| &w.view);
            let native = view.filter(|_| is_control).and_then(|v| v.native(id));
            native.map(|native| native.element()).transpose()?
        };
        let mut all = Vec::new();
        if let Some(control) = control {
            peers_in(&control, &mut all)?;
        }
        // Those that nobody sees have no control.
        if all.is_empty() {
            all.push(self.peer_of_node(id)?);
        }
        Ok(all)
    }

    fn peers_inside(&self, window: NodeId, node: Option<NodeId>) -> Result<Vec<AutomationPeer>> {
        let mut all = Vec::new();
        if node.is_none() {
            let above = {
                let windows = self.windows.try_borrow().map_err(|_| gone())?;
                windows.get(&window).ok_or_else(gone)?.holder.above()?
            };
            for element in above {
                peers_in(&element, &mut all)?;
            }
        }
        let children = what::children(&self.known()?, node.unwrap_or(window));
        for id in children {
            all.extend(self.peers_of(window, id)?);
        }
        Ok(all)
    }

    /// Keys go to the content of a window, and letters to the field for input methods. For screen readers, both are the window, which
    /// knows what really has the focus.
    fn point_to_window(&self, window: NodeId) -> Result<()> {
        let peer = self.peer_of_window(window)?;
        let elements = {
            let windows = self.windows.borrow();
            let window = windows.get(&window).ok_or_else(gone)?;
            [window.view.root.element()?, window.holder.writer.element()?]
        };
        for element in elements {
            FrameworkElementAutomationPeer::CreatePeerForElement(&element)?
                .cast::<IAutomationPeer>()?
                .SetEventsSource(&peer)?;
        }
        Ok(())
    }

    /// A control looks for the one next to it in what it is in. XAML would take the nearest element with a peer for that.
    fn adopt(&self, id: NodeId) -> Result<()> {
        let window = self.known()?.scene.window_of(id).ok_or_else(gone)?;
        let around = self.peer_around(window, id)?;
        for peer in self.peers_of(window, id)? {
            peer.cast::<IAutomationPeer>()?.SetParent(&around)?;
        }
        Ok(())
    }

    /// Say where the focus is, and what is different. This is the end of a step, so nothing is borrowed, and XAML doesn't draw.
    pub fn tell_readers(&self) {
        let news = self.peers.news.take();
        self.peers.forget(&news.removed);
        let shown: Vec<NodeId> = {
            let windows = self.windows.borrow();
            let is_shown = |id: &NodeId| windows.get(id).is_some_and(|w| w.is_shown);
            let mut opened = self.peers.opened.borrow_mut();
            opened.extract_if(is_shown).collect()
        };
        for window in shown {
            self.point_to_window(window)
                .or_say("tell screen readers where the focus of a window is");
        }
        let is_heard = [
            AutomationEvents::AutomationFocusChanged,
            AutomationEvents::PropertyChanged,
            AutomationEvents::StructureChanged,
        ]
        .into_iter()
        .any(|event| AutomationPeer::ListenerExists(event).unwrap_or(false));
        if !is_heard {
            self.peers.told.take();
            return;
        }
        let said = self.tell(news);
        said.or_say("tell screen readers what is new");
    }

    fn tell(&self, mut news: News) -> Result<()> {
        let mut focused = None;
        let mut different = Vec::new();
        let mut rebuilt = HashSet::new();
        let mut adopted = Vec::new();
        {
            let known = self.known()?;
            let windows = self.windows.borrow();
            let mut told = self.peers.told.borrow_mut();
            if !told.is_heard {
                // Nobody has to hear about what was there before, but we have to know it.
                told.is_heard = true;
                news.changed.extend(self.nodes.borrow().keys());
                news.rebuilt.clear();
            }
            for id in &news.removed {
                told.said.remove(id);
            }
            // Something is a field while someone types in it.
            let typing = known.typing.node.filter(|_| known.typing.is_on);
            let before = std::mem::replace(&mut told.typing, typing);
            if before != typing {
                let around = [before, typing].into_iter().flatten();
                let around = around.filter_map(|id| known.scene.get(id)?.parent);
                news.rebuilt.extend(around);
                news.changed.extend([before, typing].into_iter().flatten());
            }
            let controls: HashSet<NodeId> =
                windows.values().flat_map(|w| w.view.natives()).collect();
            let moved = controls.symmetric_difference(&told.controls).copied();
            let moved: Vec<NodeId> = moved.filter(|id| is_control(&known.scene, *id)).collect();
            news.rebuilt
                .extend(moved.iter().filter_map(|id| known.scene.get(*id)?.parent));
            adopted.extend(moved.into_iter().filter(|id| controls.contains(id)));
            told.controls = controls;

            for id in &news.rebuilt {
                let window = known.scene.window_of(*id);
                let Some((element, window)) = known.scene.get(*id).zip(window) else {
                    continue;
                };
                let is_item = element.parent.is_some() && what::kind(&known, element).is_some();
                let item = if is_item {
                    Some(*id)
                } else {
                    what::parent(&known, *id)
                };
                rebuilt.insert((window, item));
            }
            // The text in something can be its name or value.
            let items = news
                .changed
                .iter()
                .filter_map(|id| what::item_of(&known, *id));
            let items: HashSet<NodeId> = items.collect();
            for id in items
                .into_iter()
                .filter(|id| !is_control(&known.scene, *id))
            {
                let Some(new) = said(&known, id) else {
                    told.said.remove(&id);
                    continue;
                };
                let old = told.said.insert(id, new.clone());
                if let Some(old) = old.filter(|old| *old != new) {
                    different.push((id, old, new));
                }
            }
            let now = self.active.get().zip(what::focused(&known));
            let now = now.filter(|(window, id)| known.scene.window_of(*id) == Some(*window));
            if now != told.focused {
                told.focused = now;
                // XAML says it of its own controls.
                focused = now.filter(|(_, id)| !is_control(&known.scene, *id));
            }
        }
        for id in adopted {
            self.adopt(id)
                .or_say("tell screen readers what a control is in");
        }
        for (window, item) in rebuilt {
            let peer = match item {
                Some(id) => self.peer_of_node(id),
                None => self.peer_of_window(window),
            };
            peer.and_then(|peer| {
                peer.cast::<IAutomationPeer>()?.RaiseStructureChangedEvent(
                    AutomationStructureChangeType::ChildrenInvalidated,
                    None::<&AutomationPeer>,
                )
            })
            .or_say("tell screen readers what is in something");
        }
        for (id, old, new) in different {
            self.peer_of_node(id)
                .and_then(|peer| raise_changes(&peer.cast()?, &old, &new))
                .or_say("tell screen readers what something shows");
        }
        if let Some((window, id)) = focused {
            // XAML can have made other peers in the meantime.
            self.point_to_window(window)?;
            let peer = self.peer_of_node(id)?.cast::<IAutomationPeer>()?;
            peer.RaiseAutomationEvent(AutomationEvents::AutomationFocusChanged)?;
        }
        Ok(())
    }
}

fn raise_changes(peer: &IAutomationPeer, old: &Said, new: &Said) -> Result<()> {
    if old.name != new.name {
        let property = AutomationElementIdentifiers::NameProperty()?;
        peer.RaisePropertyChangedEvent(&property, &text(&old.name)?, &text(&new.name)?)?;
    }
    if let (Some(old), Some(new)) = (&old.value, &new.value)
        && old != new
    {
        let property = ValuePatternIdentifiers::ValueProperty()?;
        peer.RaisePropertyChangedEvent(&property, &text(old)?, &text(new)?)?;
    }
    if old.shows == new.shows {
        return Ok(());
    }
    match (old.shows, new.shows) {
        (_, Some(Shows::Selected(true))) => {
            peer.RaiseAutomationEvent(AutomationEvents::SelectionItemPatternOnElementSelected)
        }
        (Some(Shows::Checked(old)), Some(Shows::Checked(new))) => peer.RaisePropertyChangedEvent(
            &TogglePatternIdentifiers::ToggleStateProperty()?,
            &PropertyValue::CreateInt32(old.0)?,
            &PropertyValue::CreateInt32(new.0)?,
        ),
        (Some(Shows::Expanded(old)), Some(Shows::Expanded(new))) => peer.RaisePropertyChangedEvent(
            &ExpandCollapsePatternIdentifiers::ExpandCollapseStateProperty()?,
            &PropertyValue::CreateInt32(expanded(old).0)?,
            &PropertyValue::CreateInt32(expanded(new).0)?,
        ),
        (Some(Shows::Number(old)), Some(Shows::Number(new))) => peer.RaisePropertyChangedEvent(
            &RangeValuePatternIdentifiers::ValueProperty()?,
            &PropertyValue::CreateDouble(old)?,
            &PropertyValue::CreateDouble(new)?,
        ),
        _ => Ok(()),
    }
}

impl Peer {
    fn node(&self) -> Result<NodeId> {
        self.node.ok_or_else(unsupported)
    }

    fn with<T>(&self, then: impl FnOnce(&Known, NodeId) -> Option<T>) -> Result<T> {
        let known = host().ok_or_else(gone)?.known()?;
        then(&known, self.node()?).ok_or_else(gone)
    }

    fn what(&self) -> Result<Is> {
        self.with(|known, id| what::kind(known, known.scene.get(id)?))
    }

    fn shows(&self) -> Option<Shows> {
        self.with(|known, id| what::shows(known, id)).ok()
    }

    /// The title of the window of a dialog
    fn dialog(&self) -> Option<String> {
        let windows = host()?.windows.try_borrow().ok()?;
        let state = &windows.get(&self.window)?.state;
        let is_dialog = self.node.is_none() && state.parent.is_some();
        is_dialog.then(|| state.title.clone())
    }

    /// How large the pixels of the window are, and how much is above its content
    fn scale(&self) -> Result<(f32, i32)> {
        let windows = host().ok_or_else(gone)?.windows.try_borrow();
        let windows = windows.map_err(|_| gone())?;
        let window = windows.get(&self.window).ok_or_else(gone)?;
        Ok((window.scale, window.above()))
    }

    fn rect(&self) -> Result<Rect> {
        let rect = self.with(|known, id| Some(known.scene.place(id)?.rect()))?;
        let (scale, above) = self.scale()?;
        let [x, y, width, height] = in_pixels(rect, scale, above);
        Ok(Rect {
            x,
            y,
            width,
            height,
        })
    }

    /// What we draw only knows pointers, so one presses its middle.
    fn press(&self) -> Result<()> {
        let id = self.node()?;
        if !self.with(|known, id| Some(what::is_enabled(known, id)))? {
            return Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        let window = self.window;
        let at = self.with(|known, _| Some(what::middle(&known.scene, window, id)))?;
        let (x, y) = at.ok_or_else(unsupported)?;
        let host = host().ok_or_else(gone)?;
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

    fn open(&self, is_open_after: bool) -> Result<()> {
        if self.with(is_open)? == is_open_after {
            return Ok(());
        }
        self.press()
    }

    fn found_at(&self, point: &Point) -> Result<AutomationPeer> {
        let host = host().ok_or_else(gone)?;
        let (scale, above) = self.scale()?;
        let (x, y) = in_content([point.x, point.y], scale, above);
        let found = {
            let known = host.known()?;
            let front = known.scene.at(self.window, x, y);
            let found = front.and_then(|id| what::item_of(&known, id));
            eprintln!(
                "a screen reader asks what is at {} {}, so {x} {y}: {front:?} {found:?}",
                point.x, point.y
            );
            found
        };
        match found {
            Some(id) => host.peers_of(self.window, id)?.pop().ok_or_else(nothing),
            None => host.peer_of_window(self.window),
        }
    }
}

impl Peer_Impl {
    fn peer(&self) -> Result<AutomationPeer> {
        let own: windows_core::InterfaceRef<IAutomationPeerOverrides> = self.as_interface_ref();
        own.cast()
    }

    /// What others get for one of our peers in a pattern
    fn provider(&self, peer: &AutomationPeer) -> Result<IRawElementProviderSimple> {
        let own = self.peer()?.cast::<IAutomationPeerProtected>()?;
        own.ProviderFromPeer(peer)
    }
}

impl IAutomationPeerOverrides_Impl for Peer_Impl {
    fn GetPatternCore(&self, pattern: PatternInterface) -> Result<IInspectable> {
        if self.node.is_none() {
            return self.base()?.GetPatternCore(pattern);
        }
        let what = self.what()?;
        let shows = self.shows();
        let has = match pattern {
            PatternInterface::Invoke => what::can_invoke(what, shows),
            PatternInterface::Toggle => what::can_toggle(what, shows),
            PatternInterface::RangeValue => matches!(shows, Some(Shows::Number(_))),
            PatternInterface::Value => {
                let is_password = self.with(|known, id| Some(what::is_password(known, id)))?;
                what.has_text_as_value() && !is_password
            }
            PatternInterface::Selection => matches!(what, Is::List | Is::Tabs),
            PatternInterface::SelectionItem => matches!(shows, Some(Shows::Selected(_))),
            PatternInterface::ExpandCollapse => self.with(is_open).is_ok(),
            _ => false,
        };
        match has {
            true => self.peer()?.cast(),
            false => Err(nothing()),
        }
    }

    fn GetAcceleratorKeyCore(&self) -> Result<HSTRING> {
        Ok(self.base()?.GetAcceleratorKeyCore()?.into())
    }

    fn GetAccessKeyCore(&self) -> Result<HSTRING> {
        Ok(self.base()?.GetAccessKeyCore()?.into())
    }

    fn GetAutomationControlTypeCore(&self) -> Result<AutomationControlType> {
        Ok(match self.node {
            Some(_) => control_type(self.what()?),
            None if self.dialog().is_some() => AutomationControlType::Window,
            None => AutomationControlType::Pane,
        })
    }

    /// The ID of its object, for tests and so on
    fn GetAutomationIdCore(&self) -> Result<HSTRING> {
        if self.node.is_none() {
            return Ok(HSTRING::new());
        }
        let name = self.with(|known, id| Some(known.scene.get(id)?.name.clone()))?;
        Ok(name.unwrap_or_default().into())
    }

    fn GetBoundingRectangleCore(&self) -> Result<Rect> {
        match self.node {
            Some(_) => self.rect(),
            None => self.base()?.GetBoundingRectangleCore(),
        }
    }

    fn GetChildrenCore(&self) -> Result<IVector<AutomationPeer>> {
        let host = host().ok_or_else(gone)?;
        let all = host.peers_inside(self.window, self.node)?;
        let all: Vec<Option<AutomationPeer>> = all.into_iter().map(Some).collect();
        Ok(all.into())
    }

    fn NavigateCore(&self, direction: AutomationNavigationDirection) -> Result<IInspectable> {
        if let Some(id) = self.node {
            // Otherwise, XAML takes what is around the grid for that, as long as nobody has asked for what is in ours.
            let around = host().ok_or_else(gone)?.peer_around(self.window, id)?;
            self.peer()?.cast::<IAutomationPeer>()?.SetParent(&around)?;
        }
        self.base()?.NavigateCore(direction)
    }

    fn GetClassNameCore(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn GetClickablePointCore(&self) -> Result<Point> {
        if self.node.is_none() {
            return self.base()?.GetClickablePointCore();
        }
        let window = self.window;
        let middle = self.with(|known, id| Some(what::middle(&known.scene, window, id)))?;
        if let Some((x, y)) = middle {
            let (scale, above) = self.scale()?;
            let [x, y, ..] = in_pixels([x, y, 0.0, 0.0], scale, above);
            return Ok(Point { x, y });
        }
        let Rect {
            x,
            y,
            width,
            height,
        } = self.rect()?;
        Ok(Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        })
    }

    fn GetHelpTextCore(&self) -> Result<HSTRING> {
        if self.node.is_none() {
            return Ok(HSTRING::new());
        }
        self.with(|known, id| Some(what::prop(known, id, "tooltip").unwrap_or_default().into()))
    }

    fn GetItemStatusCore(&self) -> Result<HSTRING> {
        if self.node.is_none() || self.what()? != Is::Row {
            return Ok(HSTRING::new());
        }
        self.with(|known, id| {
            let status = what::row_text(known, id, &["badge", "count"]);
            Some(status.unwrap_or_default().into())
        })
    }

    fn GetItemTypeCore(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn GetLabeledByCore(&self) -> Result<AutomationPeer> {
        Err(nothing())
    }

    /// Windows has words for what we say that it is.
    fn GetLocalizedControlTypeCore(&self) -> Result<HSTRING> {
        Ok(self.base()?.GetLocalizedControlTypeCore()?.into())
    }

    fn GetNameCore(&self) -> Result<HSTRING> {
        if self.node.is_none() {
            return Ok(self.dialog().unwrap_or_default().into());
        }
        self.with(|known, id| what::name(known, id).map(HSTRING::from))
    }

    fn GetOrientationCore(&self) -> Result<AutomationOrientation> {
        self.base()?.GetOrientationCore()
    }

    fn HasKeyboardFocusCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return Ok(false);
        }
        let is_active = host().is_some_and(|host| host.active.get() == Some(self.window));
        self.with(|known, id| Some(is_active && what::focused(known) == Some(id)))
    }

    /// A window is only around its content, which Windows says already.
    fn IsContentElementCore(&self) -> Result<bool> {
        Ok(self.node.is_some() || self.dialog().is_some())
    }

    fn IsControlElementCore(&self) -> Result<bool> {
        self.IsContentElementCore()
    }

    fn IsEnabledCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return Ok(true);
        }
        self.with(|known, id| Some(what::is_enabled(known, id)))
    }

    fn IsKeyboardFocusableCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return Ok(false);
        }
        self.with(|known, id| Some(what::takes_focus(known, id)))
    }

    fn IsOffscreenCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return self.base()?.IsOffscreenCore();
        }
        self.with(|known, id| Some(known.scene.visible(id).is_none()))
    }

    fn IsPasswordCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return Ok(false);
        }
        self.with(|known, id| Some(what::is_password(known, id)))
    }

    fn IsRequiredForFormCore(&self) -> Result<bool> {
        Ok(false)
    }

    fn SetFocusCore(&self) -> Result<()> {
        let Some(node) = self.node else {
            return self.base()?.SetFocusCore();
        };
        if !self.with(|known, id| Some(what::takes_focus(known, id)))? {
            return Err(unsupported());
        }
        host().ok_or_else(gone)?.input(Input::TakeFocus { node });
        Ok(())
    }

    fn GetPeerFromPointCore(&self, point: &Point) -> Result<AutomationPeer> {
        self.found_at(point)
    }

    fn GetElementFromPointCore(&self, point: &Point) -> Result<IInspectable> {
        self.found_at(point)?.cast()
    }

    fn GetFocusedElementCore(&self) -> Result<IInspectable> {
        let host = host().ok_or_else(gone)?;
        let focused = {
            let known = host.known()?;
            let focused = what::focused(&known);
            focused.filter(|id| known.scene.window_of(*id) == Some(self.window))
        };
        match focused {
            Some(id) => host.peer_of_node(id)?.cast(),
            None => self.peer()?.cast(),
        }
    }

    fn GetLiveSettingCore(&self) -> Result<AutomationLiveSetting> {
        self.base()?.GetLiveSettingCore()
    }

    fn ShowContextMenuCore(&self) -> Result<()> {
        self.base()?.ShowContextMenuCore()
    }

    fn GetControlledPeersCore(&self) -> Result<IVectorView<AutomationPeer>> {
        Err(nothing())
    }

    fn GetAnnotationsCore(&self) -> Result<IVector<AutomationPeerAnnotation>> {
        Err(nothing())
    }

    fn GetPositionInSetCore(&self) -> Result<i32> {
        self.base()?.GetPositionInSetCore()
    }

    fn GetSizeOfSetCore(&self) -> Result<i32> {
        self.base()?.GetSizeOfSetCore()
    }

    fn GetLevelCore(&self) -> Result<i32> {
        if self.node.is_none() || self.what()? != Is::Row {
            return self.base()?.GetLevelCore();
        }
        self.with(|known, id| Some(what::row_level(known, id)))
    }

    fn GetLandmarkTypeCore(&self) -> Result<AutomationLandmarkType> {
        self.base()?.GetLandmarkTypeCore()
    }

    fn GetLocalizedLandmarkTypeCore(&self) -> Result<HSTRING> {
        Ok(self.base()?.GetLocalizedLandmarkTypeCore()?.into())
    }

    fn IsPeripheralCore(&self) -> Result<bool> {
        Ok(false)
    }

    fn IsDataValidForFormCore(&self) -> Result<bool> {
        Ok(true)
    }

    fn GetFullDescriptionCore(&self) -> Result<HSTRING> {
        if self.node.is_none() || self.what()? != Is::Row {
            return Ok(HSTRING::new());
        }
        self.with(|known, id| {
            let detail = what::row_text(known, id, &["detail"]);
            Some(detail.unwrap_or_default().into())
        })
    }

    fn GetDescribedByCore(&self) -> Result<IIterable<AutomationPeer>> {
        Err(nothing())
    }

    fn GetFlowsToCore(&self) -> Result<IIterable<AutomationPeer>> {
        Err(nothing())
    }

    fn GetFlowsFromCore(&self) -> Result<IIterable<AutomationPeer>> {
        Err(nothing())
    }

    fn GetCultureCore(&self) -> Result<i32> {
        self.base()?.GetCultureCore()
    }

    fn GetHeadingLevelCore(&self) -> Result<AutomationHeadingLevel> {
        if self.node.is_none() || self.what()? != Is::Heading {
            return Ok(AutomationHeadingLevel::None);
        }
        // `Level1` is 1, and so on.
        self.with(|known, id| Some(AutomationHeadingLevel(what::heading_level(known, id))))
    }

    fn IsDialogCore(&self) -> Result<bool> {
        if self.node.is_none() {
            return Ok(self.dialog().is_some());
        }
        self.with(|known, id| Some(what::is_dialog(known, id)))
    }
}

impl IInvokeProvider_Impl for Peer_Impl {
    fn Invoke(&self) -> Result<()> {
        self.press()
    }
}

impl IToggleProvider_Impl for Peer_Impl {
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(match self.shows() {
            // Both have the same numbers.
            Some(Shows::Checked(state)) => ToggleState(state.0),
            _ => ToggleState::Off,
        })
    }

    fn Toggle(&self) -> Result<()> {
        self.press()
    }
}

/// What we draw has nothing that would take a value.
impl IRangeValueProvider_Impl for Peer_Impl {
    fn IsReadOnly(&self) -> Result<bool> {
        Ok(true)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(self.SmallChange()? * 10.0)
    }

    fn Maximum(&self) -> Result<f64> {
        let what = self.what()?;
        self.with(|known, id| Some(what::range(known, id, what)[1]))
    }

    fn Minimum(&self) -> Result<f64> {
        let what = self.what()?;
        self.with(|known, id| Some(what::range(known, id, what)[0]))
    }

    fn SmallChange(&self) -> Result<f64> {
        let what = self.what()?;
        self.with(|known, id| Some(what::range(known, id, what)[2]))
    }

    fn Value(&self) -> Result<f64> {
        Ok(match self.shows() {
            Some(Shows::Number(value)) => value,
            _ => 0.0,
        })
    }

    fn SetValue(&self, _: f64) -> Result<()> {
        Err(unsupported())
    }
}

impl IValueProvider_Impl for Peer_Impl {
    fn IsReadOnly(&self) -> Result<bool> {
        Ok(true)
    }

    fn Value(&self) -> Result<HSTRING> {
        if self.with(|known, id| Some(what::is_password(known, id)))? {
            return Err(unsupported());
        }
        self.with(|known, id| Some(what::text_in(known, id).into()))
    }

    fn SetValue(&self, _: &HSTRING) -> Result<()> {
        Err(unsupported())
    }
}

impl ISelectionProvider_Impl for Peer_Impl {
    fn CanSelectMultiple(&self) -> Result<bool> {
        self.with(|known, id| {
            let many = what::prop(known, id, "aria-multiselectable");
            Some(many == Some("true"))
        })
    }

    fn IsSelectionRequired(&self) -> Result<bool> {
        Ok(false)
    }

    fn GetSelection(&self) -> Result<Array<IRawElementProviderSimple>> {
        let chosen = self.with(|known, id| {
            let all = what::children(known, id).into_iter();
            let is_chosen = |id: &NodeId| what::shows(known, *id) == Some(Shows::Selected(true));
            Some(all.filter(is_chosen).collect::<Vec<NodeId>>())
        })?;
        let host = host().ok_or_else(gone)?;
        let all = chosen.into_iter().map(|id| {
            let peer = host.peer_of_node(id)?;
            self.provider(&peer).map(Some)
        });
        let all: Vec<Option<IRawElementProviderSimple>> = all.collect::<Result<_>>()?;
        Ok(Array::from_slice(&all))
    }
}

impl ISelectionItemProvider_Impl for Peer_Impl {
    fn IsSelected(&self) -> Result<bool> {
        Ok(self.shows() == Some(Shows::Selected(true)))
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let around = self.with(|known, id| {
            let around = what::parent(known, id)?;
            let is = what::kind(known, known.scene.get(around)?)?;
            matches!(is, Is::List | Is::Tabs).then_some(around)
        });
        let around = around.map_err(|_| nothing())?;
        let peer = host().ok_or_else(gone)?.peer_of_node(around)?;
        self.provider(&peer)
    }

    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(unsupported())
    }

    fn Select(&self) -> Result<()> {
        if self.IsSelected()? {
            return Ok(());
        }
        self.press()
    }
}

impl IExpandCollapseProvider_Impl for Peer_Impl {
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        self.with(is_open).map(expanded)
    }

    fn Collapse(&self) -> Result<()> {
        self.open(false)
    }

    fn Expand(&self) -> Result<()> {
        self.open(true)
    }
}
