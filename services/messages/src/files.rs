//! Files of messages. A message only says what they are called and how large they are. `byo-transfer` has the rest: it
//! offers each of them to the devices of the others, and says what has become of that in its `transfer` objects.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use byo::tree::ObjectTree;
use byo_kit::objects::{is, text};
use byo_kit::out::{flag, val};
use byo_kit::{tr, trn};
use byo_peers::Asker;

use crate::id::Id;
use crate::wire::{File, MOST_FILES, file_name};

/// The object of `byo-transfer` that takes requests
const TRANSFERS: &str = "transfer:files";

/// Who sends files, and takes those that are offered
pub trait Files {
    /// Offer a file to these devices. `key` is what its transfer is `for`, here and there.
    fn send(&self, key: &str, path: &Path, devices: &[String]);
    /// Get one that was offered.
    fn accept(&self, transfer: &str);
}

/// `byo-transfer`
impl Files for Asker {
    fn send(&self, key: &str, path: &Path, devices: &[String]) {
        let Some(path) = path.to_str() else { return };
        let to: Vec<_> = devices.iter().map(|d| format!("device:{d}")).collect();
        let props = [
            val("to", to.join("\n")),
            val("paths", path),
            val("for", key),
            // Chat shows how far it is.
            flag("quiet"),
        ];
        self.say("send-for", TRANSFERS, &props);
    }

    fn accept(&self, transfer: &str) {
        self.say("accept", TRANSFERS, &[val("transfer", transfer)]);
    }
}

/// How it is with a file that comes or goes
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transfer {
    pub id: String,
    pub device: String,
    /// It comes from the other device.
    pub is_incoming: bool,
    /// As in `TRANSFER.md`: `asks` until it is accepted, then `active`, `waiting`, `paused`, `done` and so on
    pub state: String,
    pub done: i64,
    pub total: i64,
    pub path: Option<PathBuf>,
}

/// What a transfer is for: which file of which message
pub fn key(message: &str, n: usize) -> String {
    format!("{message}/{n}")
}

fn read_key(key: &str) -> Option<(Id, i64)> {
    let (message, n) = key.split_once('/')?;
    let n = n
        .parse()
        .ok()
        .filter(|n| (0..MOST_FILES as i64).contains(n))?;
    Some((message.parse().ok()?, n))
}

/// All transfers that are for messages. Only the device that has written a message can send files for it.
pub fn transfers(tree: &ObjectTree) -> BTreeMap<(String, i64), Vec<Transfer>> {
    let mut all: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for object in tree.objects_of_type("transfer") {
        let Some((message, n)) = read_key(text(object, "for")) else {
            continue;
        };
        let device = text(object, "device");
        let device = device.rsplit(':').next().unwrap_or_default();
        let is_incoming = text(object, "direction") == "in" || is(object, "incoming");
        if is_incoming && message.device != device {
            continue;
        }
        let number = |name| text(object, name).parse().unwrap_or(0).max(0);
        let path = text(object, "path").lines().next().map(PathBuf::from);
        let transfer = Transfer {
            id: object.id.clone(),
            device: device.to_owned(),
            is_incoming,
            state: text(object, "state").to_owned(),
            done: number("done"),
            total: number("total"),
            path: path.filter(|p| p.is_absolute()),
        };
        all.entry((message.to_string(), n))
            .or_default()
            .push(transfer);
    }
    all
}

/// Look at files that someone wants to send.
pub fn look_at(paths: &[PathBuf]) -> Result<Vec<File>, String> {
    let look = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = file_name(&name);
        let found = std::fs::metadata(path).map_err(|_| tr!("“{name}” can’t be read.", name))?;
        if !found.is_file() || !path.is_absolute() {
            return Err(tr!(
                "“{name}” isn’t a file. Compress folders to send them.",
                name
            ));
        }
        let kind = byo_kit::types::by_name(&name)
            .unwrap_or_default()
            .to_owned();
        let size = i64::try_from(found.len()).unwrap_or(i64::MAX);
        Ok(File { name, size, kind })
    };
    if paths.len() > MOST_FILES {
        return Err(trn!(
            "A message can have up to {count} file.",
            "A message can have up to {count} files.",
            MOST_FILES
        ));
    }
    paths.iter().map(look).collect()
}

/// Pictures up to this size come by themselves, if someone wants that.
const SMALL: i64 = 20 * 1000 * 1000;

pub fn comes_by_itself(file: &File) -> bool {
    file.kind.starts_with("image/") && file.size <= SMALL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_files() {
        let mut tree = ObjectTree::new();
        let commands = byo::parser::parse(
            r#"
            +transfer transfer:t1 for="dana-7/0" device=devices:dana direction=in state=done path=/home/a/b.png done=5 total=5
            +transfer transfer:t2 for="dana-7/1" device=devices:deve direction=in state=done path=/home/a/x
            +transfer transfer:t3 for="dana-7/99" device=devices:dana direction=in state=done
            +transfer transfer:t4 device=devices:dana direction=in state=done
            +transfer transfer:t5 for="dme-1/0" device=devices:dana direction=out state=active done=-4
            "#,
        )
        .unwrap();
        tree.apply(&commands, |id| id.to_owned(), |_, _| ());
        let all = transfers(&tree);
        let keys: Vec<_> = all.keys().map(|(m, n)| key(m, *n as usize)).collect();
        assert_eq!(keys, ["dana-7/0", "dme-1/0"]);
        let first = &all[&("dana-7".to_owned(), 0)][0];
        assert_eq!(first.path.as_deref(), Some(Path::new("/home/a/b.png")));
        assert_eq!(all[&("dme-1".to_owned(), 0)][0].done, 0);
    }

    #[test]
    fn what_can_be_sent() {
        let wrong = look_at(&["/surely/not".into()]).unwrap_err();
        assert_eq!(wrong, "“not” can’t be read.");
        assert!(look_at(&["/".into()]).unwrap_err().contains("isn’t a file"));
        assert!(look_at(&vec!["/x".into(); 21]).unwrap_err().contains("20"));
        let big = File {
            kind: "image/png".into(),
            size: SMALL + 1,
            ..File::default()
        };
        assert!(!comes_by_itself(&big));
        assert!(comes_by_itself(&File { size: 5, ..big }));
    }
}
