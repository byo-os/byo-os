//! Changes to partitions, which are only collected at first. Each is checked against what the disk would look
//! like after those before it, and all of them again right before they are done.

use byo_kit::formats;
use byo_kit::{tr, tr_later, tr_now};

use crate::model::{Disk, Format, MBR_END, Part, Scheme, Taken, Volume, align_down, align_up};

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Delete {
        id: String,
        /// For people to read
        name: String,
        size: u64,
    },
    Add {
        offset: u64,
        size: u64,
        format: &'static Format,
        name: String,
    },
    Resize {
        id: String,
        name: String,
        from: u64,
        to: u64,
    },
}

/// A partition that isn't there yet has an ID that starts like this, with its place.
const NEW: &str = "new-";

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// As it is now
    pub disk: Disk,
    pub changes: Vec<Change>,
    /// As it would be
    preview: Disk,
}

impl Plan {
    pub fn new(disk: Disk) -> Self {
        Self {
            preview: disk.clone(),
            disk,
            changes: Vec::new(),
        }
    }

    /// The same changes to what the disk is now
    pub fn again(disk: Disk, changes: &[Change]) -> Result<Self, String> {
        let mut plan = Self::new(disk);
        for change in changes {
            plan.push(change.clone())?;
        }
        Ok(plan)
    }

    pub fn preview(&self) -> &Disk {
        &self.preview
    }

    pub fn undo(&mut self) {
        self.changes.pop();
        self.draw_again();
    }

    /// They were all possible before.
    fn draw_again(&mut self) {
        self.preview = self.disk.clone();
        for change in &self.changes {
            apply(&mut self.preview, change);
        }
    }

    fn volume(&self, id: &str) -> Result<&Volume, String> {
        let volume = self.preview.volume(id);
        volume.ok_or_else(|| tr!("This partition no longer exists.").to_owned())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let volume = self.volume(id)?;
        if id.starts_with(NEW) {
            // It was never made.
            let offset = volume.offset;
            self.changes
                .retain(|c| !matches!(c, Change::Add { offset: o, .. } if *o == offset));
            self.draw_again();
            return Ok(());
        }
        let change = Change::Delete {
            id: id.to_owned(),
            name: volume.title().to_owned(),
            size: self.disk.volume(id).map_or(volume.size, |v| v.size),
        };
        // Its size doesn't matter any more.
        let is_other = |c: &Change| !matches!(c, Change::Resize { id: i, .. } if i == id);
        if self.changes.iter().all(is_other) {
            return self.push(change);
        }
        let kept: Vec<_> = self
            .changes
            .iter()
            .filter(|c| is_other(c))
            .cloned()
            .collect();
        match Self::again(self.disk.clone(), &kept) {
            Ok(mut plan) => {
                plan.push(change)?;
                *self = plan;
                Ok(())
            }
            // A new one is in the space that it has given away.
            Err(_) => self.push(change),
        }
    }

    pub fn add(
        &mut self,
        offset: u64,
        size: u64,
        format: &'static Format,
        name: &str,
    ) -> Result<(), String> {
        let name = format.check_name(name)?;
        self.push(Change::Add {
            offset,
            size,
            format,
            name,
        })
    }

    /// The sizes that it could have
    pub fn sizes(&self, id: &str) -> Result<(u64, u64), String> {
        let volume = self.volume(id)?;
        if id.starts_with(NEW) {
            return Err(
                tr!("Delete this new partition, then add one with another size.").to_owned(),
            );
        }
        may_change(volume)?;
        if !volume.can_shrink && !volume.can_grow {
            return Err(match &*volume.format {
                "" => tr!("Only partitions with a file system can be resized.").to_owned(),
                format => {
                    let format = crate::model::label_of(format);
                    tr!(
                        "Resizing {format} partitions isn’t supported on this computer.",
                        format
                    )
                }
            });
        }
        let least = match volume.least() {
            Some(least) if volume.can_shrink => least.min(volume.size),
            _ => volume.size,
        };
        let most = match volume.can_grow {
            true => volume.size + self.preview.free_after(volume),
            false => volume.size,
        };
        if least == most && volume.can_shrink && volume.used.is_none() {
            return Err(tr!("Mount this volume first to find out how small it can be.").to_owned());
        }
        if least == most {
            return Err(tr!("There is no free space to resize this partition.").to_owned());
        }
        Ok((least, most))
    }

    pub fn resize(&mut self, id: &str, size: u64) -> Result<(), String> {
        let volume = self.volume(id)?;
        let mut change = Change::Resize {
            id: id.to_owned(),
            name: volume.title().to_owned(),
            from: volume.size,
            to: size,
        };
        // Changing one's mind is one change.
        if let Some(Change::Resize { id: old, from, .. }) = self.changes.last()
            && old == id
        {
            let first = *from;
            let before = self.clone();
            self.undo();
            if let Change::Resize { from, .. } = &mut change {
                *from = first;
            }
            let result = if size == first {
                Ok(())
            } else {
                self.push(change)
            };
            if result.is_err() {
                *self = before;
            }
            return result;
        }
        self.push(change)
    }

    fn push(&mut self, change: Change) -> Result<(), String> {
        self.check(&change)?;
        apply(&mut self.preview, &change);
        self.changes.push(change);
        Ok(())
    }

    fn check(&self, change: &Change) -> Result<(), String> {
        match change {
            Change::Delete { id, .. } => {
                let volume = self.volume(id)?;
                if !volume.is_partition {
                    return Err(tr!("Only partitions can be deleted.").to_owned());
                }
                if self.preview.has_extended {
                    return Err(tr_now!(EXTENDED).to_owned());
                }
                // What is in a container goes with it.
                let mut all = self.preview.volumes.iter();
                all.try_for_each(|v| match v.container.as_ref() == Some(id) || v.id == *id {
                    true => may_change(v),
                    false => Ok(()),
                })
            }
            Change::Add {
                offset,
                size,
                format,
                ..
            } => self.check_new(*offset, *size, format),
            Change::Resize { id, to, .. } => {
                let (least, most) = self.sizes(id)?;
                match (least..=most).contains(to) {
                    true => Ok(()),
                    false => Err(tr!(
                        "The size must be between {least} and {most}.",
                        least = formats::bytes(least),
                        most = formats::bytes(most)
                    )),
                }
            }
        }
    }

    fn check_new(&self, offset: u64, size: u64, format: &Format) -> Result<(), String> {
        let disk = &self.preview;
        if disk.has_extended {
            return Err(tr_now!(EXTENDED).to_owned());
        }
        let Some(end) = offset.checked_add(size) else {
            return Err(tr_now!(NO_SPACE).to_owned());
        };
        let is_free = |part: &Part| matches!(part, Part::Free { offset: o, size: s } if *o <= offset && end <= o + s);
        if !disk.parts().iter().any(is_free) {
            return Err(tr_now!(NO_SPACE).to_owned());
        }
        check_size(size, format)?;
        if disk.scheme == Some(Scheme::Mbr) {
            if !format.is_for_mbr {
                return Err(needs_gpt(format));
            }
            if disk.partitions().len() >= 4 {
                return Err(
                    tr!("A disk with a Master Boot Record can have up to 4 partitions.").to_owned(),
                );
            }
        }
        Ok(())
    }
}

const NO_SPACE: &str = tr_later!("There isn’t enough free space for this partition.");
const EXTENDED: &str = tr_later!("This disk has an extended partition, which isn’t supported yet.");

pub fn needs_gpt(format: &Format) -> String {
    // Translators: {format} is a file system, such as APFS
    tr!(
        "{format} requires a GUID Partition Map.",
        format = format.label
    )
}

/// Whether a file system can have this size
pub fn check_size(size: u64, format: &Format) -> Result<(), String> {
    if size < format.least {
        let least = formats::bytes(format.least);
        return Err(tr!(
            "{format} requires at least {size}.",
            format = format.label,
            size = least
        ));
    }
    // The end of a disk can be a bit before that.
    if size > format.most {
        let most = formats::bytes(MBR_END.min(format.most));
        return Err(tr!(
            "{format} can have up to {size}.",
            format = format.label,
            size = most
        ));
    }
    Ok(())
}

fn may_change(volume: &Volume) -> Result<(), String> {
    let name = volume.title();
    if volume.is_system {
        return Err(tr!("“{name}” is needed by the system.", name));
    }
    match volume.taken {
        Taken::No => Ok(()),
        taken => Err(taken.problem(name)),
    }
}

fn apply(disk: &mut Disk, change: &Change) {
    match change {
        Change::Delete { id, .. } => disk
            .volumes
            .retain(|v| v.id != *id && v.container.as_ref() != Some(id)),
        Change::Add {
            offset,
            size,
            format,
            name,
        } => {
            let id = format!("{NEW}{offset}");
            disk.volumes.push(Volume {
                inner: id.clone(),
                id,
                offset: *offset,
                size: *size,
                name: name.clone(),
                format: format.name.to_owned(),
                is_partition: true,
                ..Volume::default()
            });
        }
        Change::Resize { id, to, .. } => {
            if let Some(volume) = disk.volumes.iter_mut().find(|v| v.id == *id) {
                volume.size = *to;
            }
        }
    }
}

/// What someone has typed, as a size that a partition can have. Whoever says all of it means that, although
/// what they see isn't exact.
pub fn fit(size: u64, least: u64, most: u64) -> u64 {
    let near = |end: u64| size.abs_diff(end) <= end / 200;
    if near(most) {
        most
    } else if near(least) {
        align_up(least).min(most)
    } else {
        align_down(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::disk;
    use crate::model::{GIB, format_of};

    fn ext4() -> &'static Format {
        format_of("ext4").unwrap()
    }

    fn sizes(plan: &Plan) -> Vec<u64> {
        let parts = plan.preview().parts();
        parts.iter().map(|p| p.size() / GIB).collect()
    }

    #[test]
    fn one_after_the_other() {
        let mut plan = Plan::new(disk());
        assert_eq!(sizes(&plan), [9, 20, 30, 10, 29]);
        plan.delete("b1").unwrap();
        assert_eq!(sizes(&plan), [59, 10, 29]);
        // It would go over the next one.
        let (from, all) = (1 << 20, 60 * GIB);
        assert!(plan.add(from, all, ext4(), "New").is_err());
        plan.add(from, 40 * GIB, ext4(), "New").unwrap();
        assert_eq!(sizes(&plan), [40, 19, 10, 29]);
        assert_eq!(plan.changes.len(), 2);
        assert!(plan.delete("b1").is_err());
        let again = Plan::again(disk(), &plan.changes).unwrap();
        assert_eq!(again, plan);
        // Without the partition, they make no sense.
        let mut other = disk();
        other.volumes.pop();
        assert!(Plan::again(other, &plan.changes).is_err());
        // Taking back a new one leaves nothing of it.
        let id = plan.preview().partitions()[0].id.clone();
        plan.delete(&id).unwrap();
        assert_eq!(sizes(&plan), [59, 10, 29]);
        plan.undo();
        assert_eq!(plan, Plan::new(disk()));
    }

    #[test]
    fn other_sizes() {
        let mut plan = Plan::new(disk());
        // How small it can be isn't known.
        assert_eq!(plan.sizes("b1"), Ok((20 * GIB, 50 * GIB)));
        plan.disk.volumes[1].used = Some(5 * GIB);
        let mut plan = Plan::new(plan.disk);
        let (least, most) = plan.sizes("b1").unwrap();
        assert!(least < 6 * GIB && most == 50 * GIB);
        plan.resize("b1", 10 * GIB).unwrap();
        plan.resize("b1", 30 * GIB).unwrap();
        assert_eq!(plan.changes.len(), 1);
        assert!(matches!(&plan.changes[0], Change::Resize { from, .. } if *from == 20 * GIB));
        assert!(plan.resize("b1", 51 * GIB).is_err());
        assert_eq!(plan.changes.len(), 1);
        plan.resize("b1", 20 * GIB).unwrap();
        assert!(plan.changes.is_empty());
        plan.resize("b1", 10 * GIB).unwrap();
        plan.delete("b1").unwrap();
        assert!(matches!(&plan.changes[..], [Change::Delete { .. }]));
    }

    #[test]
    fn what_is_in_use_stays() {
        let mut one = disk();
        one.volumes[0].is_system = true;
        one.volumes[1].taken = Taken::Group;
        let mut plan = Plan::new(one);
        assert!(plan.delete("b1").unwrap_err().contains("volume group"));
        assert!(plan.delete("b2").unwrap_err().contains("system"));
        assert!(plan.resize("b2", 11 * GIB).is_err());
        // A container is needed if something in it is.
        let mut one = disk();
        one.volumes[0].container = Some("b1".into());
        one.volumes[0].is_system = true;
        assert!(Plan::new(one).delete("b1").is_err());
    }

    #[test]
    fn old_tables() {
        let mut one = disk();
        one.scheme = Some(Scheme::Mbr);
        let mut plan = Plan::new(one.clone());
        let at = |i: u64| (31 + 5 * i) * GIB;
        let apfs = format_of("apfs").unwrap();
        assert!(plan.add(at(0), GIB, apfs, "").is_err());
        plan.add(at(0), GIB, ext4(), "").unwrap();
        plan.add(at(1), GIB, ext4(), "").unwrap();
        assert!(plan.add(at(2), GIB, ext4(), "").is_err());
        one.has_extended = true;
        assert!(Plan::new(one).add(at(0), GIB, ext4(), "").is_err());
    }

    #[test]
    fn typed_sizes() {
        let (least, most) = (10 * GIB, 100 * GIB + 7);
        // “107.4 GB” is all of it.
        assert_eq!(fit(107_400_000_000, least, most), most);
        assert_eq!(fit(50 * GIB + 5, least, most), 50 * GIB);
        assert_eq!(fit(10_737_000_000, least, most), least);
    }
}
