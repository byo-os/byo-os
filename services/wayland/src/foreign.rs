//! Windows that others can have dialogs for: `xdg-foreign`. An app gets a handle for its window and
//! gives that to someone else, such as a portal. Smithay has this, too, but doesn't tell which
//! window a handle is for, which `byo-dbus` has to know (`handles` of `window-bus`).

use std::io::Read;

use smithay::reexports::wayland_protocols::xdg::foreign::zv2::server::{
    zxdg_exported_v2::{self, ZxdgExportedV2},
    zxdg_exporter_v2::{self, ZxdgExporterV2},
    zxdg_imported_v2::{self, ZxdgImportedV2},
    zxdg_importer_v2::{self, ZxdgImporterV2},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};

use crate::root::Role;
use crate::state::State;

/// Most handles that a window can have
const MOST: usize = 16;

/// What an importer has made a dialog of
#[derive(Default)]
pub struct Imported {
    handle: String,
    child: std::sync::Mutex<Option<Weak<WlSurface>>>,
}

pub fn create_globals(display: &DisplayHandle) {
    display.create_global::<State, ZxdgExporterV2, ()>(1, ());
    display.create_global::<State, ZxdgImporterV2, ()>(1, ());
}

/// Who knows it can put dialogs in front of the window, so nobody should be able to guess it.
fn new_handle() -> std::io::Result<String> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl State {
    /// The window that a handle is for
    fn exported(&self, handle: &str) -> Option<String> {
        let mut roots = self.roots.iter();
        let root = roots.find(|r| r.handles.iter().any(|h| h == handle))?;
        Some(root.id.clone())
    }

    fn set_parent(&mut self, child: &WlSurface, parent: Option<String>) {
        let Some(root) = self
            .root_of(child)
            .filter(|r| parent.as_ref() != Some(&r.id))
        else {
            return;
        };
        if root.parent != parent {
            root.parent = parent;
            root.update_sheet();
            if root.is_mapped {
                let id = root.id.clone();
                self.refresh(&id);
            }
        }
    }
}

impl GlobalDispatch<ZxdgExporterV2, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        new: New<ZxdgExporterV2>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(new, ());
    }
}

impl GlobalDispatch<ZxdgImporterV2, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        new: New<ZxdgImporterV2>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(new, ());
    }
}

impl Dispatch<ZxdgExporterV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        exporter: &ZxdgExporterV2,
        request: zxdg_exporter_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let zxdg_exporter_v2::Request::ExportToplevel { id, surface } = request else {
            return;
        };
        let handle = new_handle().unwrap_or_default();
        let exported = data_init.init(id, handle.clone());
        let mut roots = state.roots.iter_mut();
        let root = roots.find(|r| r.surface == surface && matches!(r.role, Role::Toplevel(_)));
        let Some(root) = root else {
            let error = zxdg_exporter_v2::Error::InvalidSurface;
            exporter.post_error(error, "only an xdg_toplevel can be exported");
            return;
        };
        if handle.is_empty() || root.handles.len() >= MOST {
            // It is one that nobody finds.
            exported.handle("none".to_owned());
            return;
        }
        root.handles.push(handle.clone());
        if root.is_mapped {
            let id = root.id.clone();
            state.refresh(&id);
        }
        exported.handle(handle);
    }
}

impl Dispatch<ZxdgExportedV2, String> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZxdgExportedV2,
        _: zxdg_exported_v2::Request,
        _: &String,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    /// The dialogs that there are keep their parent, as they may be open for a while.
    fn destroyed(state: &mut Self, _: ClientId, _: &ZxdgExportedV2, handle: &String) {
        if let Some(id) = state.exported(handle) {
            let root = state.roots.iter_mut().find(|r| r.id == id);
            let root = root.expect("it was found");
            root.handles.retain(|h| h != handle);
            if root.is_mapped {
                state.refresh(&id);
            }
        }
    }
}

impl Dispatch<ZxdgImporterV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZxdgImporterV2,
        request: zxdg_importer_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let zxdg_importer_v2::Request::ImportToplevel { id, handle } = request else {
            return;
        };
        let is_there = state.exported(&handle).is_some();
        let child = Default::default();
        let imported = data_init.init(id, Imported { handle, child });
        if !is_there {
            imported.destroyed();
        }
    }
}

impl Dispatch<ZxdgImportedV2, Imported> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZxdgImportedV2,
        request: zxdg_imported_v2::Request,
        data: &Imported,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let zxdg_imported_v2::Request::SetParentOf { surface } = request
            && let Some(parent) = state.exported(&data.handle)
        {
            state.set_parent(&surface, Some(parent));
            *data.child.lock().expect("nobody panics with it") = Some(surface.downgrade());
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &ZxdgImportedV2, data: &Imported) {
        let child = data.child.lock().expect("nobody panics with it").take();
        if let Some(child) = child.and_then(|c| c.upgrade().ok()) {
            state.set_parent(&child, None);
        }
    }
}
