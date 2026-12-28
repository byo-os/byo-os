//! What the desktop looks like, and the colors that the engine has in its own theme.
//!
//! This version of it hardly uses them for pages: `ButtonFace`, `AccentColor` and so on are always the same. How controls
//! look is in [`style`](crate::style).

use std::sync::Arc;

use byo::Prop;
use byo_kit::device;
use byo_kit::props::get;

use crate::platform;
use crate::record;
use crate::style::{self, Theme};
use crate::wire::Value;

/// How the desktop looks
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub is_dark: bool,
    pub accent: u32,
    pub theme: Theme,
    /// People want controls in pages to be those of the engine.
    pub is_plain: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            is_dark: true,
            accent: 0x3b_82f6,
            theme: Theme::default(),
            is_plain: false,
        }
    }
}

impl Look {
    /// From an `appearance`, a `theme` or a `skin`. `is_new` is for `+`, not `@`. [`device`] knows then whether this is a
    /// phone.
    pub fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        self.theme.learn(kind, id, props, is_new);
        if kind != "appearance" {
            return;
        }
        if is_new || props.iter().any(|p| p.key() == "device") {
            device::set(get(props, "device") == Some("phone"));
        }
        if let Some(scheme) = get(props, "color-scheme") {
            self.is_dark = scheme != "light";
        }
        let color = get(props, "accent")
            .and_then(|a| u32::from_str_radix(a.trim_start_matches('#'), 16).ok());
        self.accent = color.unwrap_or(self.accent);
    }

    /// What people say about `page-controls` in the domain `browser`
    pub fn wish(&mut self, props: &[Prop]) {
        self.is_plain = get(props, "value") == Some("plain");
    }

    pub fn sheet(&self) -> String {
        style::sheet(&self.theme, !self.is_plain)
    }
}

/// How many there are, with one that means none. As in `LibGfx/SystemTheme.h`
const COLORS: usize = 37;

/// Which color, and what it is in light and dark
const TABLE: [(usize, u32, u32); 32] = [
    (2, 0xffffffff, 0xff424242),  // Base
    (3, 0xff000000, 0xffffffff),  // BaseText
    (4, 0xff000000, 0xff000000),  // Black
    (5, 0xff0000ff, 0xff5c8dff),  // Blue
    (6, 0xffe9e9ed, 0xff4a4a50),  // Button
    (7, 0xff000000, 0xffffffff),  // ButtonText
    (8, 0xffffffff, 0xff121214),  // ColorSchemeBackground
    (9, 0xff000000, 0xffffffff),  // ColorSchemeForeground
    (10, 0xff008080, 0xff40c0c0), // Cyan
    (11, 0xff008000, 0xff40b040), // Green
    (12, 0xffe4e4e7, 0xff505050), // Gutter
    (13, 0xffd4d4d4, 0xff606060), // InactiveSelection
    (16, 0xff0000ee, 0xff8888cc), // Link
    (17, 0xff800080, 0xffc060c0), // Magenta
    (18, 0xff808080, 0xffa0a0a8), // PlaceholderText
    (19, 0xffff0000, 0xffff6060), // Red
    (21, 0xffa0a1a7, 0xff8a9a6a), // SyntaxComment
    (22, 0xffa42ea2, 0xffda70d6), // SyntaxControlKeyword
    (23, 0xff000000, 0xff87cefa), // SyntaxIdentifier
    (24, 0xffa42ea2, 0xff00bfff), // SyntaxKeyword
    (25, 0xff976715, 0xffadff2f), // SyntaxNumber
    (26, 0xff000000, 0xffffffff), // SyntaxOperator
    (27, 0xff00a0a0, 0xffa9a9a9), // SyntaxPreprocessorStatement
    (28, 0xff000000, 0xffffffff), // SyntaxPunctuation
    (29, 0xff53a053, 0xffffa500), // SyntaxString
    (30, 0xffa000a0, 0xffee82ee), // SyntaxType
    (31, 0xffb0b0b6, 0xff5a5a62), // ThreedShadow1
    (32, 0xffffffff, 0xff444444), // Tooltip
    (33, 0xff000000, 0xffffffff), // TooltipText
    (34, 0xffffffff, 0xffffffff), // White
    (35, 0xfff4f4f5, 0xff323232), // Window
    (36, 0xffffff00, 0xffffff60), // Yellow
];

/// Which of them a palette has, too
const OF_PALETTE: [(usize, &str); 14] = [
    (2, "field"),
    (3, "fg"),
    (6, "control"),
    (7, "fg"),
    (12, "raised"),
    (13, "selected-inactive"),
    (18, "fg-faint"),
    (19, "danger"),
    (11, "success"),
    (31, "line"),
    (32, "raised"),
    (33, "fg"),
    (35, "surface"),
    (36, "warning"),
];

/// In shared memory, as the processes of the engine all look at it
pub fn theme(look: &Look) -> Value {
    let (is_dark, accent) = (look.is_dark, look.accent);
    let mut colors = [0xff00_0000_u32; COLORS];
    for (at, light, dark) in TABLE {
        colors[at] = if is_dark { dark } else { light };
    }
    for (at, name) in OF_PALETTE {
        if let Some(color) = look.theme.color(name, is_dark) {
            // From `rrggbbaa` to `aarrggbb`
            colors[at] = color.rotate_right(8);
        }
    }
    colors[1] = 0xff00_0000 | accent;
    // Text keeps its color when it is selected.
    let tint = |alpha: u32| alpha << 24 | (accent & 0xff_ffff);
    colors[14] = tint(77);
    colors[15] = tint(115);
    colors[20] = if is_dark { colors[15] } else { colors[14] };
    let mut bytes: Vec<u8> = colors
        .iter()
        .flat_map(|color| color.to_le_bytes())
        .collect();
    // Flags, of which the first means none, and to a multiple of 4
    bytes.extend([0, u8::from(is_dark), 0, 0]);
    let size = bytes.len() as u64;
    let Ok(file) = platform::memory(&bytes) else {
        return record! {};
    };
    record! { data: Some(record! { size: size, file: Value::File(Arc::new(file)) }) }
}
