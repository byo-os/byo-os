//! Changing what is in a ZIP. A new one is written next to it, which then takes its place, so there
//! is never only half of one. What stays the same is copied as it is.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use zip::ZipWriter;

use crate::create::{Item, add_to_zip, items, options};
use crate::extract::{quarantine_of, set_quarantine};
use crate::formats::{What, list_zip, open_zip, zip_names};
use crate::job::Job;
use crate::store::Stamp;
use crate::trouble::{Result, Trouble};
use byo_kit::tr;

type Parts = Vec<String>;

pub enum Edit {
    /// Put files into it, with new names
    Write(Vec<(PathBuf, Parts)>),
    Make(Parts),
    Move(Vec<(Parts, Parts)>),
    Remove(Vec<Parts>),
}

/// Something that is in it already
struct Old {
    index: usize,
    /// `None` if nobody can see it, as its name makes no sense
    parts: Option<Parts>,
    name: String,
    is_folder: bool,
    size: u64,
}

impl Old {
    fn is_in(&self, folder: &[String]) -> bool {
        self.parts.as_ref().is_some_and(|p| p.starts_with(folder))
    }
}

/// A file that goes away if it isn't finished
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Unfinished {
    fn next_to(path: &Path) -> Result<(Self, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!(".byo-archives-{}-{number}.part", std::process::id());
            let path = path.with_file_name(name);
            match File::create_new(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                result => return Ok(result.map(|file| (Self(path), file))?),
            }
        }
    }
}

/// Returns how many things were left out.
pub fn edit(path: &Path, edit: &Edit, job: &mut Job) -> Result<u64> {
    // The archive can be a link to one that is elsewhere, which stays a link.
    let path = &path.canonicalize()?;
    let stamp = Stamp::of(path)?;
    let mut archive = open_zip(path)?;
    let mut old = entries(&mut archive)?;
    let mut folders = apply(&mut old, edit)?;
    let (unfinished, file) = Unfinished::next_to(path)?;
    let (new, left_out): (Vec<Item>, u64) = match edit {
        Edit::Write(files) => items(files, &[path, &unfinished.0], job)?,
        _ => (Vec::new(), 0),
    };
    // Folders that would be gone with the last thing in them
    let is_there = |folder: &Parts| {
        old.iter().any(|o| o.is_in(folder)) || new.iter().any(|n| n.parts.starts_with(folder))
    };
    folders.retain(|f| !f.is_empty() && !is_there(f));
    folders.sort();
    folders.dedup();

    job.expect(old.iter().map(|o| o.size).sum());
    let mut writer = ZipWriter::new(BufWriter::new(&file));
    writer.set_raw_comment(archive.comment().into())?;
    for entry in &old {
        writer.raw_copy_file_rename(archive.by_index_raw(entry.index)?, &entry.name)?;
        job.go_on(entry.size)?;
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |n| n.as_secs());
    for folder in &folders {
        writer.add_directory(folder.join("/"), options(0o755, now, 0)?)?;
    }
    for item in &new {
        add_to_zip(&mut writer, item, job)?;
    }
    writer.finish()?.flush()?;
    file.set_permissions(path.metadata()?.permissions())?;
    file.sync_all()?;
    if let Some(quarantine) = quarantine_of(path) {
        set_quarantine(&unfinished.0, &quarantine);
    }
    if Stamp::of(path)? != stamp {
        let text = tr!("Another program changed the archive at the same time");
        return Err(Trouble::with("failed", text));
    }
    fs::rename(&unfinished.0, path)?;
    Ok(left_out)
}

/// What is in it now. Of several with the same name, only the last one can be seen, and the others
/// don't stay.
fn entries(archive: &mut crate::formats::Zip) -> Result<Vec<Old>> {
    let raws = list_zip(archive)?;
    let names = zip_names(archive)?;
    let mut old: Vec<Old> = Vec::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (index, (raw, name)) in raws.into_iter().zip(names).enumerate() {
        let is_folder = raw.as_ref().is_some_and(|r| r.what == What::Folder);
        let parts = raw.map(|r| r.parts).filter(|p| !p.is_empty());
        let entry = Old {
            index,
            name: name_of(parts.as_ref(), name, is_folder),
            parts,
            is_folder,
            size: archive.by_index_data(index)?.compressed_size(),
        };
        match by_name.get(&entry.name) {
            Some(at) => old[*at] = entry,
            None => {
                by_name.insert(entry.name.clone(), old.len());
                old.push(entry);
            }
        }
    }
    Ok(old)
}

/// How it is written: with lines of only one kind, and one at the end of folders
fn name_of(parts: Option<&Parts>, name: String, is_folder: bool) -> String {
    match parts {
        Some(parts) if is_folder => parts.join("/") + "/",
        Some(parts) => parts.join("/"),
        None => name,
    }
}

/// Change the list of what stays. Returns folders that have to be there afterwards.
fn apply(old: &mut Vec<Old>, edit: &Edit) -> Result<Vec<Parts>> {
    let above = |parts: &Parts| parts[..parts.len().saturating_sub(1)].to_vec();
    let must_exist = |old: &[Old], parts: &Parts| match old.iter().any(|o| o.is_in(parts)) {
        true => Ok(()),
        false => Err(Trouble::new("gone")),
    };
    let must_be_free = |old: &[Old], parts: &Parts| match old.iter().any(|o| o.is_in(parts)) {
        true => Err(Trouble::new("exists")),
        false => Ok(()),
    };
    match edit {
        Edit::Write(files) => {
            let mut names = HashSet::new();
            for (_, parts) in files {
                must_be_free(old, parts)?;
                if !names.insert(parts) {
                    return Err(Trouble::new("exists"));
                }
            }
            Ok(Vec::new())
        }
        Edit::Make(parts) => {
            must_be_free(old, parts)?;
            Ok(vec![parts.clone()])
        }
        Edit::Move(all) => {
            for (from, to) in all {
                must_exist(old, from)?;
                if to.starts_with(from) {
                    let text = tr!("A folder can’t be placed inside itself");
                    return Err(Trouble::unsupported(text));
                }
                must_be_free(old, to)?;
                for entry in old.iter_mut() {
                    let Some(parts) = entry.parts.as_mut().filter(|p| p.starts_with(from)) else {
                        continue;
                    };
                    drop(parts.splice(..from.len(), to.iter().cloned()));
                    let name = std::mem::take(&mut entry.name);
                    entry.name = name_of(entry.parts.as_ref(), name, entry.is_folder);
                }
            }
            Ok(all.iter().map(|(from, _)| above(from)).collect())
        }
        Edit::Remove(all) => {
            for parts in all {
                must_exist(old, parts)?;
            }
            old.retain(|o| !all.iter().any(|parts| o.is_in(parts)));
            Ok(all.iter().map(above).collect())
        }
    }
}
