//! Read-only partition inspection for imported raw images. No device nodes,
//! mounting or filesystem tools are involved.
use crate::model::{Abilities, Disk, Format, Place, Scheme, Volume};
use crate::work::{Secret, Sink, System, Trouble};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

#[derive(Default)]
pub struct Images(Mutex<Vec<Disk>>);

fn inspect(path: &Path) -> Result<Disk, String> {
    let (mut file, size) = crate::image::open(path)?;
    let device = path.to_string_lossy().into_owned();
    let mut disk = Disk {
        id: device.clone(),
        device: device.clone(),
        image: device.clone(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        size,
        place: Place::Image,
        is_read_only: true,
        ..Disk::default()
    };
    let bad = "Invalid or unsupported partition table.";
    let read = |e: std::io::Error| e.to_string();
    let mut sector = [0; 512];
    file.read_exact(&mut sector).map_err(read)?;
    if sector[510..] != [0x55, 0xaa] {
        return Err(bad.into());
    }
    let mut add = |index: usize, first: u64, last: u64, name: String| -> Result<(), String> {
        if first == 0 || last < first || last >= size / 512 {
            return Err(bad.into());
        }
        let id = format!("{device}#{}", index + 1);
        disk.volumes.push(Volume {
            id: id.clone(),
            inner: id.clone(),
            device: id,
            name,
            offset: first * 512,
            size: (last - first + 1) * 512,
            is_partition: true,
            ..Volume::default()
        });
        Ok(())
    };
    let u32_at =
        |record: &[u8], i: usize| u32::from_le_bytes(record[i..i + 4].try_into().unwrap()) as u64;
    let u64_at = |record: &[u8], i: usize| u64::from_le_bytes(record[i..i + 8].try_into().unwrap());
    if sector[446..510].chunks_exact(16).any(|p| p[4] == 0xee) {
        file.read_exact(&mut sector).map_err(read)?;
        if &sector[..8] != b"EFI PART" {
            return Err(bad.into());
        }
        disk.scheme = Some(Scheme::Gpt);
        let start = u64_at(&sector, 72);
        let count = u32_at(&sector, 80);
        let length = u32_at(&sector, 84);
        if !(2..size / 512).contains(&start)
            || !(1..=4096).contains(&count)
            || !(128..=4096).contains(&length)
        {
            return Err(bad.into());
        }
        file.seek(SeekFrom::Start(start * 512)).map_err(read)?;
        let mut entry = vec![0; length as usize];
        for i in 0..count {
            file.read_exact(&mut entry).map_err(read)?;
            if entry[..16] == [0; 16] {
                continue;
            }
            let name = entry[56..128]
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|v| *v != 0)
                .collect::<Vec<_>>();
            add(
                i as usize,
                u64_at(&entry, 32),
                u64_at(&entry, 40),
                String::from_utf16_lossy(&name),
            )?;
        }
    } else {
        disk.scheme = Some(Scheme::Mbr);
        for (i, entry) in sector[446..510].chunks_exact(16).enumerate() {
            if entry[4] == 0 {
                continue;
            }
            let first = u32_at(entry, 8);
            let count = u32_at(entry, 12);
            if count == 0 {
                return Err(bad.into());
            }
            add(
                i,
                first,
                first + count - 1,
                format!("Partition {} (0x{:02X})", i + 1, entry[4]),
            )?;
        }
    }
    Ok(disk)
}

fn unavailable<T>() -> Result<T, String> {
    Err("Disk images are read-only in the browser.".into())
}

impl System for Images {
    fn list(&self) -> Result<(Vec<Disk>, Abilities), Trouble> {
        Ok((self.0.lock().unwrap().clone(), Abilities::default()))
    }
    fn watch(&self, _: Box<dyn Fn() + Send>) -> bool {
        false
    }
    fn attach(&self, path: &Path) -> Result<String, String> {
        let disk = inspect(path)?;
        let device = disk.device.clone();
        let mut images = self.0.lock().unwrap();
        images.retain(|item| item.device != device);
        images.push(disk);
        Ok(device)
    }
    fn read(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Read + Send>, String> {
        let (mut file, _) = crate::image::open(Path::new(&disk.image))?;
        if let Some(volume) = volume {
            file.seek(SeekFrom::Start(volume.offset))
                .map_err(|e| e.to_string())?;
            return Ok(Box::new(file.take(volume.size)));
        }
        Ok(Box::new(file))
    }
    fn mount(&self, _: &Volume) -> Result<(), String> {
        unavailable()
    }
    fn unmount(&self, _: &Volume) -> Result<(), String> {
        unavailable()
    }
    fn unlock(&self, _: &Volume, _: &Secret) -> Result<(), String> {
        unavailable()
    }
    fn lock(&self, _: &Volume) -> Result<(), String> {
        unavailable()
    }
    fn eject(&self, _: &Disk) -> Result<(), String> {
        unavailable()
    }
    fn check(&self, _: &Volume) -> Result<bool, String> {
        unavailable()
    }
    fn repair(&self, _: &Volume) -> Result<bool, String> {
        unavailable()
    }
    fn rename(&self, _: &Volume, _: &str) -> Result<(), String> {
        unavailable()
    }
    fn erase_disk(&self, _: &Disk, _: Scheme, _: &Format, _: &str) -> Result<(), String> {
        unavailable()
    }
    fn erase_volume(&self, _: &Disk, _: &Volume, _: &Format, _: &str) -> Result<(), String> {
        unavailable()
    }
    fn delete(&self, _: &Disk, _: &Volume) -> Result<(), String> {
        unavailable()
    }
    fn add(&self, _: &Disk, _: u64, _: u64, _: &Format, _: &str) -> Result<(), String> {
        unavailable()
    }
    fn resize(&self, _: &Disk, _: &Volume, _: u64) -> Result<(), String> {
        unavailable()
    }
    fn write(&self, _: &Disk, _: Option<&Volume>) -> Result<Box<dyn Sink>, String> {
        unavailable()
    }
}

#[test]
fn inspect_gpt_without_mounting() {
    let dir = byo_kit::folders::temporary("test-images").unwrap();
    let path = dir.join("sample.img");
    let mut bytes = vec![0; 512 * 16];
    bytes[450] = 0xee;
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    bytes[512..520].copy_from_slice(b"EFI PART");
    bytes[512 + 72] = 2;
    bytes[512 + 80] = 1;
    bytes[512 + 84] = 128;
    bytes[1024] = 1;
    bytes[1024 + 32] = 4;
    bytes[1024 + 40] = 10;
    bytes[1024 + 56] = b'A';
    std::fs::write(&path, &bytes).unwrap();
    let images = Images::default();
    images.attach(&path).unwrap();
    let disk = images.list().unwrap().0.remove(0);
    assert!(disk.is_read_only);
    assert_eq!(disk.scheme, Some(Scheme::Gpt));
    assert_eq!(disk.volumes[0].name, "A");
    assert!(images.write(&disk, None).is_err());
    let mut part = vec![];
    images
        .read(&disk, Some(&disk.volumes[0]))
        .unwrap()
        .read_to_end(&mut part)
        .unwrap();
    assert_eq!(part.len(), 512 * 7);
    bytes[1024 + 40] = 16;
    std::fs::write(&path, &bytes).unwrap();
    assert!(images.attach(&path).is_err());
    bytes[512 + 84] = 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(inspect(&path).is_err());
    std::fs::write(&path, &bytes[..512]).unwrap();
    assert!(inspect(&path).is_err());
}
