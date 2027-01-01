//! The icon of an app, in a file as the system wants it. Both kinds of files can have pictures as PNG in them, which is how we have them.

use std::path::Path;

use crate::Result;
use crate::apps::{App, folders};

/// Our icons, in folders such as `48x48/byo`
const THEME: &str = "assets/nudge/icons/Nudge";

/// Pictures in an `.icns`, by their sizes. There are names for large pixels, too, which are also used on other screens.
const APPLE: [(&[u8; 4], u32); 7] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
];

const WINDOWS: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// A picture of an app in this size. Without `./build.sh`, there are none.
fn picture(root: &Path, app: &App, size: u32) -> Option<Vec<u8>> {
    let groups = folders(&root.join(THEME).join(format!("{size}x{size}"))).ok()?;
    let name = format!("{}.png", app.icon);
    groups
        .iter()
        .find_map(|group| std::fs::read(group.join(&name)).ok())
}

fn ico(pictures: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = pictures.len() as u16;
    let mut all = Vec::new();
    for part in [0, 1, count] {
        all.extend(part.to_le_bytes());
    }
    let mut at = 6 + 16 * pictures.len();
    for (size, data) in pictures {
        // 0 is 256.
        let side = (size % 256) as u8;
        all.extend([side, side, 0, 0, 1, 0, 32, 0]);
        all.extend((data.len() as u32).to_le_bytes());
        all.extend((at as u32).to_le_bytes());
        at += data.len();
    }
    pictures.iter().for_each(|(_, data)| all.extend(data));
    all
}

fn icns(pictures: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let size: usize = pictures.iter().map(|(_, data)| 8 + data.len()).sum();
    let mut all = b"icns".to_vec();
    all.extend((8 + size as u32).to_be_bytes());
    for (kind, data) in pictures {
        all.extend(*kind);
        all.extend((8 + data.len() as u32).to_be_bytes());
        all.extend(data);
    }
    all
}

/// Write an `.ico` or `.icns`. Returns whether there is an icon.
pub fn write(root: &Path, app: &App, to: &Path) -> Result<bool> {
    let data = if to.extension().is_some_and(|e| e == "ico") {
        let all = WINDOWS.iter();
        let all: Vec<_> = all
            .filter_map(|s| Some((*s, picture(root, app, *s)?)))
            .collect();
        (!all.is_empty()).then(|| ico(&all))
    } else {
        let all = APPLE.iter();
        let all: Vec<_> = all
            .filter_map(|(kind, s)| Some((*kind, picture(root, app, *s)?)))
            .collect();
        (!all.is_empty()).then(|| icns(&all))
    };
    let Some(data) = data else {
        return Ok(false);
    };
    crate::write(to, data)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let ico = ico(&[(16, vec![1, 2]), (256, vec![3])]);
        assert_eq!(ico[..6], [0, 0, 1, 0, 2, 0]);
        assert_eq!(
            ico[6..22],
            [16, 16, 0, 0, 1, 0, 32, 0, 2, 0, 0, 0, 38, 0, 0, 0]
        );
        assert_eq!(
            ico[22..38],
            [0, 0, 0, 0, 1, 0, 32, 0, 1, 0, 0, 0, 40, 0, 0, 0]
        );
        assert_eq!(ico[38..], [1, 2, 3]);
        let icns = icns(&[(b"ic07", vec![9])]);
        assert_eq!(icns, *b"icns\0\0\0\x11ic07\0\0\0\x09\x09");
    }
}
