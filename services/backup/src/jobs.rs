//! What the service has others do in threads, and what comes back.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::out::{SharedOut, val};

use crate::config::{Kind, Memory, Place};
use crate::disk;
use crate::engine::{Found, Progress, Stop, Trouble, unstoppable};
use crate::link::Link;
use crate::look::Address;
use crate::password::Password;
use crate::restore::{self, Counts, If, Staging};
use crate::source::Source;
use crate::what::{self, Choice, Size};
use crate::work::{Order, Problem, Step, Tools};

/// So many computers with the same name can have backups on one disk.
const MOST_NAMES: usize = 9;

pub enum Work {
    /// Which places are there, and whether restic is
    Look(Vec<Place>),
    Backup {
        id: String,
        order: Box<Order>,
        stop: Stop,
    },
    /// Make a repository, or open one. Without a password, there has to be a sealed one.
    SetUp {
        seq: u64,
        place: Box<Place>,
        password: Option<Password>,
        stop: Stop,
    },
    Measure(Choice),
    Moments {
        seq: u64,
        place: String,
        path: String,
        is_folder: bool,
    },
    Restore(Restore),
    Info {
        seq: u64,
        device: String,
        name: String,
    },
    Disks(u64),
    Seal(Password),
    /// The snapshots of a place that is only read here
    List(Box<Place>, Password),
}

#[derive(Debug, Clone)]
pub struct Restore {
    pub seq: u64,
    /// The number of its task
    pub number: u64,
    pub from: Vec<Address>,
    /// Without one, each goes back to where it was.
    pub to: Option<PathBuf>,
    pub how: If,
    /// Not the folders themselves, but all that is in them
    pub is_content: bool,
    pub stop: Stop,
}

/// What was restored: where the first one is, and how many files couldn't be
#[derive(Debug, Default, PartialEq)]
pub struct Back {
    pub path: PathBuf,
    pub counts: Counts,
    pub problems: u64,
}

pub struct Looked {
    pub tools: Option<Tools>,
    /// Where the places that are there are now
    pub folders: Vec<PathBuf>,
    /// Whether they are there, and how much space is free of how much
    pub places: BTreeMap<String, (bool, Option<(u64, u64)>)>,
}

pub enum Done {
    Looked(Looked),
    Backup(String, Box<Memory>, Result<(), Problem>),
    /// With the ID of the repository, and the password that has opened it
    SetUp(u64, Box<Place>, Result<(String, Password), Problem>),
    Measured(Option<(Size, Vec<Size>)>),
    Restored(Restore, Result<Back, Problem>),
    Sealed(Option<String>),
    Listed(String, Result<Vec<Found>, Problem>),
}

/// What comes while something is still going on
pub enum Now {
    Backup(String, Step),
    Restore(u64, Progress),
}

/// Everything that is needed in threads
#[derive(Clone)]
pub struct Hands {
    pub out: SharedOut,
    pub source: Source,
    pub link: Link,
    /// Finds restic, and makes the rest
    pub tools: std::sync::Arc<dyn Fn() -> Option<Tools> + Send + Sync>,
}

pub fn error_props(problem: &Problem, name: &str) -> Vec<Prop> {
    vec![
        val("error", problem.word().to_owned()),
        val("message", problem.text(name)),
    ]
}

/// The repository in a folder that someone has chosen: this one, or the only one that is in it
fn repository_in(path: &Path) -> Option<PathBuf> {
    let is_one = |p: &PathBuf| p.join("config").is_file() && p.join("keys").is_dir();
    if is_one(&path.to_owned()) {
        return Some(path.to_owned());
    }
    let folders = fs::read_dir(path).ok()?.flatten().take(1000);
    let mut all = folders.map(|e| e.path()).filter(is_one);
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// Replace the path of a place, which is one on its disk if it has one.
fn with_path(place: &Place, path: &Path) -> Option<Place> {
    let text = |p: &Path| p.to_str().map(str::to_owned);
    Some(match disk::of(path) {
        Some((disk, rest)) => Place {
            kind: Kind::Disk,
            disk: disk.id,
            path: text(&rest)?,
            ..place.clone()
        },
        None => Place {
            kind: Kind::Folder,
            disk: String::new(),
            path: text(path)?,
            ..place.clone()
        },
    })
}

impl Hands {
    pub fn run(&self, work: Work, now: &(dyn Fn(Now) + Sync)) -> Option<Done> {
        let tools = || (self.tools)().ok_or(Problem::Engine(Trouble::Missing));
        Some(match work {
            Work::Look(places) => {
                let tools = (self.tools)();
                let look = |p: &Place| {
                    let found = tools.as_ref().map(|t| (t.is_there(p), t.space(p)));
                    (p.id.clone(), found.unwrap_or_default())
                };
                let folders = tools
                    .iter()
                    .flat_map(|t| places.iter().filter_map(move |p| t.folder_of(p)));
                Done::Looked(Looked {
                    folders: folders.collect(),
                    places: places.iter().map(look).collect(),
                    tools,
                })
            }
            Work::Backup { id, order, stop } => {
                let tell = |step| now(Now::Backup(id.clone(), step));
                let (memory, result) = match tools() {
                    Ok(tools) => tools.backup(*order, &stop, &tell),
                    Err(e) => (order.memory, Err(e)),
                };
                Done::Backup(id, Box::new(memory), result)
            }
            Work::SetUp {
                seq,
                mut place,
                password,
                stop,
            } => {
                let result = tools().and_then(|t| self.set_up(&t, &mut place, password, &stop));
                Done::SetUp(seq, place, result)
            }
            Work::Measure(choice) => Done::Measured(what::measure(&choice, &unstoppable())),
            Work::Moments {
                seq,
                place,
                path,
                is_folder,
            } => {
                let result = self
                    .source
                    .moments(&place, &path, is_folder, &unstoppable());
                let props = match result {
                    Ok(all) => {
                        let lines = |f: &dyn Fn(&crate::look::Moment) -> String| {
                            all.iter().map(f).collect::<Vec<_>>().join("\n")
                        };
                        vec![
                            val("times", lines(&|m| m.time.to_string())),
                            val("sizes", lines(&|m| m.size.to_string())),
                            val(
                                "places",
                                lines(&|m| self.source.address(&place, m.time, &path)),
                            ),
                        ]
                    }
                    Err(problem) => error_props(&problem, &place),
                };
                self.answer("moments", seq, &props);
                return None;
            }
            Work::Restore(restore) => {
                let result = self.restore(&restore, now);
                Done::Restored(restore, result)
            }
            Work::Info { seq, device, name } => {
                let props = match tools().and_then(|t| t.info(&device)) {
                    Ok(info) => {
                        let left = info.quota.saturating_sub(info.used);
                        let lines = |f: &dyn Fn(&crate::hosting::Stored) -> String| {
                            info.stores.iter().map(f).collect::<Vec<_>>().join("\n")
                        };
                        vec![
                            val("quota", info.quota.to_string()),
                            val("used", info.used.to_string()),
                            val("free", info.free.unwrap_or(left).to_string()),
                            val("devices", lines(&|s| s.device.clone())),
                            val("names", lines(&|s| s.name.clone())),
                            val("sizes", lines(&|s| s.bytes.to_string())),
                            val("seen", lines(&|s| s.seen.to_string())),
                        ]
                    }
                    Err(problem) => error_props(&problem, &name),
                };
                self.answer("space", seq, &props);
                return None;
            }
            Work::Disks(seq) => {
                let all = disk::candidates();
                let lines = |f: &dyn Fn(&disk::Disk) -> String| {
                    all.iter()
                        .map(|d| f(d).replace('\n', " "))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let space =
                    |d: &disk::Disk| crate::store::shelf::space(&d.path).unwrap_or_default();
                let props = [
                    val("paths", lines(&|d| d.path.to_string_lossy().into_owned())),
                    val("names", lines(&|d| d.name.clone())),
                    val("free", lines(&|d| space(d).0.to_string())),
                    val("sizes", lines(&|d| space(d).1.to_string())),
                ];
                self.answer("disks", seq, &props);
                return None;
            }
            Work::Seal(password) => Done::Sealed(self.link.seal(password.text())),
            Work::List(place, password) => {
                let found = tools().and_then(|t| t.snapshots(&place, &password, &unstoppable()));
                Done::Listed(place.id, found)
            }
        })
    }

    fn answer(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn set_up(
        &self,
        tools: &Tools,
        place: &mut Place,
        password: Option<Password>,
        stop: &Stop,
    ) -> Result<(String, Password), Problem> {
        if place.kind == Kind::Device {
            let password = match password {
                Some(password) => password,
                None => {
                    let sealed = tools.sealed(&place.device, &place.of)?;
                    self.unseal(sealed)?
                }
            };
            return Ok((tools.set_up(place, &password, stop)?, password));
        }
        let path = PathBuf::from(&place.path);
        if place.read_only {
            let path = repository_in(&path).ok_or(Trouble::NoRepository)?;
            *place = with_path(place, &path).ok_or(Problem::Away)?;
            let password = match password {
                Some(password) => password,
                None => self.unseal(tools.sealed_here(place))?,
            };
            return Ok((tools.set_up(place, &password, stop)?, password));
        }
        let password = password.ok_or(Trouble::WrongPassword)?;
        if !path.is_dir() {
            return Err(Problem::Away);
        }
        let base = format!("Backup of {}", computer_name());
        let mut last = Problem::Other;
        // Another computer with the same name may have one there, too.
        for name in byo_kit::files::names(&base, true).take(MOST_NAMES) {
            let there = with_path(place, &path.join(name)).ok_or(Problem::Away)?;
            match tools.set_up(&there, &password, stop) {
                Ok(id) => {
                    *place = there;
                    return Ok((id, password));
                }
                Err(e @ (Problem::Other | Problem::Engine(Trouble::WrongPassword))) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    fn unseal(&self, sealed: Option<String>) -> Result<Password, Problem> {
        let text = sealed.and_then(|s| self.link.unseal(&s));
        let password = text.and_then(|t| Password::read(&t));
        password.ok_or(Trouble::WrongPassword.into())
    }

    fn restore(&self, restore: &Restore, now: &(dyn Fn(Now) + Sync)) -> Result<Back, Problem> {
        let mut back = Back::default();
        for from in &restore.from {
            let one = self.restore_one(restore, from, now)?;
            if back.path.as_os_str().is_empty() {
                back.path = one.path;
            }
            back.counts.restored += one.counts.restored;
            back.counts.same += one.counts.same;
            back.counts.renamed += one.counts.renamed;
            back.counts.replaced += one.counts.replaced;
            back.problems += one.problems;
        }
        Ok(back)
    }

    fn restore_one(
        &self,
        restore: &Restore,
        from: &Address,
        now: &(dyn Fn(Now) + Sync),
    ) -> Result<Back, Problem> {
        let to = match &restore.to {
            Some(to) => to.clone(),
            None => {
                let (above, _) = from.split().ok_or(Trouble::Gone)?;
                // The folder that it was in may be gone, too.
                fs::create_dir_all(above)?;
                PathBuf::from(above)
            }
        };
        if !to.is_dir() {
            return Err(Problem::Away);
        }
        let staging = Staging::new(&to)?;
        let mut progress = |p| now(Now::Restore(restore.number, p));
        let mut address = from.clone();
        if restore.is_content {
            // The path is that of the folder, and nothing in it is chosen.
            address.path = format!("{}/", address.path.trim_end_matches('/'));
        }
        let problems = self
            .source
            .fetch(&address, staging.path(), &restore.stop, &mut progress)?;
        let mut counts = Counts::default();
        let path = if restore.is_content {
            restore::settle_all(staging.path(), &to, restore.how, &mut counts)?;
            to
        } else {
            let (_, name) = from.split().ok_or(Trouble::Gone)?;
            restore::settle(
                &staging.path().join(name),
                &to.join(name),
                false,
                &mut counts,
            )?
        };
        Ok(Back {
            path,
            counts,
            problems,
        })
    }
}

/// What this computer is called, as part of the name of a folder
fn computer_name() -> String {
    let system = rustix::system::uname();
    let name = system.nodename().to_string_lossy().into_owned();
    let name = name.split('.').next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '/')
        .take(64)
        .collect();
    match name.as_str() {
        "" => "Computer".to_owned(),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn finding_a_repository() {
        let folder = Folder::new("find");
        let make = |name: &str| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.join("keys")).unwrap();
            fs::write(path.join("config"), "").unwrap();
            path
        };
        assert_eq!(repository_in(folder.path()), None);
        let first = make("Backup of a");
        assert_eq!(repository_in(folder.path()), Some(first.clone()));
        assert_eq!(repository_in(&first), Some(first));
        // Nobody can say which one.
        make("Backup of b");
        assert_eq!(repository_in(folder.path()), None);
        assert!(!computer_name().is_empty());
    }
}
