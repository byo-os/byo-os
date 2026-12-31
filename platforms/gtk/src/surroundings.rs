//! What people have chosen in the desktop: whether everything is dark, and the accent color.

use std::cell::Cell;

use adw::prelude::*;
use byo_compositor::engine::Input;
use gtk::gdk;

use crate::inbox;

/// The property is there from libadwaita 1.6 on.
const ACCENT: &str = "accent-color-rgba";

thread_local! {
    /// Whether the desktop is dark. While our app is something else than that, libadwaita doesn't say it.
    static IS_DARK: Cell<bool> = const { Cell::new(false) };
    /// What the app wants to be
    static WANTED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Tells the engine now, and whenever something changes.
pub fn watch() {
    let manager = adw::StyleManager::default();
    IS_DARK.set(manager.is_dark());
    manager.connect_dark_notify(|manager| {
        // Otherwise, it is only what we have asked for.
        if manager.color_scheme() == adw::ColorScheme::Default && manager.is_dark() != IS_DARK.get()
        {
            IS_DARK.set(manager.is_dark());
            tell(manager);
            if let Some(is_dark) = WANTED.get() {
                set_dark(is_dark);
            }
        }
    });
    if manager.find_property(ACCENT).is_some() {
        manager.connect_notify_local(Some(ACCENT), |manager, _| tell(manager));
    }
    tell(&manager);
}

fn tell(manager: &adw::StyleManager) {
    let color = manager
        .find_property(ACCENT)
        .map(|_| manager.property::<gdk::RGBA>(ACCENT));
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let accent = color.map(|c| {
        format!(
            "#{:02x}{:02x}{:02x}",
            byte(c.red()),
            byte(c.green()),
            byte(c.blue())
        )
    });
    let is_dark = IS_DARK.get();
    inbox::push(Input::Surroundings { is_dark, accent });
}

/// The app is dark or light. If the desktop is the same, it is left to that, so that we hear when it changes.
pub fn set_dark(is_dark: bool) {
    WANTED.set(Some(is_dark));
    adw::StyleManager::default().set_color_scheme(match is_dark {
        _ if is_dark == IS_DARK.get() => adw::ColorScheme::Default,
        true => adw::ColorScheme::ForceDark,
        false => adw::ColorScheme::ForceLight,
    });
}
