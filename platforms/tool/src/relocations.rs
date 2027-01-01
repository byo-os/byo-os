//! Makes up for a mistake of linkers of MinGW, such as that of Ubuntu 24.04.
//!
//! A program for Windows has a list of the addresses in it that have to be corrected if it is loaded somewhere else. They also put the
//! offsets of variables of threads there, which are the same everywhere. On real Windows, which loads each program somewhere else, all ours
//! would crash as soon as they start. Wine loads them where they want to be, so nobody notices there.

/// Corrects 32 bits. Addresses have 64, so there is nothing that it could be right for.
const HIGH_LOW: u16 = 3;
/// Does nothing. Lists are filled up with it.
const NOTHING: u16 = 0;
/// A program with addresses of 64 bits
const PE32_PLUS: u16 = 0x20b;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// Where the list is in the file, and its size. `None` if this is no program for 64-bit Windows, or if it has no list.
fn list(data: &[u8]) -> Option<(usize, usize)> {
    let head = u32_at(data, 0x3c)?;
    if data.get(head..head + 4)? != b"PE\0\0" {
        return None;
    }
    let options = head + 24;
    if u16_at(data, options)? != PE32_PLUS {
        return None;
    }
    // The sixth of the tables that come after the options
    let (address, size) = (u32_at(data, options + 152)?, u32_at(data, options + 156)?);
    let sections = options + usize::from(u16_at(data, head + 20)?);
    let count = usize::from(u16_at(data, head + 6)?);
    let mut all = (0..count).map(|i| sections + 40 * i);
    all.find_map(|at| {
        let (start, length) = (u32_at(data, at + 12)?, u32_at(data, at + 16)?);
        let inside = address.checked_sub(start).filter(|i| *i < length)?;
        Some((u32_at(data, at + 20)? + inside, size.min(length - inside)))
    })
}

/// Turn off the wrong ones. Returns how many there were.
pub fn repair(data: &mut [u8]) -> usize {
    let Some((start, size)) = list(data) else {
        return 0;
    };
    let mut count = 0;
    let mut block = start;
    // Each block is about a page: its address, its size, and then two bytes for each place, with the kind in the highest four bits.
    while let Some(length) = u32_at(data, block + 4)
        && length >= 8
        && block + length <= start + size
    {
        for at in (block + 8..block + length).step_by(2) {
            if u16_at(data, at).is_some_and(|entry| entry >> 12 == HIGH_LOW)
                && let Some(place) = data.get_mut(at..at + 2)
            {
                place.copy_from_slice(&(NOTHING << 12).to_le_bytes());
                count += 1;
            }
        }
        block += length;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with nothing but what is looked at: a section that is at 0x200 in the file, and at 0x1000 in memory
    fn program() -> Vec<u8> {
        let mut data = vec![0; 0x200];
        let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
        put(0x3c, &0x40_u32.to_le_bytes());
        put(0x40, b"PE\0\0");
        put(0x46, &1_u16.to_le_bytes());
        put(0x54, &240_u16.to_le_bytes());
        put(0x58, &PE32_PLUS.to_le_bytes());
        put(0x58 + 152, &0x1000_u32.to_le_bytes());
        put(0x58 + 156, &24_u32.to_le_bytes());
        let section = 0x58 + 240;
        put(section + 12, &0x1000_u32.to_le_bytes());
        put(section + 16, &0x200_u32.to_le_bytes());
        put(section + 20, &0x200_u32.to_le_bytes());
        for page in [0x5000_u32, 0x6000] {
            data.extend(page.to_le_bytes());
            data.extend(12_u32.to_le_bytes());
            data.extend(0xa123_u16.to_le_bytes());
            data.extend(0x3456_u16.to_le_bytes());
        }
        data
    }

    #[test]
    fn only_wrong_ones_are_turned_off() {
        let mut data = program();
        assert_eq!(repair(&mut data), 2);
        assert_eq!(data[0x208..0x20c], [0x23, 0xa1, 0, 0]);
        assert_eq!(data[0x214..0x218], [0x23, 0xa1, 0, 0]);
        assert_eq!(repair(&mut data), 0);
    }

    #[test]
    fn other_files_stay() {
        for mut data in [Vec::new(), b"#!/bin/sh".to_vec(), vec![0xff; 100]] {
            assert_eq!(repair(&mut data), 0);
        }
        let mut cut = program();
        cut.truncate(0x20e);
        repair(&mut cut);
    }
}
