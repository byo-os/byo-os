//! What is in menus and menu bars

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use byo_compositor::engine::{MenuItem, NodeId};
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_collections::IVector;
use windows_core::{EventRevoker, IInspectable, Interface, Ref, Result};

use crate::ask::letters;
use crate::host::host;
use crate::order::{Step, steps};
use crate::signs::Sign;
use crate::widgets::button::ICON;
use crate::widgets::{Env, colors, flow, tell};
use crate::xaml::{OrSay, Xaml, brush};

/// Each is another class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Separator,
    Plain,
    Check,
    Radio,
    Submenu,
    /// There is nothing in the menu, which wouldn't open then.
    Blank,
}

impl Kind {
    fn of(item: &MenuItem) -> Self {
        let props = Props(&item.props);
        match props.get("type") {
            Some("separator") => Self::Separator,
            Some("radio") => Self::Radio,
            Some("checkbox") => Self::Check,
            _ if props.has("submenu") => Self::Submenu,
            _ if props.has("checked") => Self::Check,
            _ => Self::Plain,
        }
    }
}

/// Which item it is. If anything of this is different, it has to be made again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    id: NodeId,
    kind: Kind,
    /// It destroys something. This says whether the red for that is one on something dark.
    danger: Option<bool>,
}

impl Key {
    fn of(item: &MenuItem, env: &Env) -> Self {
        let props = Props(&item.props);
        let kind = Kind::of(item);
        let can_be_red = matches!(kind, Kind::Plain | Kind::Check | Kind::Radio);
        let is_red = can_be_red && props.has("danger") && !props.has("disabled");
        Self {
            id: item.id,
            kind,
            danger: is_red.then_some(env.is_dark),
        }
    }
}

/// What a list opens from
#[derive(Clone, Copy, Debug)]
pub enum Opens {
    /// The engine knows that it is open.
    Nothing,
    Item(NodeId),
    Title {
        item: NodeId,
        window: NodeId,
    },
}

impl Opens {
    fn begins(self) {
        match self {
            Self::Nothing => {}
            Self::Item(item) => tell(item, "open-menu", Vec::new()),
            Self::Title { item, window } => {
                if let Some(on) = host() {
                    on.menu.set(Some(item));
                    // XAML is in the middle of its layout, and nothing may lose the pointer then.
                    on.later(move || {
                        if let Some(host) = host() {
                            host.leave_pointers(window);
                        }
                    });
                }
                tell(item, "open-menu", Vec::new());
            }
        }
    }

    fn ends(self) {
        if let (Self::Title { item, .. }, Some(host)) = (self, host()) {
            host.menu_closed(item);
        }
    }
}

struct Entry {
    key: Key,
    base: MenuFlyoutItemBase,
    /// What it shows now
    shown: Option<MenuItem>,
    /// Whether the app wants a mark
    is_checked: Arc<AtomicBool>,
    inside: Option<List>,
    _events: Option<EventRevoker>,
}

pub struct List {
    items: IVector<MenuFlyoutItemBase>,
    entries: Vec<Entry>,
    has_icons: bool,
    _events: [EventRevoker; 2],
}

/// Give a mark back to the app, as it decides about it. XAML has changed it already.
fn mark(item: &IInspectable, kind: Kind, is_on: bool) -> Result<()> {
    match kind {
        Kind::Radio => item.cast::<IRadioMenuFlyoutItem>()?.SetIsChecked(is_on),
        Kind::Check => item.cast::<IToggleMenuFlyoutItem>()?.SetIsChecked(is_on),
        _ => Ok(()),
    }
}

impl Entry {
    fn new(key: Key, has_icons: bool) -> Result<Self> {
        let Key { id, kind, danger } = key;
        let base: MenuFlyoutItemBase = match kind {
            Kind::Separator => MenuFlyoutSeparator::new()?.cast()?,
            Kind::Plain | Kind::Blank => MenuFlyoutItem::new()?.cast()?,
            Kind::Check => ToggleMenuFlyoutItem::new()?.cast()?,
            Kind::Radio => {
                let item = RadioMenuFlyoutItem::new()?;
                // The app says which one of a group is on, so none of ours turns others off.
                item.cast::<IRadioMenuFlyoutItem>()?
                    .SetGroupName(&format!("byo-{id}"))?;
                item.cast()?
            }
            Kind::Submenu => MenuFlyoutSubItem::new()?.cast()?,
        };
        if let Some(is_dark) = danger {
            let red = colors::red_text("MenuFlyoutItemForeground", is_dark);
            colors::recolor(&base.element()?, &red)?;
        }
        let is_checked = Arc::new(AtomicBool::new(false));
        let mut inside = None;
        let mut events = None;
        match kind {
            Kind::Separator => {}
            Kind::Blank => base.control()?.SetIsEnabled(false)?,
            Kind::Submenu => {
                let items = base.cast::<IMenuFlyoutSubItem>()?.Items()?;
                inside = Some(List::new(items, Opens::Item(id), has_icons)?);
            }
            Kind::Plain | Kind::Check | Kind::Radio => {
                let wanted = is_checked.clone();
                let pressed = move |sender: Ref<IInspectable>, _: Ref<RoutedEventArgs>| {
                    if let Some(item) = sender.as_ref() {
                        mark(item, kind, wanted.load(Ordering::Relaxed))
                            .or_say("keep the mark of a menu item");
                    }
                    tell(id, "press", Vec::new());
                };
                events = Some(base.cast::<IMenuFlyoutItem>()?.Click(pressed)?);
            }
        }
        Ok(Self {
            key,
            base,
            shown: None,
            is_checked,
            inside,
            _events: events,
        })
    }

    fn icon(props: Props, env: &Env) -> Result<Option<IconElement>> {
        let Some(sign) = props.get("icon").and_then(|icon| Sign::of(icon, env)) else {
            return Ok(None);
        };
        let icon = sign.icon(ICON, env)?;
        if let (true, Sign::Glyph(_)) = (props.has("accent"), sign) {
            let accent = brush(colors::solid(env.accent))?;
            icon.cast::<IIconElement>()?.SetForeground(&accent)?;
        }
        Ok(Some(icon))
    }

    fn set(&mut self, item: &MenuItem, env: &Env, has_icons: bool) -> Result<()> {
        self.base.framework()?.SetFlowDirection(flow(env.is_rtl))?;
        if self.shown.as_ref() == Some(item) {
            return Ok(());
        }
        let kind = self.key.kind;
        let props = Props(&item.props);
        if kind != Kind::Separator {
            self.base.control()?.SetIsEnabled(!props.has("disabled"))?;
        }
        let icon = match has_icons && kind != Kind::Separator {
            true => Self::icon(props, env)?,
            false => None,
        };
        match kind {
            Kind::Separator | Kind::Blank => {}
            Kind::Submenu => {
                let sub = self.base.cast::<IMenuFlyoutSubItem>()?;
                sub.SetText(props.label())?;
                sub.SetIcon(icon.as_ref())?;
                if let Some(inside) = &mut self.inside {
                    inside.fill(&item.items, env)?;
                }
            }
            Kind::Plain | Kind::Check | Kind::Radio => {
                let line = self.base.cast::<IMenuFlyoutItem>()?;
                line.SetText(props.label())?;
                line.SetIcon(icon.as_ref())?;
                // It only shows them. All keys go to the engine.
                line.SetKeyboardAcceleratorTextOverride(props.get("shortcut").unwrap_or_default())?;
                let is_checked = props.has("checked");
                self.is_checked.store(is_checked, Ordering::Relaxed);
                mark(&self.base.cast()?, kind, is_checked)?;
            }
        }
        self.shown = Some(item.clone());
        Ok(())
    }
}

impl List {
    pub fn new(items: IVector<MenuFlyoutItemBase>, opens: Opens, has_icons: bool) -> Result<Self> {
        // Only flyouts say that they open, and not those in others or in a bar. But what is in them does, so there is something first that
        // nobody sees, and that stays.
        let first = MenuFlyoutSeparator::new()?;
        first.ui()?.SetVisibility(Visibility::Collapsed)?;
        let framework = first.framework()?;
        let events = [
            framework.Loaded(move |_, _| opens.begins())?,
            framework.Unloaded(move |_, _| opens.ends())?,
        ];
        items.Append(&first.cast::<MenuFlyoutItemBase>()?)?;
        Ok(Self {
            items,
            entries: Vec::new(),
            has_icons,
            _events: events,
        })
    }

    /// Have exactly these in it. What was there already stays as it is, so a menu that is open doesn't move.
    pub fn fill(&mut self, wanted: &[MenuItem], env: &Env) -> Result<()> {
        let mut keys: Vec<_> = wanted.iter().map(|i| Key::of(i, env)).collect();
        if keys.is_empty() {
            keys.push(Key {
                id: 0,
                kind: Kind::Blank,
                danger: None,
            });
        }
        let now: Vec<_> = self.entries.iter().map(|entry| entry.key).collect();
        // The first one is never ours.
        let place = |at: usize| at as u32 + 1;
        for step in steps(&now, &keys) {
            match step {
                Step::Remove(at) => {
                    self.items.RemoveAt(place(at))?;
                    self.entries.remove(at);
                }
                Step::Insert(at, key) => {
                    let entry = Entry::new(key, self.has_icons)?;
                    self.items.InsertAt(place(at), &entry.base)?;
                    self.entries.insert(at, entry);
                }
                Step::Move(from, to) => {
                    self.items.RemoveAt(place(from))?;
                    let entry = self.entries.remove(from);
                    self.items.InsertAt(place(to), &entry.base)?;
                    self.entries.insert(to, entry);
                }
            }
        }
        for (entry, item) in self.entries.iter_mut().zip(wanted) {
            entry.set(item, env, self.has_icons)?;
        }
        Ok(())
    }
}

struct Title {
    id: NodeId,
    item: MenuBarItem,
    list: List,
}

/// The menus of a window
pub struct Bar {
    /// That of the menu that they all are in
    pub id: NodeId,
    window: NodeId,
    pub bar: MenuBar,
    /// What the engine has said last
    pub items: Vec<MenuItem>,
    all: Vec<Title>,
}

impl Bar {
    pub fn new(id: NodeId, window: NodeId) -> Result<Self> {
        Ok(Self {
            id,
            window,
            bar: MenuBar::new()?,
            items: Vec::new(),
            all: Vec::new(),
        })
    }

    pub fn titles(&self) -> impl Iterator<Item = NodeId> {
        self.all.iter().map(|title| title.id)
    }

    fn title(&self, id: NodeId) -> Result<Title> {
        let item = MenuBarItem::new()?;
        let opens = Opens::Title {
            item: id,
            window: self.window,
        };
        // Menus of bars have no icons in Windows.
        let list = List::new(item.Items()?, opens, false)?;
        Ok(Title { id, item, list })
    }

    /// Have exactly these in it. Returns those that have gone.
    pub fn fill(&mut self, wanted: &[MenuItem], env: &Env) -> Result<Vec<NodeId>> {
        self.bar.framework()?.SetFlowDirection(flow(env.is_rtl))?;
        let items = self.bar.Items()?;
        let now: Vec<_> = self.titles().collect();
        let keys: Vec<_> = wanted.iter().map(|item| item.id).collect();
        let mut gone = Vec::new();
        for step in steps(&now, &keys) {
            match step {
                Step::Remove(at) => {
                    items.RemoveAt(at as u32)?;
                    gone.push(self.all.remove(at).id);
                }
                Step::Insert(at, id) => {
                    let title = self.title(id)?;
                    items.InsertAt(at as u32, &title.item)?;
                    self.all.insert(at, title);
                }
                Step::Move(from, to) => {
                    items.RemoveAt(from as u32)?;
                    let title = self.all.remove(from);
                    items.InsertAt(to as u32, &title.item)?;
                    self.all.insert(to, title);
                }
            }
        }
        let letters = letters(wanted.iter().map(|item| Props(&item.props).label()));
        for ((title, item), letter) in self.all.iter_mut().zip(wanted).zip(letters) {
            let props = Props(&item.props);
            title.item.SetTitle(props.label())?;
            title.item.control()?.SetIsEnabled(!props.has("disabled"))?;
            let letter = letter.map(String::from).unwrap_or_default();
            title.item.ui()?.SetAccessKey(&letter)?;
            title.list.fill(&item.items, env)?;
        }
        Ok(gone)
    }
}
