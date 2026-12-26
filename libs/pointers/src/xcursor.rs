//! The same shapes as files for programs that use libXcursor, or read its themes.

use std::io;
use std::path::Path;

use crate::{Look, NAMES, Picture, SIZE, draw, is_animated};

/// What is drawn for a size of 24, which is what most ask for, is 32 wide with the space around it.
const SIZES: [u32; 6] = [24, 32, 36, 48, 64, 96];

/// How many pictures there are of what turns, and for how many ms each is there
const STEPS: u32 = 24;
const DELAY: u32 = 40;

/// Older names, which some programs still ask for
const OLD: [(&str, &str); 40] = [
    ("left_ptr", "default"),
    ("arrow", "default"),
    ("top_left_arrow", "default"),
    ("move", "all-scroll"),
    ("fleur", "all-scroll"),
    ("size_all", "all-scroll"),
    ("hand", "pointer"),
    ("hand1", "pointer"),
    ("hand2", "pointer"),
    ("pointing_hand", "pointer"),
    ("xterm", "text"),
    ("ibeam", "text"),
    ("watch", "wait"),
    ("left_ptr_watch", "progress"),
    ("half-busy", "progress"),
    ("cross", "crosshair"),
    ("tcross", "crosshair"),
    ("plus", "cell"),
    ("question_arrow", "help"),
    ("whats_this", "help"),
    ("crossed_circle", "not-allowed"),
    ("forbidden", "not-allowed"),
    ("dnd-none", "grabbing"),
    ("dnd-move", "grabbing"),
    ("dnd-copy", "copy"),
    ("dnd-link", "alias"),
    ("dnd-no-drop", "no-drop"),
    ("openhand", "grab"),
    ("closedhand", "grabbing"),
    ("size_hor", "ew-resize"),
    ("size_ver", "ns-resize"),
    ("size_fdiag", "nwse-resize"),
    ("size_bdiag", "nesw-resize"),
    ("split_h", "col-resize"),
    ("split_v", "row-resize"),
    ("sb_h_double_arrow", "ew-resize"),
    ("sb_v_double_arrow", "ns-resize"),
    ("left_side", "ew-resize"),
    ("right_side", "ew-resize"),
    ("top_side", "ns-resize"),
];

const MORE: [(&str, &str); 13] = [
    ("bottom_side", "ns-resize"),
    ("top_left_corner", "nwse-resize"),
    ("bottom_right_corner", "nwse-resize"),
    ("top_right_corner", "nesw-resize"),
    ("bottom_left_corner", "nesw-resize"),
    ("e-resize", "ew-resize"),
    ("w-resize", "ew-resize"),
    ("n-resize", "ns-resize"),
    ("s-resize", "ns-resize"),
    ("ne-resize", "nesw-resize"),
    ("sw-resize", "nesw-resize"),
    ("nw-resize", "nwse-resize"),
    ("se-resize", "nwse-resize"),
];

fn encode(pictures: &[(u32, Picture, u32)]) -> Vec<u8> {
    const IMAGE: u32 = 0xfffd_0002;
    let mut out = b"Xcur".to_vec();
    let push = |out: &mut Vec<u8>, all: &[u32]| {
        all.iter().for_each(|n| out.extend(n.to_le_bytes()));
    };
    let count = pictures.len() as u32;
    push(&mut out, &[16, 0x1_0000, count]);
    let mut at = 16 + 12 * count;
    for (size, picture, _) in pictures {
        push(&mut out, &[IMAGE, *size, at]);
        at += 36 + picture.pixels.len() as u32;
    }
    for (size, picture, delay) in pictures {
        let (x, y) = picture.hotspot;
        let (width, height) = (picture.width, picture.height);
        push(
            &mut out,
            &[36, IMAGE, *size, 1, width, height, x, y, *delay],
        );
        for [red, green, blue, alpha] in picture.pixels.as_chunks().0 {
            out.extend([*blue, *green, *red, *alpha]);
        }
    }
    out
}

/// The file for one shape
pub fn file(name: &str, look: &Look) -> Option<Vec<u8>> {
    let mut pictures = Vec::new();
    for size in SIZES {
        let scale = size as f32 / 24.0;
        let steps = if is_animated(name) { STEPS } else { 1 };
        // They would take megabytes otherwise.
        if steps > 1 && size > 48 {
            continue;
        }
        for step in 0..steps {
            let picture = draw(name, scale, look, step as f32 / steps as f32)?;
            debug_assert_eq!(picture.width, (SIZE * scale).ceil() as u32);
            pictures.push((size, picture, if steps > 1 { DELAY } else { 0 }));
        }
    }
    Some(encode(&pictures))
}

/// Write a theme into a folder that is only for that, if it isn't there yet.
#[cfg(unix)]
pub fn write_theme(folder: &Path, name: &str, look: &Look) -> io::Result<()> {
    let index = format!(
        "[Icon Theme]\nName={name}\nComment=The pointers of BYO/OS {}, {} and {}\n",
        env!("CARGO_PKG_VERSION"),
        look.fill,
        look.outline
    );
    let index_path = folder.join("index.theme");
    if std::fs::read_to_string(&index_path).is_ok_and(|old| old == index) {
        return Ok(());
    }
    let cursors = folder.join("cursors");
    std::fs::create_dir_all(&cursors)?;
    for shape in NAMES {
        let data = file(shape, look).ok_or(io::ErrorKind::InvalidData)?;
        // Someone may read the old one right now.
        let new = cursors.join(format!(".{shape}.new"));
        std::fs::write(&new, data)?;
        std::fs::rename(new, cursors.join(shape))?;
    }
    for (old, shape) in OLD.iter().chain(&MORE) {
        let link = cursors.join(old);
        if link.symlink_metadata().is_err() {
            std::os::unix::fs::symlink(shape, link)?;
        }
    }
    std::fs::write(index_path, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_somewhere() {
        for (old, shape) in OLD.iter().chain(&MORE) {
            assert!(NAMES.contains(shape) && !NAMES.contains(old), "{old}");
        }
    }

    #[test]
    fn a_theme() {
        let folder = std::env::temp_dir().join(format!("byo-pointers-{}", std::process::id()));
        write_theme(&folder, "Test", &Look::default()).unwrap();
        let hand = std::fs::read(folder.join("cursors/hand2")).unwrap();
        assert_eq!(hand, file("pointer", &Look::default()).unwrap());
        let red = Look::colored([1.0, 0.0, 0.0]);
        write_theme(&folder, "Test", &red).unwrap();
        assert_ne!(std::fs::read(folder.join("cursors/hand2")).unwrap(), hand);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn files() {
        let data = file("default", &Look::default()).unwrap();
        let number = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        assert_eq!((&data[..4], number(12)), (&b"Xcur"[..], 6));
        let last = number(16 + 5 * 12 + 8) as usize;
        assert_eq!(number(last + 8), 96);
        assert_eq!(data.len(), last + 36 + 128 * 128 * 4);
    }
}
