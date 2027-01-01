//! Sizes and sentences for people. See `services/WORDING.md`.

use byo_kit::formats;
use byo_kit::page::cut;
use byo_kit::{tr, tr_later, tr_now, trn};

use crate::guard::What;
use crate::model::{Disk, Lock, Scheme, Volume, label_of};
use crate::plan::Change;
use crate::work::{Act, Op, Outcome};

/// What someone has typed, such as `20`, `1.5 TB` or `500mb`. Without a unit, it is GB.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let at = text.find(|c: char| c.is_alphabetic()).unwrap_or(text.len());
    let (number, unit) = text.split_at(at);
    let number: f64 = number.trim().replace(',', ".").parse().ok()?;
    let factor = match &*unit.trim().to_lowercase() {
        // As `formats::bytes` writes them in some languages, too
        "" | "g" | "gb" | "go" | "гб" | "ג״ב" => 1e9,
        "b" => 1.0,
        "k" | "kb" | "ko" | "кб" | "ק״ב" => 1e3,
        "m" | "mb" | "mo" | "мб" | "מ״ב" => 1e6,
        "t" | "tb" | "to" | "тб" | "ט״ב" => 1e12,
        "kib" => 1024.0,
        "mib" => 1_048_576.0,
        "gib" => 1_073_741_824.0,
        "tib" => 1_099_511_627_776.0,
        _ => return None,
    };
    let bytes = number * factor;
    (1.0..1e18).contains(&bytes).then_some(bytes as u64)
}

/// Names can have anything in them, and be long.
fn name(text: &str) -> String {
    let shown = |c: char| if c.is_control() { '\u{fffd}' } else { c };
    cut(&text.chars().map(shown).collect::<String>(), 80)
}

/// Which disk it is, so that nobody takes it for another one
pub fn which(disk: &Disk) -> String {
    let mut all = vec![
        name(disk.title()),
        formats::bytes(disk.size),
        disk.device.clone(),
    ];
    if !disk.serial.is_empty() {
        all.push(tr!("serial number {number}", number = name(&disk.serial)));
    }
    all.join(", ")
}

/// What is in a volume, and how much
fn content(volume: &Volume) -> String {
    let mut facts = Vec::new();
    match (volume.lock, &*volume.format) {
        (Lock::Locked, _) => facts.push(tr!("encrypted").to_owned()),
        (_, "") => {}
        (_, format) => facts.push(label_of(format).to_owned()),
    }
    facts.push(match volume.used {
        Some(used) =>
        // Translators: {part} is such as “3.1 of 16.0 GB”
        {
            tr!("{part} used", part = formats::part(used, volume.size))
        }
        None => formats::bytes(volume.size),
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
        more => lines.push(trn!(
            "and {count} more volume",
            "and {count} more volumes",
            more
        )),
    }
    lines.join("\n")
}

const FOREVER: &str = tr_later!("You can’t undo this action.");

/// A question before something is done: the title, the text, and the button. `None` if nothing has to be asked.
pub fn question(op: &Op) -> Option<(String, String, &'static str)> {
    let (disk, volume) = (&op.disk, op.target());
    let title = name(op.title());
    let on = match volume {
        Some(_) =>
        // Translators: {disk} is the disk that a volume is on, with its size and so on
        {
            tr!("On {disk}.", disk = which(disk))
        }
        None => format!("{}.", which(disk)),
    };
    let all = crate::guard::inside(disk, volume);
    let forever = tr_now!(FOREVER);
    let mut end = forever.to_owned();
    if all.iter().any(|v| v.is_mounted()) {
        end = format!("{end} {}", tr!("Mounted volumes will be unmounted first."));
    }
    let what_goes = match contents(disk, volume) {
        all if all.is_empty() => format!("{} {forever}", tr!("Everything on it will be deleted.")),
        all => format!(
            "{}\n{all}\n\n{end}",
            tr!("This will be deleted, with all files on it:")
        ),
    };
    Some(match &op.act {
        Act::Erase { .. } => (
            tr!("Erase “{title}”?", title),
            format!("{on}\n\n{what_goes}"),
            tr!("Erase"),
        ),
        Act::Restore(path) => {
            let image = name(&path.file_name().unwrap_or_default().to_string_lossy());
            let text = format!("{on}\n\n{what_goes}");
            let title = tr!(
                "Replace everything on “{title}” with “{image}”?",
                title,
                image
            );
            (title, text, tr!("Restore"))
        }
        Act::Partition(changes) => {
            let list: Vec<_> = changes.iter().map(planned).collect();
            let is_deleting = changes.iter().any(|c| matches!(c, Change::Delete { .. }));
            let end = match is_deleting {
                true => format!(
                    "{} {forever}",
                    tr!("All files on deleted partitions will be lost.")
                ),
                false => tr!(
                    "Back up your files first. Don’t disconnect the disk or turn off the \
                          computer until this is finished."
                )
                .to_owned(),
            };
            let title = tr!("Apply changes to “{title}”?", title);
            (
                title,
                format!("{on}\n\n{}\n\n{end}", list.join("\n")),
                tr!("Apply"),
            )
        }
        Act::Check => {
            let text = match all.iter().any(|v| v.is_mounted() && !v.is_system) {
                true => {
                    tr!(
                        "First Aid checks the file system for errors. The volume may be unavailable until this is finished."
                    )
                }
                false => tr!("First Aid checks the file system for errors."),
            };
            (
                tr!("Run First Aid on “{title}”?", title),
                text.to_owned(),
                // Translators: the button that starts First Aid
                tr!("Run"),
            )
        }
        Act::Repair => {
            let text = tr!(
                "First Aid found errors in the file system. Repairing it can delete damaged files. \
                 If you need files on this volume, copy them to another disk first."
            );
            let text = format!("{on}\n\n{text}");
            (tr!("Repair “{title}”?", title), text, tr!("Repair"))
        }
        _ => return None,
    })
}

/// A line of a plan
pub fn planned(change: &Change) -> String {
    match change {
        Change::Delete {
            name: n, size: s, ..
        } => tr!(
            "Delete “{name}” ({size})",
            name = name(n),
            size = formats::bytes(*s)
        ),
        Change::Add {
            size: s,
            format,
            name: n,
            ..
        } => match &**n {
            "" => tr!(
                "Add a partition ({format}, {size})",
                format = format.label,
                size = formats::bytes(*s)
            ),
            n => tr!(
                "Add “{name}” ({format}, {size})",
                name = name(n),
                format = format.label,
                size = formats::bytes(*s)
            ),
        },
        Change::Resize {
            name: n, from, to, ..
        } => {
            tr!(
                "Resize “{name}” from {old} to {new}",
                name = name(n),
                old = formats::bytes(*from),
                new = formats::bytes(*to)
            )
        }
    }
}

/// The same while it is done
pub fn doing(change: &Change) -> String {
    match change {
        Change::Delete { name: n, .. } => tr!("Deleting “{name}”", name = name(n)),
        Change::Add { name: n, .. } if n.is_empty() => tr!("Adding a partition").to_owned(),
        Change::Add { name: n, .. } => tr!("Adding “{name}”", name = name(n)),
        Change::Resize { name: n, .. } => tr!("Resizing “{name}”", name = name(n)),
    }
}

/// What goes on, for a task
pub fn working(op: &Op) -> String {
    let title = name(op.title());
    match &op.act {
        Act::Mount => tr!("Mounting “{title}”", title),
        Act::Unmount => tr!("Unmounting “{title}”", title),
        Act::Unlock(_) => tr!("Unlocking “{title}”", title),
        Act::Eject => tr!("Ejecting “{title}”", title),
        Act::Check => tr!("Checking “{title}”", title),
        Act::Repair => tr!("Repairing “{title}”", title),
        Act::Rename(_) => tr!("Renaming “{title}”", title),
        Act::Erase { .. } => tr!("Erasing “{title}”", title),
        Act::Partition(_) => tr!("Partitioning “{title}”", title),
        Act::SaveImage(_) => tr!("Creating an image of “{title}”", title),
        Act::Restore(_) => tr!("Restoring “{title}”", title),
    }
}

/// What to say about something that is over, if people can't see that anyway
pub fn ended(op: &Op, outcome: Outcome) -> Option<String> {
    let title = name(op.title());
    Some(match (outcome, op.act.what()) {
        (Outcome::Stopped, What::Restore) => {
            tr!(
                "Restoring “{title}” was canceled. The disk has to be erased before it can be used.",
                title
            )
        }
        (Outcome::Stopped, _) => return None,
        (Outcome::Healthy, What::Repair) => tr!("“{title}” was repaired.", title),
        (Outcome::Healthy, _) => tr!("“{title}” appears to be OK.", title),
        (Outcome::Damaged, _) => tr!(
            "“{title}” couldn’t be repaired. Copy your files to another disk, then erase the volume.",
            title
        ),
        (Outcome::Done, What::SaveImage) => tr!("The image of “{title}” was created.", title),
        (Outcome::Done, What::Restore) => tr!("“{title}” was restored.", title),
        (Outcome::Done, _) => return None,
    })
}

pub fn failed(op: &Op, why: &str) -> String {
    let title = name(op.title());
    let what = match op.act {
        Act::Mount => tr!("“{title}” couldn’t be mounted.", title),
        Act::Unmount => tr!("“{title}” couldn’t be unmounted.", title),
        Act::Unlock(_) => tr!("“{title}” couldn’t be unlocked.", title),
        Act::Eject => tr!("“{title}” couldn’t be ejected.", title),
        Act::Check => tr!("“{title}” couldn’t be checked.", title),
        Act::Repair => tr!("“{title}” couldn’t be repaired.", title),
        Act::Rename(_) => tr!("“{title}” couldn’t be renamed.", title),
        Act::Erase { .. } => tr!("“{title}” couldn’t be erased.", title),
        Act::Partition(_) => tr!("“{title}” couldn’t be partitioned.", title),
        Act::SaveImage(_) => tr!("The image of “{title}” couldn’t be created.", title),
        Act::Restore(_) => tr!("“{title}” couldn’t be restored.", title),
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
    disk.scheme.map_or(tr!("None"), Scheme::label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GIB;
    use crate::model::tests::disk;

    #[test]
    fn sizes() {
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
            "“Name b1” (ext4, 5.4 of 21.5 GB used)",
            "“Name b2” (ext4, 10.7 GB)",
            "unmounted first",
            "can’t undo",
        ] {
            assert!(text.contains(part), "no {part:?} in {text}");
        }
        assert_eq!(
            parse_size(&formats::bytes(1_500_000_000)),
            Some(1_500_000_000)
        );
        for language in ["fr", "ru", "he", "de"] {
            let text = byo_kit::localized::within(language, || formats::bytes(1_500_000_000));
            assert_eq!(parse_size(&text), Some(1_500_000_000), "{text}");
        }
        let (_, text, _) = question(&op(Some("b2"), restore())).unwrap();
        assert!(!text.contains("Name b1") && !text.contains("unmounted"));
        assert!(question(&op(Some("b2"), Act::Mount)).is_none());
    }
}
