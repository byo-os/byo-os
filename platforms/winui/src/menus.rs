//! Menus: a `MenuFlyout` for each that opens next to something, and a `MenuBar` at the top of a window
//!
//! What is in them changes in place, also while they are open. XAML only says that one has closed some time after it was told to, so
//! each stays until then.

mod list;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use byo_compositor::engine::{Input, Menu, NodeId};
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_core::{EventRevoker, Interface, Result};

use self::list::{Bar, List, Opens};
use crate::host::{Happened, Host, host};
use crate::widgets::{Env, tell};
use crate::xaml::{OrSay, Xaml};

/// Those that the platform shows
pub const TYPES: [&str; 2] = ["menu", "menu-bar"];

/// A menu that opens next to something
struct Popup {
    flyout: MenuFlyout,
    list: List,
    menu: Menu,
    /// The engine has closed it, and wants to hear nothing.
    is_over: bool,
    _events: [EventRevoker; 2],
}

#[derive(Default)]
pub struct Menus {
    popups: RefCell<HashMap<NodeId, Popup>>,
    bars: RefCell<HashMap<NodeId, Bar>>,
    /// What opens as soon as it can
    next: Cell<Option<NodeId>>,
    /// The one of `popups` that is open, or still closes
    open: Cell<Option<NodeId>>,
    /// Where someone has pressed outside of that
    pressed_at: Cell<Option<[f32; 2]>>,
    /// Whether everything in them was made for the dark, and for lines that begin at the right
    look: Cell<(bool, bool)>,
}

impl Popup {
    fn new(menu: Menu) -> Result<Self> {
        let id = menu.id;
        let flyout = MenuFlyout::new()?;
        let base = flyout.cast::<IFlyoutBase>()?;
        // It can be larger than the window.
        base.SetShouldConstrainToRootBounds(false)?;
        let events = [
            base.Closing(move |_, _| {
                if let Some(host) = host() {
                    host.menu_closes(id);
                }
            })?,
            base.Closed(move |_, _| {
                if let Some(host) = host() {
                    host.happened(Happened::MenuClosed(id));
                }
            })?,
        ];
        Ok(Self {
            list: List::new(flyout.Items()?, Opens::Nothing, true)?,
            flyout,
            menu,
            is_over: false,
            _events: events,
        })
    }

    fn fill(&mut self, env: &Env) {
        let filled = self.list.fill(&self.menu.items, env);
        filled.or_say("put something into a menu");
    }

    fn show(&self, window: &crate::window::Window, is_rtl: bool) -> Result<()> {
        let [x, y, width, height] = self.menu.at;
        let is_at_pointer = Props(&self.menu.props).has("at-pointer");
        let pointer = is_at_pointer.then(|| window.pointer()).flatten();
        if is_at_pointer || (width <= 0.0 && height <= 0.0) {
            let [x, y] = pointer.unwrap_or([x, y]);
            return self
                .flyout
                .ShowAt(&window.view.root.element()?, Point { x, y });
        }
        let base = self.flyout.cast::<IFlyoutBase>()?;
        base.SetPlacement(match is_rtl {
            true => FlyoutPlacementMode::BottomEdgeAlignedRight,
            false => FlyoutPlacementMode::BottomEdgeAlignedLeft,
        })?;
        base.ShowAt(&window.holder.anchor(self.menu.at)?)
    }

    fn hide(&self) {
        let hidden = self.flyout.cast::<IFlyoutBase>().and_then(|f| f.Hide());
        hidden.or_say("close a menu");
    }
}

/// Whether a button of a mouse is down, as Windows sees it or as the last message said
fn is_pressed() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|button| {
        let button = i32::from(button.0);
        // SAFETY: only calls. The first bit says that it is down.
        unsafe { GetKeyState(button) < 0 || GetAsyncKeyState(button) < 0 }
    })
}

impl Host {
    /// Take in what the engine says about them, when the windows are there.
    pub fn take_menus(&self, new: Vec<Menu>, gone: Vec<NodeId>) {
        for id in gone {
            self.drop_menu(id);
        }
        let env = self.env.borrow().clone();
        let look = (env.is_dark, env.is_rtl);
        if self.menus.look.replace(look) != look {
            // What we have colored needs the other red.
            for bar in self.menus.bars.borrow_mut().values_mut() {
                let items = bar.items.clone();
                bar.fill(&items, &env).or_say("color a menu bar");
            }
        }
        for menu in new {
            if menu.is_bar {
                self.put_bar(&menu, &env);
            } else {
                self.put_menu(menu, &env);
            }
        }
    }

    fn put_menu(&self, menu: Menu, env: &Env) {
        let id = menu.id;
        let mut popups = self.menus.popups.borrow_mut();
        let is_new = popups.get(&id).is_none_or(|popup| popup.is_over);
        if let Some(popup) = popups.get_mut(&id) {
            popup.menu = menu;
            popup.is_over = false;
            popup.fill(env);
        } else if let Some(mut popup) = Popup::new(menu).or_say("make a menu") {
            popup.fill(env);
            popups.insert(id, popup);
        } else {
            tell(id, "close", Vec::new());
            return;
        }
        if is_new {
            self.menus.next.set(Some(id));
        }
    }

    fn drop_menu(&self, id: NodeId) {
        if self.menus.next.get() == Some(id) {
            self.menus.next.set(None);
        }
        let mut popups = self.menus.popups.borrow_mut();
        if self.menus.open.get() != Some(id) {
            popups.remove(&id);
        } else if let Some(popup) = popups.get_mut(&id) {
            popup.is_over = true;
            popup.hide();
        }
        let mut bars = self.menus.bars.borrow_mut();
        let window = bars
            .iter()
            .find_map(|(window, bar)| (bar.id == id).then_some(*window));
        let bar = window.and_then(|window| bars.remove(&window));
        if let (Some(window), Some(bar)) = (window, bar) {
            bar.titles().for_each(|title| self.menu_closed(title));
            if let Some(window) = self.windows.borrow_mut().get_mut(&window) {
                window.set_bar(None);
            }
            self.happened(Happened::Sized(window));
        }
    }

    fn put_bar(&self, menu: &Menu, env: &Env) {
        let mut bars = self.menus.bars.borrow_mut();
        let id = menu.window;
        if bars.get(&id).is_none_or(|bar| bar.id != menu.id) {
            let Some(bar) = Bar::new(menu.id, id).or_say("make a menu bar") else {
                return;
            };
            if let Some(window) = self.windows.borrow_mut().get_mut(&id) {
                window.set_bar(Some(&bar.bar));
            }
            self.happened(Happened::Sized(id));
            bars.insert(id, bar);
        }
        if let Some(bar) = bars.get_mut(&id) {
            bar.items.clone_from(&menu.items);
            let filled = bar.fill(&menu.items, env);
            for title in filled.or_say("fill a menu bar").unwrap_or_default() {
                self.menu_closed(title);
            }
        }
    }

    /// Open the menu that waits for it, once no other one is open.
    pub fn open_menu(&self) {
        let Some(id) = self.menus.next.get() else {
            return;
        };
        let popups = self.menus.popups.borrow();
        if let Some(open) = self.menus.open.get() {
            // There is another step when that one has closed.
            if let Some(popup) = popups.get(&open) {
                popup.hide();
            }
            return;
        }
        if self.has_menu() {
            return;
        }
        let Some(popup) = popups.get(&id) else {
            self.menus.next.set(None);
            return;
        };
        let owner = popup.menu.window;
        let windows = self.windows.borrow();
        let window = windows.get(&owner);
        if window.is_some_and(|window| !window.is_shown) {
            // It comes with a step of its own.
            return;
        }
        self.menus.next.set(None);
        self.menus.pressed_at.set(None);
        self.menus.open.set(Some(id));
        // From now on, it has all pointers and keys. What has opened it may still be pressed.
        self.menu.set(Some(id));
        self.leave_pointers(owner);
        let is_rtl = self.env.borrow().is_rtl;
        let shown = window.and_then(|window| popup.show(window, is_rtl).or_say("open a menu"));
        if shown.is_none() {
            self.happened(Happened::MenuClosed(id));
        }
    }

    /// It begins to close, in the middle of what has caused that.
    fn menu_closes(&self, id: NodeId) {
        // Something in it is only chosen once the button is up again, so if it is down, that is somewhere else.
        if self.menus.open.get() != Some(id) || !is_pressed() {
            return;
        }
        let (Ok(popups), Ok(windows)) = (self.menus.popups.try_borrow(), self.windows.try_borrow())
        else {
            return;
        };
        let window = popups.get(&id).and_then(|p| windows.get(&p.menu.window));
        let at = window.and_then(|window| window.pointer().filter(|at| window.contains(*at)));
        self.menus.pressed_at.set(at);
    }

    /// It has closed, for whatever reason.
    pub fn menu_has_closed(&self, id: NodeId) {
        if self.menus.open.get() != Some(id) {
            return;
        }
        self.menus.open.set(None);
        self.menu_closed(id);
        let at = self.menus.pressed_at.take();
        let mut popups = self.menus.popups.borrow_mut();
        let Some(popup) = popups.get(&id) else {
            return;
        };
        self.look_for_pointer(popup.menu.window);
        if popup.is_over {
            popups.remove(&id);
        } else if self.menus.next.get() != Some(id) {
            let names = ["client-x".to_owned(), "client-y".to_owned()];
            let at = at.map(|at| names.into_iter().zip(at.map(|v| v.to_string())));
            tell(id, "close", at.into_iter().flatten().collect());
        }
    }

    /// The pointer could go anywhere while the engine didn't hear of it.
    pub fn look_for_pointer(&self, window: NodeId) {
        let windows = self.windows.borrow();
        let is_here = windows
            .get(&window)
            .and_then(|window| Some(window.contains(window.pointer()?)));
        if is_here == Some(false) {
            self.input(Input::Leave { window });
        }
    }

    /// Nothing says any more that a menu in this window has closed.
    pub fn close_menus_of(&self, window: NodeId) {
        let open = self.menus.open.get();
        let is_in_it = |id: &NodeId| {
            let popups = self.menus.popups.borrow();
            popups.get(id).is_some_and(|p| p.menu.window == window)
        };
        if let Some(id) = open.filter(is_in_it) {
            if let Some(popup) = self.menus.popups.borrow().get(&id) {
                popup.hide();
            }
            self.menu_has_closed(id);
        }
        if let Some(bar) = self.menus.bars.borrow_mut().remove(&window) {
            bar.titles().for_each(|title| self.menu_closed(title));
        }
    }
}
