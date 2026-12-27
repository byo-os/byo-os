//! Sizes and sentences for people. See `services/WORDING.md`.

use byo_kit::page::cut;

use crate::guard::What;
use crate::model::{Disk, Lock, Scheme, Volume, label_of};
use crate::plan::Change;
use crate::work::{Act, Op, Outcome};

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    if value < 1000.0 {
        return format!("{bytes} B");
    }
    let mut unit = "";
    for next in ["kB", "MB", "GB", "TB", "PB"] {
        // Otherwise, it would be “1000 kB”.
        if value < 999.95 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    let text = match value {
        v if v < 99.95 => format!("{v:.1}"),
        v => format!("{v:.0}"),
    };
    format!("{} {unit}", text.strip_suffix(".0").unwrap_or(&text))
}

/// What someone has typed, such as `20`, `1.5 TB` or `500mb`. Without a unit, it is GB.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let at = text.find(|c: char| c.is_alphabetic()).unwrap_or(text.len());
    let (number, unit) = text.split_at(at);
    let number: f64 = number.trim().replace(',', ".").parse().ok()?;
    let factor = match &*unit.trim().to_lowercase() {
        "" | "g" | "gb" => 1e9,
        "b" => 1.0,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "t" | "tb" => 1e12,
        "kib" => 1024.0,
        "mib" => 1_048_576.0,
        "gib" => 1_073_741_824.0,
        "tib" => 1_099_511_627_776.0,
        _ => return None,
    };
    let bytes = number * factor;
    (bytes >= 1.0 && bytes < 1e18).then_some(bytes as u64)
}

/// Names can have anything in them, and be long.
fn name(text: &str) -> String {
    let shown = |c: char| if c.is_control() { '\u{fffd}' } else { c };
    cut(&text.chars().map(shown).collect::<String>(), 80)
}

/// Which disk it is, so that nobody takes it for another one
pub fn which(disk: &Disk) -> String {
    let mut all = vec![name(disk.title()), size(disk.size), disk.device.clone()];
    if !disk.serial.is_empty() {
        all.push(format!("serial number {}", name(&disk.serial)));
    }
    all.join(", ")
}

/// What is in a volume, and how much
fn content(volume: &Volume) -> String {
    let mut facts = Vec::new();
    match (volume.lock, &*volume.format) {
        (Lock::Locked, _) => facts.push("encrypted".to_owned()),
        (_, "") => {}
        (_, format) => facts.push(label_of(format).to_owned()),
    }
    facts.push(match volume.used {
        Some(used) => format!("{} of {} used", size(used), size(volume.size)),
        None => size(volume.size),
    });
    format!("“{}” ({})", name(volume.title()), facts.join(", "))
}

/// All that would be gone
fn contents(disk: &Disk, volume: Option<&Volume>) -> String {
    const MOST: usize = 8;
    let all = crate::guard::inside(disk, volume);
    let mut lines: Vec<_> = all.iter().take(MOST).map(|v| content(v)).collect();
    match all.len().saturating_sub(MOST) {
        0 => {}
        1 => lines.push("and 1 more volume".to_owned()),
        more => lines.push(format!("and {more} more volumes")),
    }
    lines.join("\n")
}

const FOREVER: &str = "You can’t undo this action.";

/// A question before something is done: the title, the text, and the button. `None` if nothing has to be asked.
pub fn question(op: &Op) -> Option<(String, String, &'static str)> {
    let (disk, volume) = (&op.disk, op.target());
    let title = name(op.title());
    let on = match volume {
        Some(_) => format!("On {}.", which(disk)),
        None => format!("{}.", which(disk)),
    };
    let all = crate::guard::inside(disk, volume);
    let unmounts = match all.iter().any(|v| v.is_mounted()) {
        true => " Mounted volumes will be unmounted first.",
        false => "",
    };
    let what_goes = match contents(disk, volume) {
        all if all.is_empty() => format!("Everything on it will be deleted. {FOREVER}"),
        all => format!("This will be deleted, with all files on it:\n{all}\n\n{FOREVER}{unmounts}"),
    };
    Some(match &op.act {
        Act::Erase { .. } => (
            format!("Erase “{title}”?"),
            format!("{on}\n\n{what_goes}"),
            "Erase",
        ),
        Act::Restore(path) => {
            let image = name(&path.file_name().unwrap_or_default().to_string_lossy());
            let text = format!("{on}\n\n{what_goes}");
            let title = format!("Replace everything on “{title}” with “{image}”?");
            (title, text, "Restore")
        }
        Act::Partition(changes) => {
            let list: Vec<_> = changes.iter().map(planned).collect();
            let is_deleting = changes.iter().any(|c| matches!(c, Change::Delete { .. }));
            let end = match is_deleting {
                true => format!("All files on deleted partitions will be lost. {FOREVER}"),
                false => "Back up your files first. Don’t disconnect the disk or turn off the \
                          computer until this is finished."
                    .to_owned(),
            };
            let title = format!("Apply changes to “{title}”?");
            (
                title,
                format!("{on}\n\n{}\n\n{end}", list.join("\n")),
                "Apply",
            )
        }
        Act::Check => {
            let text = match all.iter().any(|v| v.is_mounted() && !v.is_system) {
                true => {
                    "First Aid checks the file system for errors. The volume may be unavailable until this is finished."
                }
                false => "First Aid checks the file system for errors.",
            };
            (
                format!("Run First Aid on “{title}”?"),
                text.to_owned(),
                "Run",
            )
        }
        Act::Repair => {
            let text = format!(
                "{on}\n\nFirst Aid found errors in the file system. Repairing it can delete damaged files. \
                 If you need files on this volume, copy them to another disk first."
            );
            (format!("Repair “{title}”?"), text, "Repair")
        }
        _ => return None,
    })
}

/// A line of a plan
pub fn planned(change: &Change) -> String {
    match change {
        Change::Delete {
            name: n, size: s, ..
        } => format!("Delete “{}” ({})", name(n), size(*s)),
        Change::Add {
            size: s,
            format,
            name: n,
            ..
        } => match &**n {
            "" => format!("Add a partition ({}, {})", format.label, size(*s)),
            n => format!("Add “{}” ({}, {})", name(n), format.label, size(*s)),
        },
        Change::Resize {
            name: n, from, to, ..
        } => {
            format!("Resize “{}” from {} to {}", name(n), size(*from), size(*to))
        }
    }
}

/// The same while it is done
pub fn doing(change: &Change) -> String {
    match change {
        Change::Delete { name: n, .. } => format!("Deleting “{}”", name(n)),
        Change::Add { name: n, .. } if n.is_empty() => "Adding a partition".to_owned(),
        Change::Add { name: n, .. } => format!("Adding “{}”", name(n)),
        Change::Resize { name: n, .. } => format!("Resizing “{}”", name(n)),
    }
}

/// What goes on, for a task
pub fn working(op: &Op) -> String {
    let title = name(op.title());
    match &op.act {
        Act::Mount => format!("Mounting “{title}”"),
        Act::Unmount => format!("Unmounting “{title}”"),
        Act::Unlock(_) => format!("Unlocking “{title}”"),
        Act::Eject => format!("Ejecting “{title}”"),
        Act::Check => format!("Checking “{title}”"),
        Act::Repair => format!("Repairing “{title}”"),
        Act::Rename(_) => format!("Renaming “{title}”"),
        Act::Erase { .. } => format!("Erasing “{title}”"),
        Act::Partition(_) => format!("Partitioning “{title}”"),
        Act::SaveImage(_) => format!("Creating an image of “{title}”"),
        Act::Restore(_) => format!("Restoring “{title}”"),
    }
}

/// What to say about something that is over, if people can't see that anyway
pub fn ended(op: &Op, outcome: Outcome) -> Option<String> {
    let title = name(op.title());
    Some(match (outcome, op.act.what()) {
        (Outcome::Stopped, What::Restore) => {
            format!(
                "Restoring “{title}” was canceled. The disk has to be erased before it can be used."
            )
        }
        (Outcome::Stopped, _) => return None,
        (Outcome::Healthy, What::Repair) => format!("“{title}” was repaired."),
        (Outcome::Healthy, _) => format!("“{title}” appears to be OK."),
        (Outcome::Damaged, _) => format!(
            "“{title}” couldn’t be repaired. Copy your files to another disk, then erase the volume."
        ),
        (Outcome::Done, What::SaveImage) => format!("The image of “{title}” was created."),
        (Outcome::Done, What::Restore) => format!("“{title}” was restored."),
        (Outcome::Done, _) => return None,
    })
}

pub fn failed(op: &Op, why: &str) -> String {
    let title = name(op.title());
    let what = match op.act {
        Act::Mount => format!("“{title}” couldn’t be mounted."),
        Act::Unmount => format!("“{title}” couldn’t be unmounted."),
        Act::Unlock(_) => format!("“{title}” couldn’t be unlocked."),
        Act::Eject => format!("“{title}” couldn’t be ejected."),
        Act::Check => format!("“{title}” couldn’t be checked."),
        Act::Repair => format!("“{title}” couldn’t be repaired."),
        Act::Rename(_) => format!("“{title}” couldn’t be renamed."),
        Act::Erase { .. } => format!("“{title}” couldn’t be erased."),
        Act::Partition(_) => format!("“{title}” couldn’t be partitioned."),
        Act::SaveImage(_) => format!("The image of “{title}” couldn’t be created."),
        Act::Restore(_) => format!("“{title}” couldn’t be restored."),
    };
    format!("{what} {}", name_of_error(why))
}

/// The end of what a program says, as a sentence
fn name_of_error(why: &str) -> String {
    let why = cut(why.trim(), 400);
    match why.ends_with(['.', '…', '!', '?']) {
        true => why,
        false => format!("{why}."),
    }
}

pub fn scheme(disk: &Disk) -> &'static str {
    disk.scheme.map_or("None", Scheme::label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GIB;
    use crate::model::tests::disk;

    #[test]
    fn sizes() {
        assert_eq!(size(500), "500 B");
        assert_eq!(size(1_000_000), "1 MB");
        assert_eq!(size(21_474_836_480), "21.5 GB");
        assert_eq!(size(500_107_862_016), "500 GB");
        assert_eq!(size(999_999_999_999), "1 TB");
        assert_eq!(parse_size("20"), Some(20_000_000_000));
        assert_eq!(parse_size(" 1,5 TB "), Some(1_500_000_000_000));
        assert_eq!(parse_size("500mb"), Some(500_000_000));
        assert_eq!(parse_size("1 GiB"), Some(GIB));
        for wrong in ["", "x", "-5", "5 apples", "0", "nan", "inf", "1e40"] {
            assert_eq!(parse_size(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn questions_say_which_disk() {
        let mut one = disk();
        one.volumes[1].used = Some(5 * GIB);
        one.volumes[1].mounts.push("/media/x".into());
        let op = |volume: Option<&str>, act| Op {
            disk: one.clone(),
            volume: volume.map(str::to_owned),
            act,
        };
        let restore = || Act::Restore("/home/ana/a.img".into());
        let (title, text, button) = question(&op(None, restore())).unwrap();
        assert_eq!(title, "Replace everything on “Example Stick” with “a.img”?");
        assert_eq!(button, "Restore");
        for part in [
            "Example Stick, 107 GB, /dev/b, serial number S1",
            "“Name b1” (ext4, 5.4 GB of 21.5 GB used)",
            "“Name b2” (ext4, 10.7 GB)",
            "unmounted first",
            "can’t undo",
        ] {
            assert!(text.contains(part), "no {part:?} in {text}");
        }
        let (_, text, _) = question(&op(Some("b2"), restore())).unwrap();
        assert!(!text.contains("Name b1") && !text.contains("unmounted"));
        assert!(question(&op(Some("b2"), Act::Mount)).is_none());
    }
}
