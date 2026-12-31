//! The images of a theme: PNG files in a folder next to it, which has the same name. Each belongs to a skin, such as
//! `button.png` and `button@2x.png` to `button`, and is there instead of its background. Only files that are really in
//! that folder count, whatever a theme says. See “Images” in `assets/themes/THEMES.md`.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use byo::Prop;
use byo_kit::out::val;
use toml_edit::{Item, TableLike};

/// The compositor reads no larger ones, either.
const MOST_BYTES: u64 = 256 * 1024;

/// The most pixels that each side can have, for a density of 1. They are parts of controls, not pictures.
const MOST_PIXELS: u32 = 256;

const DENSITIES: [(u32, &str, &str); 3] = [
    (1, "", "image"),
    (2, "@2x", "image-2x"),
    (3, "@3x", "image-3x"),
];

/// How an image is cut
#[derive(Debug, Clone, PartialEq)]
pub struct Slices {
    /// What stays as it is at the top, right, bottom and left, in pixels of a density of 1
    border: [f64; 4],
    is_tiled: bool,
}

/// An image that a theme has for a skin
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub skin: String,
    slices: Slices,
    /// Where it is in the file of the theme
    pub line: usize,
    /// What the compositor gets, which is nothing if there are no files
    pub props: Vec<Prop>,
}

/// `4`, `"4"`, `"4 6"` or `"4 6 8 6"`, or a table with that as `slice`, and with `repeat = "tile"`
fn slices(item: &Item) -> Result<Slices, &'static str> {
    let table = item.as_table_like();
    let get = |name: &str| table.and_then(|t| t.get(name));
    let border = match table {
        Some(_) => get("slice").ok_or("must have a slice")?,
        None => item,
    };
    let text = match (border.as_integer(), border.as_str()) {
        (Some(number), _) => number.to_string(),
        (None, Some(text)) => text.to_owned(),
        _ => return Err("must be 1, 2 or 4 numbers, such as \"4 6\""),
    };
    let numbers: Option<Vec<f64>> = text.split_whitespace().map(|n| n.parse().ok()).collect();
    let border = match numbers.as_deref() {
        Some([all]) => [*all; 4],
        Some([y, x]) => [*y, *x, *y, *x],
        Some([top, right, bottom, left]) => [*top, *right, *bottom, *left],
        _ => return Err("must be 1, 2 or 4 numbers, such as \"4 6\""),
    };
    if !border.iter().all(|n| (0.0..=128.0).contains(n)) {
        return Err("slices must be from 0 to 128");
    }
    let is_tiled = match get("repeat").map(|r| r.as_str()) {
        None | Some(Some("stretch")) => false,
        Some(Some("tile")) => true,
        Some(_) => return Err("repeat must be one of stretch, tile"),
    };
    Ok(Slices { border, is_tiled })
}

/// What `[images]` says. `wrong` gets the names of those that make no sense, and why.
pub fn read(
    table: &dyn TableLike,
    line: impl Fn(&Item) -> usize,
    mut wrong: impl FnMut(&Item, String),
) -> Vec<Image> {
    let mut all = Vec::new();
    for (skin, item) in table.iter() {
        let is_name = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if skin.is_empty() || !skin.chars().all(is_name) {
            wrong(item, format!("“{skin}” isn’t a valid name for a skin"));
            continue;
        }
        match slices(item) {
            Ok(slices) => all.push(Image {
                skin: skin.to_owned(),
                slices,
                line: line(item),
                props: Vec::new(),
            }),
            Err(what) => wrong(item, format!("{skin}: {what}")),
        }
    }
    all
}

/// How large the image in a PNG file is, which is at its start
fn png_size(start: &[u8]) -> Option<(u32, u32)> {
    if start.get(..8)? != b"\x89PNG\r\n\x1a\n" || start.get(12..16)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(start.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?)).filter(|(w, h)| *w > 0 && *h > 0)
}

/// A file that counts: its path, size and version. There is nothing if there is no file.
fn check(folder: &Path, name: &str) -> Result<Option<(String, (u32, u32), u128)>, String> {
    let Ok(path) = folder.join(name).canonicalize() else {
        return Ok(None);
    };
    // A link could lead to something private.
    let is_inside = folder.canonicalize().is_ok_and(|f| path.starts_with(f));
    let known = fs::metadata(&path)
        .ok()
        .filter(|m| is_inside && m.is_file());
    let Some(known) = known.filter(|m| m.len() <= MOST_BYTES) else {
        return Err(format!("{name} must be a file of at most 256 KB"));
    };
    let mut start = Vec::new();
    let file = fs::File::open(&path);
    let result = file.and_then(|f| f.take(24).read_to_end(&mut start));
    let size = result.ok().and_then(|_| png_size(&start));
    let size = size.ok_or_else(|| format!("{name} isn’t a PNG image"))?;
    let path = path.to_str().ok_or("the path isn’t UTF-8")?.to_owned();
    let changed = known.modified().ok();
    let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    Ok(Some((path, size, changed.map_or(0, |t| t.as_millis()))))
}

/// The largest side of a picture of a whole theme
const MOST_OF_PICTURE: u32 = 1024;

/// A picture that shows what a theme looks like: its path and version. There is nothing if there is no file.
pub fn picture(folder: &Path, name: &str) -> Result<Option<(String, u128)>, String> {
    match check(folder, name)? {
        Some((_, (w, h), _)) if w.max(h) > MOST_OF_PICTURE => {
            Err(format!("{name} is larger than {MOST_OF_PICTURE} pixels"))
        }
        found => Ok(found.map(|(path, _, version)| (path, version))),
    }
}

impl Image {
    /// Look which files there are now. All of an image have to have the same proportions, and its corners have to
    /// fit into it. If one is wrong, none count, and the classes of the skin do.
    pub fn find(&mut self, folder: &Path) -> Result<(), String> {
        self.props.clear();
        let mut props = Vec::new();
        let mut natural = None;
        let mut version = 0;
        for (density, suffix, prop) in DENSITIES {
            let name = format!("{}{suffix}.png", self.skin);
            let Some((path, (w, h), changed)) = check(folder, &name)? else {
                continue;
            };
            let size = (w / density, h / density);
            let is_whole = w % density == 0 && h % density == 0;
            if !is_whole || natural.is_some_and(|n| n != size) {
                return Err(format!(
                    "{name} must be {density} times as large as the others"
                ));
            }
            if size.0.max(size.1) > MOST_PIXELS {
                return Err(format!("{name} is too large"));
            }
            let [top, right, bottom, left] = self.slices.border;
            if left + right >= f64::from(size.0) || top + bottom >= f64::from(size.1) {
                return Err(format!("the slices are larger than {name}"));
            }
            natural = Some(size);
            version = version.max(changed);
            props.push(val(prop, path));
        }
        if props.is_empty() {
            return Ok(());
        }
        let border = self.slices.border.map(|n| n.to_string()).join(" ");
        props.push(val("image-slice", border));
        if self.slices.is_tiled {
            props.push(val("image-repeat", "tile"));
        }
        props.push(val("image-version", version.to_string()));
        self.props = props;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml_edit::ImDocument;

    fn read_all(text: &str) -> (Vec<Image>, Vec<String>) {
        let document = ImDocument::parse(text.to_owned()).unwrap();
        let mut wrong = Vec::new();
        let table = document.as_table();
        let all = read(table, |_| 1, |_, what| wrong.push(what));
        (all, wrong)
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(w.to_be_bytes());
        bytes.extend(h.to_be_bytes());
        bytes
    }

    #[test]
    fn slices_as_in_css() {
        let (all, wrong) = read_all(
            "a = 4\nb = \"4 6\"\nc = \"1 2 3 4\"\nd = { slice = \"5\", repeat = \"tile\" }\n\
             e = \"1 2 3\"\nf = -1\ng = { repeat = \"tile\" }\nh = true\ni = { slice = 2, repeat = \"x\" }\n\"../j\" = 4\n",
        );
        let borders: Vec<_> = all.iter().map(|i| i.slices.border).collect();
        let expected = [
            [4.0; 4],
            [4.0, 6.0, 4.0, 6.0],
            [1.0, 2.0, 3.0, 4.0],
            [5.0; 4],
        ];
        assert_eq!(borders, expected);
        assert!(all[3].slices.is_tiled && !all[0].slices.is_tiled);
        assert_eq!(wrong.len(), 6, "{wrong:?}");
    }

    #[test]
    fn only_files_of_the_theme() {
        let folder = std::env::temp_dir().join(format!("byo-images-{}", std::process::id()));
        let own = folder.join("luna");
        fs::create_dir_all(&own).unwrap();
        let write = |name: &str, bytes: Vec<u8>| fs::write(own.join(name), bytes).unwrap();
        let find = |skin: &str| {
            let (mut all, _) = read_all(&format!("{skin} = \"4 5\""));
            let result = all[0].find(&own);
            (result, std::mem::take(&mut all[0].props))
        };
        assert_eq!(find("button"), (Ok(()), Vec::new()));
        write("button.png", png(12, 20));
        write("button@2x.png", png(24, 40));
        let (result, props) = find("button");
        assert_eq!(result, Ok(()));
        let keys: Vec<&str> = props.iter().map(|p| p.key()).collect();
        assert_eq!(keys, ["image", "image-2x", "image-slice", "image-version"]);
        assert_eq!(props[2], val("image-slice", "4 5 4 5"));

        write("button@3x.png", png(30, 60));
        assert!(find("button").0.is_err(), "it isn’t three times as large");
        write("tab.png", png(10, 20));
        assert!(find("tab").0.is_err(), "nothing is left in the middle");
        write("menu.png", b"GIF89a".to_vec());
        assert!(find("menu").0.is_err());
        write("card.png", png(1000, 20));
        assert!(find("card").0.is_err());
        // Something outside of the folder
        fs::write(folder.join("secret.png"), png(12, 20)).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(folder.join("secret.png"), own.join("list.png")).unwrap();
        assert!(find("list").0.is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
