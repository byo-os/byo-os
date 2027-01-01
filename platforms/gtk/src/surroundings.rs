//! What people have chosen in the desktop: whether everything is dark, the accent color, and the colors and font of its style.

use std::cell::Cell;
use std::collections::BTreeMap;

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
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_font_name_notify(|_| tell(&adw::StyleManager::default()));
        settings.connect_gtk_icon_theme_name_notify(|_| tell(&adw::StyleManager::default()));
    }
    tell(&manager);
}

fn tell(manager: &adw::StyleManager) {
    let palette = palette();
    let accent = manager
        .find_property(ACCENT)
        .map(|_| manager.property::<gdk::RGBA>(ACCENT))
        .or_else(|| named("accent_bg_color"));
    inbox::push(Input::Surroundings {
        is_dark: IS_DARK.get(),
        accent: accent.map(hex),
        palette,
    });
}

/// Of the colors that the style has, those that we have by another name. They are those of how the app looks now.
const NAMES: [(&str, &str); 9] = [
    ("surface", "window_bg_color"),
    ("raised", "popover_bg_color"),
    ("field", "view_bg_color"),
    ("titlebar", "headerbar_bg_color"),
    ("titlebar-inactive", "headerbar_backdrop_color"),
    ("danger", "destructive_bg_color"),
    ("on-danger", "destructive_fg_color"),
    ("success", "success_color"),
    ("warning", "warning_color"),
];

/// How much of the color of text the others have in them
const MIXED: [(&str, f32); 10] = [
    ("fg", 1.0),
    ("fg-muted", 0.55),
    ("fg-faint", 0.4),
    ("control", 0.1),
    ("control-hover", 0.15),
    ("control-pressed", 0.3),
    ("hover", 0.07),
    ("line", 0.15),
    ("line-faint", 0.07),
    ("line-strong", 0.3),
];

/// How high title bars and the buttons in them are, which our toolbars have to be as well. Nobody sees this one.
fn bar_sizes() -> [(&'static str, i32); 4] {
    let bar = adw::HeaderBar::new();
    bar.add_css_class("flat");
    let button = gtk::Button::from_icon_name("open-menu-symbolic");
    button.add_css_class("flat");
    bar.pack_start(&button);
    let height = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Vertical, -1).1;
    let (bar, tool) = (height(bar.upcast_ref()), height(button.upcast_ref()));
    [
        ("toolbar-size", bar),
        ("toolbar-md-size", bar),
        ("toolbar-sm-size", bar),
        ("tool-size", tool),
    ]
}

fn palette() -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    if adw::StyleManager::default().is_dark() == IS_DARK.get()
        && let (Some(back), Some(text)) = (named("window_bg_color"), named("window_fg_color"))
    {
        let named = NAMES.iter().filter_map(|(ours, theirs)| {
            // Text has to be readable on these, so nothing can be seen through them.
            Some((*ours, over(named(theirs)?, 1.0, back)))
        });
        let mixed = MIXED.map(|(ours, part)| (ours, over(text, part, back)));
        let colors = named.chain(mixed);
        all.extend(colors.map(|(ours, color)| (ours.to_owned(), hex(color))));
    }
    let sizes = bar_sizes().into_iter().filter(|(_, size)| *size > 0);
    all.extend(sizes.map(|(name, size)| (name.to_owned(), size.to_string())));
    let icons = gtk::Settings::default().and_then(|s| s.gtk_icon_theme_name());
    all.extend(icons.map(|name| ("icon-theme".to_owned(), name.into())));
    let font = gtk::Settings::default().and_then(|s| s.gtk_font_name());
    if let Some(font) = font {
        let font = gtk::pango::FontDescription::from_string(&font);
        if let Some(family) = font.family() {
            all.insert("font".into(), family.into());
        }
        if let Some(size) = size_of(&font) {
            all.insert("font-size".into(), format!("{size}"));
        }
    }
    all
}

/// In pixels, without how much larger people want text to be, as the size of everything says that.
fn size_of(font: &gtk::pango::FontDescription) -> Option<f32> {
    let size = font.size() as f32 / gtk::pango::SCALE as f32;
    let pixels = if font.is_size_absolute() {
        size
    } else {
        size * 96.0 / 72.0
    };
    (size > 0.0).then(|| (pixels * 4.0).round() / 4.0)
}

/// A color of the style by its name. All widgets have the same ones.
#[allow(deprecated)]
fn named(name: &str) -> Option<gdk::RGBA> {
    gtk::Label::new(None).style_context().lookup_color(name)
}

fn over(color: gdk::RGBA, part: f32, back: gdk::RGBA) -> gdk::RGBA {
    let alpha = color.alpha() * part;
    let mix = |a: f32, b: f32| a * alpha + b * (1.0 - alpha);
    gdk::RGBA::new(
        mix(color.red(), back.red()),
        mix(color.green(), back.green()),
        mix(color.blue(), back.blue()),
        1.0,
    )
}

fn hex(color: gdk::RGBA) -> String {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b] = [color.red(), color.green(), color.blue()].map(byte);
    format!("#{r:02x}{g:02x}{b:02x}")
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
