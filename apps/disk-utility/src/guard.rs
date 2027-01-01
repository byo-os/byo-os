//! What may be done with which disk. The window asks before it offers something, and the thread that does it asks again right
//! before, with what the system says then.

use crate::model::{Abilities, Disk, Lock, Taken, Volume};
use byo_kit::{tr, tr_later, tr_now};

/// Something that can be done, without the details
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Mount,
    Unmount,
    Unlock,
    Eject,
    Check,
    Repair,
    Rename,
    Erase,
    Partition,
    SaveImage,
    Restore,
}

pub const CHANGED: &str = tr_later!(
    "The disk was disconnected or has changed in the meantime. Nothing was changed. Check the disk, then try again."
);

const SYSTEM: &str = tr_later!("Your computer is running from this disk.");
const SYSTEM_VOLUME: &str = tr_later!("This volume is needed by the system.");
const READ_ONLY: &str = tr_later!("This disk is read-only.");
const NO_VOLUME: &str = tr_later!("Select a volume first.");
const UNSUPPORTED: &str = tr_later!("This isn’t supported for this volume.");

/// Whether something may be done with a disk, or a volume on it, and why not
pub fn may(
    what: What,
    disk: &Disk,
    volume: Option<&Volume>,
    can: &Abilities,
) -> Result<(), String> {
    let no = |why: &str| Err(why.to_owned());
    let writes = matches!(
        what,
        What::Repair | What::Rename | What::Erase | What::Partition | What::Restore
    );
    if writes && disk.is_read_only {
        return no(tr_now!(READ_ONLY));
    }
    match (what, volume) {
        (What::Eject, _) if disk.is_system => no(tr_now!(SYSTEM)),
        (What::Eject, _) if !disk.can_eject => no(tr!("This disk can’t be ejected.")),
        (What::Eject, _) => free(disk, None),
        // There can be changes next to what the system needs. The plan checks each of them.
        (What::Partition, _) if disk.scheme.is_none() => no(tr!(
            "This disk has no partition map. Erase the disk to create one."
        )),
        (What::Partition, _) => Ok(()),
        (What::Erase | What::Restore | What::SaveImage, None) => match disk.is_system {
            true => no(tr_now!(SYSTEM)),
            false => free(disk, None),
        },
        (_, None) => no(tr_now!(NO_VOLUME)),
        (What::Mount, Some(v)) => match (v.lock, v.can_mount, v.is_mounted()) {
            (Lock::Locked, ..) => no(tr!("Unlock this volume first.")),
            (_, false, _) => no(tr!("This volume has no file system that can be mounted.")),
            (_, _, true) => no(tr!("This volume is already mounted.")),
            _ => Ok(()),
        },
        (What::Unmount, Some(v)) if v.is_system => no(tr_now!(SYSTEM_VOLUME)),
        (What::Unmount, Some(v)) if !v.is_mounted() => no(tr!("This volume isn’t mounted.")),
        (What::Unmount, _) => Ok(()),
        (What::Unlock, Some(v)) => match v.lock {
            Lock::Locked => Ok(()),
            _ => no(tr!("This volume isn’t locked.")),
        },
        // Without unmounting it, only some systems can look at it.
        (What::Check, Some(v)) if v.is_system && !can.is_live => no(tr_now!(SYSTEM_VOLUME)),
        (What::Check, Some(v)) if !v.can_check => no(tr_now!(UNSUPPORTED)),
        (What::Check, _) => Ok(()),
        (_, Some(v)) if v.is_system => no(tr_now!(SYSTEM_VOLUME)),
        (What::Repair, Some(v)) if !v.can_repair => no(tr_now!(UNSUPPORTED)),
        (What::Rename, Some(v)) if !v.can_rename => no(tr_now!(UNSUPPORTED)),
        (What::Repair | What::Rename, _) => Ok(()),
        (What::Restore | What::SaveImage, Some(v)) if !v.is_partition => {
            no(tr!("Select a disk or partition first."))
        }
        (What::Erase | What::Restore | What::SaveImage, Some(v)) => free(disk, Some(v)),
    }
}

/// Those that belong to something: all of a disk, or a volume with what is in it
pub fn inside<'a>(disk: &'a Disk, volume: Option<&Volume>) -> Vec<&'a Volume> {
    let id = volume.map(|v| &v.id);
    let is_it = |v: &&Volume| id.is_none_or(|id| v.id == *id || v.container.as_ref() == Some(id));
    disk.volumes.iter().filter(is_it).collect()
}

/// Whether nobody uses it, except for file systems, which can be unmounted
fn free(disk: &Disk, volume: Option<&Volume>) -> Result<(), String> {
    for volume in inside(disk, volume) {
        if volume.is_system {
            return Err(tr_now!(SYSTEM_VOLUME).to_owned());
        }
        if volume.taken != Taken::No {
            return Err(volume.taken.problem(volume.title()));
        }
    }
    Ok(())
}

/// Find what someone meant among what there is now. Everything on the disk has to be as they have seen it.
pub fn find<'a>(
    meant: &Disk,
    volume: Option<&str>,
    now: &'a [Disk],
) -> Result<(&'a Disk, Option<&'a Volume>), String> {
    let disk = now.iter().find(|d| d.is_unchanged(meant));
    let disk = disk.ok_or_else(|| tr_now!(CHANGED).to_owned())?;
    let Some(id) = volume else {
        return Ok((disk, None));
    };
    let volume = disk.volume(id).ok_or_else(|| tr_now!(CHANGED).to_owned())?;
    Ok((disk, Some(volume)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::disk;

    #[test]
    fn the_disk_of_the_system() {
        let mut one = disk();
        one.is_system = true;
        one.volumes[0].is_system = true;
        one.volumes[0].mounts.push("/".into());
        let can = Abilities::default();
        let all = |what, volume| may(what, &one, volume, &can);
        for what in [What::Erase, What::Restore, What::SaveImage, What::Eject] {
            assert_eq!(all(what, None), Err(SYSTEM.into()), "{what:?}");
        }
        let system = Some(&one.volumes[0]);
        for what in [
            What::Erase,
            What::Restore,
            What::SaveImage,
            What::Unmount,
            What::Check,
            What::Repair,
            What::Rename,
        ] {
            assert_eq!(all(what, system), Err(SYSTEM_VOLUME.into()), "{what:?}");
        }
        // Another one on the same disk
        assert_eq!(all(What::Erase, Some(&one.volumes[1])), Ok(()));
        let live = Abilities {
            is_live: true,
            ..Abilities::default()
        };
        assert_eq!(may(What::Check, &one, system, &live), Ok(()));
    }

    #[test]
    fn what_others_use() {
        let mut one = disk();
        let can = Abilities::default();
        assert_eq!(may(What::Erase, &one, None, &can), Ok(()));
        one.volumes[0].taken = Taken::Swap;
        assert!(may(What::Erase, &one, None, &can).is_err());
        assert!(may(What::Eject, &one, None, &can).is_err());
        // It is in the container that someone wants to erase.
        one.volumes[0].container = Some("b1".into());
        assert!(may(What::Erase, &one, Some(&one.volumes[1]), &can).is_err());
        let mut one = disk();
        one.is_read_only = true;
        for what in [What::Erase, What::Partition, What::Restore] {
            assert_eq!(may(what, &one, None, &can), Err(READ_ONLY.into()));
        }
        assert_eq!(may(What::SaveImage, &one, None, &can), Ok(()));
    }

    #[test]
    fn mounting() {
        let mut one = disk();
        let can = Abilities::default();
        assert_eq!(may(What::Mount, &one, Some(&one.volumes[0]), &can), Ok(()));
        assert!(may(What::Unmount, &one, Some(&one.volumes[0]), &can).is_err());
        assert!(may(What::Mount, &one, None, &can).is_err());
        one.volumes[0].lock = Lock::Locked;
        let locked = Some(&one.volumes[0]);
        assert!(may(What::Mount, &one, locked, &can).is_err());
        assert_eq!(may(What::Unlock, &one, locked, &can), Ok(()));
    }

    #[test]
    fn finding_it_again() {
        let seen = disk();
        let mut now = [disk(), disk()];
        now[0].id = "other".into();
        let (found, volume) = find(&seen, Some("b1"), &now).unwrap();
        assert_eq!((&*found.id, &*volume.unwrap().id), ("b", "b1"));
        // Another stick has got the name in the meantime.
        now[1].serial = "S2".into();
        assert_eq!(find(&seen, None, &now), Err(CHANGED.into()));
        assert_eq!(find(&seen, None, &[]), Err(CHANGED.into()));
    }
}
