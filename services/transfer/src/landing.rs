//! Saving files that came over another way than ours: from a browser, or with LocalSend. They are nowhere to be seen before
//! all of them are there, and nothing that is there already is replaced.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use byo_kit::folders::make_private;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};

use crate::door::lock;
use crate::names::{Taken, is_possible};
use crate::outside::{HIDDEN, mark};
use crate::send::DEEPEST;
use crate::send::incoming::publish;

#[derive(Default)]
struct Names {
    taken: Taken,
    /// What folders of the sender are called here
    folders: BTreeMap<String, String>,
    /// What is at the top
    tops: BTreeSet<String>,
}

/// A hidden folder in the one where the files belong. It is gone with this.
pub struct Landing {
    to: PathBuf,
    hidden: PathBuf,
    folder: Dir,
    names: Mutex<Names>,
}

impl Landing {
    /// `key` is a name of ours, such as from [`crate::door::key_of`]. What was there with that name is gone.
    pub fn new(to: &Path, key: &str) -> io::Result<Self> {
        fs::create_dir_all(to)?;
        let hidden = to.join(format!("{HIDDEN}{key}"));
        match fs::remove_dir_all(&hidden) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => make_private(&hidden)?,
        }
        Ok(Self {
            to: to.to_owned(),
            folder: Dir::open_ambient_dir(&hidden, ambient_authority())?,
            hidden,
            names: Mutex::default(),
        })
    }

    /// A new file, with the folders that it is in, and what it is called here. That can be another name if there is one
    /// like that already.
    pub fn file(&self, path: &[String]) -> io::Result<(String, File)> {
        let is_fine =
            !path.is_empty() && path.len() <= DEEPEST && path.iter().all(|p| is_possible(p));
        if !is_fine {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "this can’t be a file",
            ));
        }
        let here = {
            let mut names = lock(&self.names);
            let Names {
                taken,
                folders,
                tops,
            } = &mut *names;
            let mut here = String::new();
            for (i, part) in path.iter().enumerate() {
                let there = path[..=i].join("/");
                let is_file = i + 1 == path.len();
                if let Some(known) = folders.get(&there).filter(|_| !is_file) {
                    here.clone_from(known);
                    continue;
                }
                let name = taken.take(&here, part);
                if here.is_empty() {
                    tops.insert(name.clone());
                } else {
                    here.push('/');
                }
                here.push_str(&name);
                if !is_file {
                    self.folder.create_dir(&here)?;
                    folders.insert(there, here.clone());
                }
            }
            here
        };
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let file = self.folder.open_with(&here, &options)?.into_std();
        mark(&file);
        Ok((here, file))
    }

    /// Begin again with a file that wasn't complete. `here` is from [`Self::file`].
    pub fn again(&self, here: &str) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).truncate(true);
        Ok(self.folder.open_with(here, &options)?.into_std())
    }

    /// It never became complete.
    pub fn remove(&self, here: &str) -> io::Result<()> {
        self.folder.remove_file(here)?;
        if !here.contains('/') {
            lock(&self.names).tops.remove(here);
        }
        Ok(())
    }

    /// All is there. Returns where it is now.
    pub fn finish(self) -> io::Result<Vec<PathBuf>> {
        let to = Dir::open_ambient_dir(&self.to, ambient_authority())?;
        let tops = std::mem::take(&mut lock(&self.names).tops);
        let mut got = Vec::new();
        for name in tops {
            got.push(self.to.join(publish(&self.folder, &to, &name)?));
        }
        Ok(got)
    }
}

impl Drop for Landing {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.hidden) {
            tracing::warn!("can't remove {}: {e}", self.hidden.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use crate::send::tests::Folder;

    #[test]
    fn all_or_nothing() {
        let folder = Folder::new("landing");
        fs::write(folder.at("a.txt"), "old").unwrap();
        let path = |text: &str| -> Vec<String> { text.split('/').map(str::to_owned).collect() };
        let landing = Landing::new(&folder.0, "x").unwrap();
        for (name, text) in [
            ("a.txt", "new"),
            ("b/c.txt", "1"),
            ("b/c.txt", "2"),
            ("b/d/e", "3"),
        ] {
            landing
                .file(&path(name))
                .unwrap()
                .1
                .write_all(text.as_bytes())
                .unwrap();
        }
        for wrong in ["", "..", "../x", "/x", "b//c", "b/../../x"] {
            assert!(landing.file(&path(wrong)).is_err(), "{wrong}");
        }
        assert!(!folder.0.join("b").exists());
        let (half, _) = landing.file(&path("half")).unwrap();
        landing.again(&half).unwrap();
        landing.remove(&half).unwrap();
        let got = landing.finish().unwrap();
        assert_eq!(got.len(), 2);
        let read = |name: &str| fs::read_to_string(folder.0.join(name)).unwrap();
        assert_eq!(
            (&*read("a.txt"), &*read("b/c.txt"), &*read("b/c 2.txt")),
            ("old", "1", "2")
        );
        assert_eq!(read("b/d/e"), "3");
        assert_eq!(fs::read_to_string(&got[0]).unwrap(), "new");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);
        // Nothing stays of one that wasn't finished.
        let landing = Landing::new(&folder.0, "x").unwrap();
        landing.file(&path("z")).unwrap();
        drop(landing);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);
    }
}
