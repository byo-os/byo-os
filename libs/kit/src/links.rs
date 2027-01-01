//! Files with several names, without links. Themes of icons have links for other names of the same picture, which not every system can
//! have, so `byo-native` leaves them out and writes a list into each folder instead.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// What the list in a folder is called. It has a line for each name, with the file from there after a tab.
pub const LIST: &str = "links.txt";

type Links = BTreeMap<String, String>;

fn read(text: &str) -> Links {
    let lines = text.lines().filter_map(|l| l.split_once('\t'));
    lines.map(|(n, f)| (n.to_owned(), f.to_owned())).collect()
}

/// The list of a folder, which is only read once
fn of(folder: &Path) -> Arc<Links> {
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Arc<Links>>>> = LazyLock::new(Mutex::default);
    let mut known = KNOWN.lock().expect("nobody panics with it");
    if let Some(links) = known.get(folder) {
        return links.clone();
    }
    let text = std::fs::read_to_string(folder.join(LIST)).unwrap_or_default();
    let links = Arc::new(read(&text));
    known.insert(folder.to_owned(), links.clone());
    links
}

/// The file that a path stands for, if there is one
pub fn file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_owned());
    }
    let folder = path.parent()?;
    let links = of(folder);
    let to = links.get(path.file_name()?.to_str()?)?;
    Some(folder.join(to)).filter(|f| f.is_file())
}

/// The names in a folder that stand for files elsewhere, with these
pub fn names(folder: &Path) -> Vec<(String, PathBuf)> {
    let links = of(folder);
    let all = links.iter().map(|(n, to)| (n.clone(), folder.join(to)));
    all.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_names() {
        let folder = crate::folders::temporary("byo-links").unwrap();
        let folder = &*folder;
        std::fs::create_dir(folder.join("pictures")).unwrap();
        std::fs::write(folder.join("pictures/a.png"), "").unwrap();
        std::fs::write(
            folder.join(LIST),
            "b.png\tpictures/a.png\nc.png\tgone.png\n",
        )
        .unwrap();
        let real = folder.join("pictures/a.png");
        assert_eq!(file(&folder.join("b.png")), Some(real.clone()));
        assert_eq!(file(&real), Some(real.clone()));
        assert_eq!(file(&folder.join("c.png")), None);
        assert_eq!(file(&folder.join("d.png")), None);
        assert_eq!(names(folder)[0], ("b.png".to_owned(), real));
    }
}
