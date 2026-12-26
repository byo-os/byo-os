//! Copying what has changed in a picture.

use super::Part;

/// The smallest part that has both
pub fn both(a: Part, b: Part) -> Part {
    let (left, top) = (a.0.min(b.0), a.1.min(b.1));
    let (right, bottom) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
    (left, top, right - left, bottom - top)
}

/// Copies a part of a picture with 4 bytes for each pixel. The rows of `to` have no gaps, those of `from` start `stride`
/// bytes after each other. What isn't there is left out.
pub fn copy(from: &[u8], stride: usize, to: &mut [u8], size: (i32, i32), part: Part) {
    let clamp = |at: i32, end: i32| at.clamp(0, end.max(0)) as usize;
    let (left, right) = (clamp(part.0, size.0), clamp(part.0 + part.2, size.0));
    let (top, bottom) = (clamp(part.1, size.1), clamp(part.1 + part.3, size.1));
    let row = size.0.max(0) as usize * 4;
    for y in top..bottom {
        let source = from.get(y * stride + left * 4..y * stride + right * 4);
        let target = to.get_mut(y * row + left * 4..y * row + right * 4);
        if let (Some(source), Some(target)) = (source, target) {
            target.copy_from_slice(source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_has_changed_is_copied() {
        // 3 × 3 pixels, with a gap of 4 bytes after each row
        let from: Vec<u8> = (0..48).collect();
        let mut to = vec![255; 36];
        copy(&from, 16, &mut to, (3, 3), (1, 1, 1, 1));
        assert_eq!(to[16..20], [20, 21, 22, 23]);
        assert_eq!(to.iter().filter(|b| **b == 255).count(), 32);
        copy(&from, 16, &mut to, (3, 3), (-5, -5, 100, 100));
        let expected: Vec<u8> = (0..48).filter(|b| b % 16 < 12).collect();
        assert_eq!(to, expected);
        // Outside, or less than nothing
        copy(&[1; 48], 16, &mut to, (3, 3), (5, 0, 1, 1));
        copy(&[1; 48], 16, &mut to, (3, 3), (2, 2, -1, -1));
        assert_eq!(to, expected);
    }

    #[test]
    fn two_parts_are_one_that_has_both() {
        assert_eq!(both((1, 2, 3, 4), (0, 5, 2, 6)), (0, 2, 4, 9));
        assert_eq!(both((1, 1, 1, 1), (1, 1, 1, 1)), (1, 1, 1, 1));
    }
}
