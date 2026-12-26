//! Where windows have their menus on D-Bus: apps with GTK and Qt say it with protocols of their
//! own. We only pass it on in `window-bus` objects, and `byo-dbus` reads the menus.

use byo::Prop;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};
use wayland_protocols_plasma::appmenu::server::{
    org_kde_kwin_appmenu::{self, OrgKdeKwinAppmenu},
    org_kde_kwin_appmenu_manager::{self, OrgKdeKwinAppmenuManager},
};

use crate::content::Content;
use crate::state::State;

/// Of `gtk-shell.xml`
#[allow(
    dead_code,
    non_camel_case_types,
    unused_unsafe,
    unused_variables,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    missing_docs,
    clippy::all
)]
mod gtk {
    use smithay::reexports::wayland_server;
    use wayland_server::protocol::*;

    pub mod interfaces {
        use smithay::reexports::wayland_server;
        use wayland_server::backend as wayland_backend;
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/gtk-shell.xml");
    }
    use interfaces::*;
    wayland_scanner::generate_server_code!("protocols/gtk-shell.xml");
}

use gtk::gtk_shell1::{self, GtkShell1};
use gtk::gtk_surface1::{self, GtkSurface1};

/// Apps don't show their menu bar.
const GLOBAL_MENU_BAR: u32 = 2;

/// Nobody has a longer path.
const MOST: usize = 500;

#[derive(Default)]
pub struct MenuBars {
    shells: Vec<Weak<GtkShell1>>,
    /// The objects that say that someone shows menu bars
    shown_by: Vec<String>,
}

pub fn create_globals(display: &DisplayHandle) {
    display.create_global::<State, GtkShell1, ()>(1, ());
    display.create_global::<State, OrgKdeKwinAppmenuManager, ()>(2, ());
}

impl MenuBars {
    fn capabilities(&self) -> u32 {
        match self.shown_by.is_empty() {
            true => 0,
            false => GLOBAL_MENU_BAR,
        }
    }

    /// There is someone who shows menu bars, or not any more.
    pub fn change(&mut self, id: &str, is_there: bool) {
        let before = self.capabilities();
        self.shown_by.retain(|s| s != id);
        if is_there {
            self.shown_by.push(id.to_owned());
        }
        let now = self.capabilities();
        if now != before {
            self.shells.retain(|shell| {
                let shell = shell.upgrade().ok();
                shell.inspect(|s| s.capabilities(now)).is_some()
            });
        }
    }
}

/// Those that have a value
pub fn props<'a>(all: impl IntoIterator<Item = (&'static str, &'a str)>) -> Vec<Prop> {
    let is_good = |v: &str| !v.is_empty() && v.len() <= MOST && !v.contains(char::is_control);
    let all = all.into_iter().filter(|(_, v)| is_good(v));
    all.map(|(k, v)| Prop::val(k, v.to_owned())).collect()
}

impl State {
    fn set_bus(&mut self, surface: &WlSurface, bus: Vec<Prop>) {
        Content::of(surface, |c| c.bus = bus);
        if let Some(root) = self.root_of(surface).filter(|r| r.is_mapped) {
            let id = root.id.clone();
            self.refresh(&id);
        }
    }

    fn set_modal(&mut self, surface: &Weak<WlSurface>, is_modal: bool) {
        let surface = surface.upgrade().ok();
        if let Some(root) = surface.and_then(|s| self.root_of(&s)) {
            root.is_modal = is_modal;
            root.update_sheet();
            if root.is_mapped {
                let id = root.id.clone();
                self.refresh(&id);
            }
        }
    }
}

impl GlobalDispatch<GtkShell1, ()> for State {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        shell: New<GtkShell1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let shell = data_init.init(shell, ());
        shell.capabilities(state.menu_bars.capabilities());
        state.menu_bars.shells.retain(|s| s.upgrade().is_ok());
        state.menu_bars.shells.push(shell.downgrade());
    }
}

impl Dispatch<GtkShell1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &GtkShell1,
        request: gtk_shell1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let gtk_shell1::Request::GetGtkSurface {
            gtk_surface,
            surface,
        } = request
        {
            data_init.init(gtk_surface, surface.downgrade());
        }
    }
}

impl Dispatch<GtkSurface1, Weak<WlSurface>> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &GtkSurface1,
        request: gtk_surface1::Request,
        surface: &Weak<WlSurface>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use gtk_surface1::Request;
        match request {
            Request::SetDbusProperties {
                application_id: _,
                app_menu_path: _,
                menubar_path,
                window_object_path,
                application_object_path,
                unique_bus_name,
            } => {
                let props = props([
                    ("service", unique_bus_name.as_deref().unwrap_or_default()),
                    ("gtk-menu-bar", menubar_path.as_deref().unwrap_or_default()),
                    (
                        "gtk-window",
                        window_object_path.as_deref().unwrap_or_default(),
                    ),
                    (
                        "gtk-app",
                        application_object_path.as_deref().unwrap_or_default(),
                    ),
                ]);
                if let Ok(surface) = surface.upgrade() {
                    state.set_bus(&surface, props);
                }
            }
            Request::SetModal => state.set_modal(surface, true),
            Request::UnsetModal => state.set_modal(surface, false),
            _ => {}
        }
    }
}

impl GlobalDispatch<OrgKdeKwinAppmenuManager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<OrgKdeKwinAppmenuManager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }
}

impl Dispatch<OrgKdeKwinAppmenuManager, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &OrgKdeKwinAppmenuManager,
        request: org_kde_kwin_appmenu_manager::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let org_kde_kwin_appmenu_manager::Request::Create { id, surface } = request {
            data_init.init(id, surface.downgrade());
        }
    }
}

impl Dispatch<OrgKdeKwinAppmenu, Weak<WlSurface>> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &OrgKdeKwinAppmenu,
        request: org_kde_kwin_appmenu::Request,
        surface: &Weak<WlSurface>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Ok(surface) = surface.upgrade() else {
            return;
        };
        match request {
            org_kde_kwin_appmenu::Request::SetAddress {
                service_name,
                object_path,
            } => {
                let all = [("service", &*service_name), ("menu-bar", &*object_path)];
                state.set_bus(&surface, props(all));
            }
            org_kde_kwin_appmenu::Request::Release => state.set_bus(&surface, Vec::new()),
            _ => {}
        }
    }
}
