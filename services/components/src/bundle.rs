//! For whoever makes a system that comes with some of them, see `distro/README.md`. So there is only one list of what our
//! programs need.
//!
//! ```text
//! byo-components --list                       the ID and kind of each, and how it gets here
//! byo-components --packages apt [not these]   names of packages
//! byo-components --download <folder> <ids>    what is no package, into a folder such as /usr/lib/byo
//! ```

use std::path::Path;
use std::sync::mpsc;

use byo_kit::component::list::{self, Entry};
use byo_kit::component::{Download, Job, Manager, What};

const USAGE: &str = "byo-components --list
byo-components --packages <manager> [<IDs to leave out>…]
byo-components --download <folder> <IDs>…";

/// Returns the code that it ends with.
pub fn run(arguments: &[String]) -> i32 {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let done = match arguments.as_slice() {
        ["--list"] => {
            for entry in of_linux() {
                println!("{}\t{}\t{}", entry.id, entry.kind, ways(entry));
            }
            Ok(())
        }
        ["--packages", manager, without @ ..] => packages(manager, without).map(|all| {
            for name in all {
                println!("{name}");
            }
        }),
        ["--download", folder, ids @ ..] if !ids.is_empty() => download(Path::new(folder), ids),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match done {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("byo-components: {why}");
            1
        }
    }
}

fn of_linux() -> impl Iterator<Item = &'static Entry> {
    list::all().iter().filter(|e| e.is_for("linux"))
}

fn is_for_here(download: &Download) -> bool {
    let here = ("linux", std::env::consts::ARCH);
    download.systems.is_empty() || download.systems.contains(&here)
}

/// Such as `download apt pacman`
fn ways(entry: &Entry) -> String {
    let download = entry.component.download.as_ref();
    let download = download.filter(|d| is_for_here(d)).map(|_| "download");
    let packages = entry.component.packages.iter().map(|p| p.manager.key());
    let all: Vec<&str> = download.into_iter().chain(packages).collect();
    all.join(" ")
}

fn find(id: &str) -> Result<&'static Entry, String> {
    list::find(id).ok_or_else(|| format!("there is no component “{id}”"))
}

fn packages(manager: &str, without: &[&str]) -> Result<Vec<&'static str>, String> {
    let manager = Manager::ALL.into_iter().find(|m| m.key() == manager);
    let manager = manager.ok_or("there is no such package manager")?;
    // A wrong name would only be noticed when something is there that shouldn't be.
    without.iter().try_for_each(|id| find(id).map(|_| ()))?;
    let wanted = of_linux().filter(|e| !without.contains(&e.id));
    let mut all: Vec<&str> = wanted
        .flat_map(|e| e.component.packages)
        .filter(|p| p.manager == manager)
        .map(|p| p.name)
        .collect();
    all.sort_unstable();
    all.dedup();
    Ok(all)
}

/// The scripts put everything into `byo` of the folder for data of the user.
fn download(folder: &Path, ids: &[&str]) -> Result<(), String> {
    if folder.file_name().is_none_or(|name| name != "byo") || !folder.is_absolute() {
        return Err("the folder has to be a whole path that ends with “byo”".to_owned());
    }
    let data = folder.parent().ok_or("there is no folder for it")?;
    for id in ids {
        let entry = find(id)?;
        if entry.is_downloaded(folder) {
            eprintln!("{id} is there already");
            continue;
        }
        let script = entry.component.download.as_ref();
        let Some(script) = script.filter(|d| is_for_here(d)) else {
            return Err(format!("there is no download of {id} for this computer"));
        };
        eprintln!("==> {}", entry.component.name);
        let mut command = script.command();
        command.env("XDG_DATA_HOME", data);
        let (sender, said) = mpsc::channel();
        let job = Job::start(&mut command, move |what| drop(sender.send(what)));
        let _job = job.map_err(|e| e.to_string())?;
        let end = said.into_iter().find_map(|what| match what {
            What::Ended(result) => Some(result),
            _ => None,
        });
        end.unwrap_or_else(|| Err("it ended without a word".to_owned()))
            .map_err(|e| format!("{id}: {e}"))?;
        if !entry.is_downloaded(folder) {
            return Err(format!("{id} isn’t where it should be"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_packages() {
        let all = packages("apt", &[]).unwrap();
        assert!(all.contains(&"ffmpeg") && all.contains(&"opensnitch"));
        assert!(
            !packages("apt", &["opensnitch"])
                .unwrap()
                .contains(&"opensnitch")
        );
        assert!(packages("apt", &["no-such-thing"]).is_err());
        assert!(packages("no-such-thing", &[]).is_err());
    }

    #[test]
    fn only_into_a_folder_of_ours() {
        assert!(download(Path::new("/usr/lib"), &["roboto"]).is_err());
        assert!(download(Path::new("byo"), &["roboto"]).is_err());
        assert!(download(Path::new("/nonexistent/byo"), &["git"]).is_err());
    }
}
