//! Tiles that were sent before. Both sides have the same ones in the same places, as both add each that is sent exactly.

use std::collections::HashMap;

/// 16 MB of pixels
const SLOTS: usize = 1024;

#[derive(Default)]
pub struct Cache {
    slots: Vec<(u64, Box<[u32]>)>,
    next: usize,
    /// Where they are, by [`hash`]. Only whoever sends needs it.
    found: HashMap<u64, usize>,
}

impl Cache {
    pub fn add(&mut self, hash: u64, tile: &[u32]) {
        let new = (hash, tile.into());
        if self.slots.len() < SLOTS {
            self.slots.push(new);
        } else {
            let old = std::mem::replace(&mut self.slots[self.next], new);
            if self.found.get(&old.0) == Some(&self.next) {
                self.found.remove(&old.0);
            }
        }
        self.found.insert(hash, self.next);
        self.next = (self.next + 1) % SLOTS;
    }

    pub fn get(&self, slot: usize) -> Option<&[u32]> {
        self.slots.get(slot).map(|(_, tile)| &**tile)
    }

    /// Two different ones could have the same hash, so this compares them.
    pub fn find(&self, hash: u64, tile: &[u32]) -> Option<usize> {
        let slot = *self.found.get(&hash)?;
        (self.get(slot)? == tile).then_some(slot)
    }
}

/// A number for what is in it. It only has to be fast.
pub fn hash(pixels: &[u32]) -> u64 {
    const FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
    let mix = |hash: u64, next: u64| (hash.rotate_left(29) ^ next).wrapping_mul(FACTOR);
    let (pairs, rest) = pixels.as_chunks::<2>();
    let pair = |[a, b]: &[u32; 2]| u64::from(*a) | u64::from(*b) << 32;
    let hash = pairs.iter().map(pair).fold(pixels.len() as u64, mix);
    let hash = rest.iter().map(|p| u64::from(*p)).fold(hash, mix);
    hash ^ hash >> 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_goes_first() {
        let mut cache = Cache::default();
        let tile = |i: usize| vec![i as u32; 4];
        for i in 0..=SLOTS {
            cache.add(hash(&tile(i)), &tile(i));
        }
        assert_eq!(cache.find(hash(&tile(0)), &tile(0)), None);
        assert_eq!(cache.find(hash(&tile(1)), &tile(1)), Some(1));
        assert_eq!(cache.find(hash(&tile(SLOTS)), &tile(SLOTS)), Some(0));
        // The same number for something else
        assert_eq!(cache.find(hash(&tile(1)), &tile(2)), None);
        assert!(cache.get(SLOTS).is_none());
    }

    #[test]
    fn hashes_depend_on_everything() {
        let all = [
            hash(&[1, 2, 3]),
            hash(&[1, 2, 4]),
            hash(&[2, 1, 3]),
            hash(&[1, 2]),
            hash(&[1, 2, 3, 0]),
        ];
        for (i, one) in all.iter().enumerate() {
            assert!(!all[..i].contains(one));
        }
    }
}
