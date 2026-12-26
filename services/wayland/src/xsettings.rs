//! What X11 apps are told about the theme, icons and fonts, by names that GTK and others know.

use byo::Prop;

use crate::out::{flag, number, prop};

/// What there is to say, from the `toolkit-theme` and `appearance` objects
pub struct Settings {
    pub texts: Vec<(&'static str, String)>,
    pub text_scale: f64,
    pub is_moving: bool,
    /// How large the mouse pointer is without scaling
    pub cursor_size: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            texts: Vec::new(),
            text_scale: 1.0,
            is_moving: true,
            cursor_size: 24.0,
        }
    }
}

impl Settings {
    /// Someone has said more.
    pub fn read(&mut self, kind: &str, props: &[Prop]) {
        if kind != "toolkit-theme" {
            let scale = number(props, "text-scale").unwrap_or(1.0);
            self.text_scale = scale.clamp(0.5, 3.0);
            self.is_moving = !flag(props, "reduced-motion");
            return;
        }
        let known = [
            ("Net/ThemeName", "gtk-theme"),
            ("Net/IconThemeName", "icon-theme"),
            ("Gtk/FontName", "font"),
            ("Gtk/CursorThemeName", "cursor-theme"),
            ("Gtk/DecorationLayout", "window-buttons"),
        ];
        let texts = known.into_iter();
        let texts = texts.filter_map(|(name, key)| Some((name, prop(props, key)?.to_owned())));
        self.texts = texts.collect();
        self.cursor_size = number(props, "cursor-size").unwrap_or(24.0);
    }
}
