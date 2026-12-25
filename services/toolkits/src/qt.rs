//! What the plugins for Qt in `qt` read. They notice when it changes.

use std::fmt::Write;
use std::io;
use std::path::Path;

use crate::Look;

pub const FILE: &str = "look.conf";

pub fn write_look(look: &Look, icons: &str, text_scale: f64, folder: &Path) -> io::Result<()> {
    let scheme = if look.is_light { "light" } else { "dark" };
    let [font, monospace] = look.font_names();
    let size = look.points();
    let mut out = format!(
        "color-scheme={scheme}\nicon-theme={icons}\nfont={font}\npoint-size={size}\ntext-scale={text_scale}\nmonospace-font={monospace}\n"
    );
    for (name, color) in look.current() {
        let _ = writeln!(out, "{name}={color}");
    }
    for (name, size) in &look.sizes {
        let _ = writeln!(out, "{name}={size}");
    }
    crate::write(&folder.join(FILE), &out)
}
