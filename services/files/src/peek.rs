//! The window that shows what is in a file, without opening it.
//!
//! The keyboard stays in the files, so that the arrow keys go to the next one, and the window shows
//! that. It gets another size for each picture, around the same middle.

use std::io::Read;
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::icons;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};

use crate::folder::Entry;
use crate::page::Page;

type Size = (f64, f64);

/// How large it gets by itself. Someone can make it larger.
const MOST: Size = (960.0, 680.0);
const LEAST: Size = (320.0, 240.0);

/// How much of a picture is read to know how large it is. Some have a small picture before that.
const START: u64 = 512 * 1024;

#[derive(Debug)]
pub struct Peek {
    size: Size,
    /// How large the picture in it is
    picture: Option<Size>,
    /// How much space there is on the screen
    most: Size,
    /// Where it is, once the window daemon has said so
    place: Option<Size>,
    /// The file that it shows
    pub path: PathBuf,
}

/// As large as a picture is, if there is space for that
fn fit(picture: Size, most: Size) -> Size {
    let scale = (most.0 / picture.0).min(most.1 / picture.1).min(1.0);
    let side = |side: f64, least: f64| (side * scale).round().max(least);
    (side(picture.0, LEAST.0), side(picture.1, LEAST.1))
}

fn size_of(entry: &Entry, picture: Option<Size>, most: Size) -> Size {
    let most = (most.0.min(MOST.0), most.1.min(MOST.1));
    if let Some(picture) = picture {
        return fit(picture, most);
    }
    let size: Size = match entry.kind {
        "application/pdf" => (560.0, 680.0),
        kind if kind.starts_with("text/") => (600.0, 640.0),
        kind if kind.starts_with("video/") => (800.0, 450.0),
        _ => (640.0, 480.0),
    };
    (size.0.min(most.0), size.1.min(most.1))
}

fn dimensions(path: &Path) -> Option<Size> {
    // Reading from others, such as pipes, could take forever.
    let file = path.is_file().then(|| std::fs::File::open(path).ok())??;
    let mut start = Vec::new();
    file.take(START).read_to_end(&mut start).ok()?;
    let (width, height) = icons::dimensions(&start)?;
    (width > 0 && height > 0).then_some((width.into(), height.into()))
}

impl Default for Peek {
    fn default() -> Self {
        Self {
            size: MOST,
            picture: None,
            most: MOST,
            place: None,
            path: PathBuf::new(),
        }
    }
}

impl Peek {
    fn props(&self) -> Vec<Prop> {
        let mut props = vec![
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
        ];
        if let Some((x, y)) = self.place {
            props.extend([val("x", x.to_string()), val("y", y.to_string())]);
        }
        props
    }

    /// Show a file, or another one. `content` draws what is in it, and `from` is where its icon is, to come
    /// from there.
    pub fn draw(
        &mut self,
        id: &str,
        parent: Option<&str>,
        from: Option<&str>,
        entry: &Entry,
        page: &mut Page,
        content: impl FnOnce(&mut Page),
    ) {
        let is_picture = entry.kind.starts_with("image/");
        self.picture = is_picture.then(|| dimensions(&entry.path)).flatten();
        let size = size_of(entry, self.picture, self.most);
        if let Some((x, y)) = &mut self.place {
            *x = (*x + (self.size.0 - size.0) / 2.0).round();
            *y = (*y + (self.size.1 - size.1) / 2.0).round();
        }
        self.size = size;
        self.path = entry.path.clone();
        let mut props = vec![
            val("title", &*entry.name),
            val("path", entry.path.to_string_lossy()),
            val("min-width", LEAST.0.to_string()),
            val("min-height", LEAST.1.to_string()),
            val("buttons", "close,maximize"),
            flag("unlisted"),
        ];
        props.extend(parent.map(|p| val("parent", p)));
        props.extend(from.map(|f| val("from", f)));
        props.extend(self.props());
        page.put_with("app-window", id, &props, |page| {
            let class = "w-full h-full skin-window-content dir-auto rounded-b-concentric overflow-clip \
                         items-center justify-center";
            page.view(&format!("{id}-box"), class, content);
        });
    }

    /// `!configure`
    pub fn configure(&mut self, id: &str, props: &[Prop], page: &mut Page) {
        let number = |name| get(props, name)?.parse::<f64>().ok();
        let two = |a, b| Some((number(a)?, number(b)?));
        self.most = two("max-width", "max-height").unwrap_or(self.most);
        self.place = two("x", "y").or(self.place);
        if let Some(mut size) = two("width", "height") {
            // There is less space than we thought. Nobody has chosen that size.
            let is_ours = !has(props, "resizing") && get(props, "mode") == Some("floating");
            if let Some(picture) = self.picture.filter(|_| is_ours) {
                size = fit(picture, size);
            }
            self.size = size;
            let size = [
                val("width", size.0.to_string()),
                val("height", size.1.to_string()),
            ];
            page.patch("app-window", id, &size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(fit((600.0, 400.0), MOST), (600.0, 400.0));
        assert_eq!(fit((1920.0, 1080.0), MOST), (960.0, 540.0));
        assert_eq!(fit((16.0, 16.0), MOST), LEAST);
    }
}
