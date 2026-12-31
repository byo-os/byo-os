//! Shadows: a box with round corners, blurred as in CSS

/// A shadow in pixels, only as large as it has to be. What is between its corners can be stretched.
#[derive(Clone, Debug, PartialEq)]
pub struct Shade {
    pub width: usize,
    pub height: usize,
    /// How far it goes beyond the box on each side
    pub around: usize,
    /// How much of it can't be stretched, at each end
    pub corner: usize,
    /// How much of the shadow there is in each pixel
    pub alpha: Vec<f32>,
}

/// `size` and `radii` are those of the box, in pixels. `sigma` is half of what CSS calls blur.
pub fn shade(size: [usize; 2], radii: [f32; 4], sigma: f32) -> Shade {
    let around = (3.0 * sigma).ceil() as usize;
    let most = radii.into_iter().fold(0.0, f32::max).ceil() as usize;
    // Further inside than this, all lines are the same. Three more, so that the middle one only has such next to it.
    let inside = around + most + 1;
    let own = size.map(|length| length.min(2 * inside + 1));
    let (width, height) = (own[0] + 2 * around, own[1] + 2 * around);
    let mut alpha = vec![0.0; width * height];
    for y in 0..own[1] {
        for x in 0..own[0] {
            let at = (y + around) * width + x + around;
            alpha[at] = covered(x, y, own, radii);
        }
    }
    if sigma > 0.0 {
        let weights = weights(sigma);
        alpha = blurred(&alpha, width, height, &weights);
        alpha = blurred(&alpha, height, width, &weights);
    }
    Shade {
        width,
        height,
        around,
        corner: around + inside,
        alpha,
    }
}

/// How much of a pixel is in a box with round corners
fn covered(x: usize, y: usize, size: [usize; 2], radii: [f32; 4]) -> f32 {
    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
    let (w, h) = (size[0] as f32, size[1] as f32);
    let (right, bottom) = (w - x, h - y);
    let corners = [(x, y), (right, y), (right, bottom), (x, bottom)];
    for ((dx, dy), r) in corners.into_iter().zip(radii) {
        if dx < r && dy < r {
            let distance = (r - dx).hypot(r - dy);
            return (r - distance + 0.5).clamp(0.0, 1.0);
        }
    }
    1.0
}

/// Half of a bell curve, from its middle on. All of it is 1 together.
fn weights(sigma: f32) -> Vec<f32> {
    let reach = (3.0 * sigma).ceil() as usize;
    let mut half: Vec<f32> = (0..=reach)
        .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let all = 2.0 * half.iter().sum::<f32>() - half[0];
    half.iter_mut().for_each(|w| *w /= all);
    half
}

/// Blur each line, and put lines and columns the other way around. Done twice, both are blurred.
fn blurred(from: &[f32], width: usize, height: usize, weights: &[f32]) -> Vec<f32> {
    let mut to = vec![0.0; from.len()];
    for y in 0..height {
        let line = &from[y * width..(y + 1) * width];
        for x in 0..width {
            let mut sum = line[x] * weights[0];
            for (i, weight) in weights.iter().enumerate().skip(1) {
                let before = x.checked_sub(i).map_or(0.0, |x| line[x]);
                let after = line.get(x + i).copied().unwrap_or(0.0);
                sum += (before + after) * weight;
            }
            to[x * height + y] = sum;
        }
    }
    to
}

/// Take away what is below the box itself. `at` is where that is in the shadow, as `x y width height`.
pub fn cut_out(alpha: &mut [f32], width: usize, at: [f32; 4], radii: [f32; 4]) {
    let [left, top, w, h] = at;
    for (i, alpha) in alpha.iter_mut().enumerate() {
        let x = (i % width) as f32 + 0.5 - left;
        let y = (i / width) as f32 + 0.5 - top;
        let (right, bottom) = (w - x, h - y);
        let mut inside = x.min(y).min(right).min(bottom) + 0.5;
        let corners = [(x, y), (right, y), (right, bottom), (x, bottom)];
        for ((dx, dy), r) in corners.into_iter().zip(radii) {
            if dx < r && dy < r {
                inside = r - (r - dx).hypot(r - dy) + 0.5;
            }
        }
        *alpha *= 1.0 - inside.clamp(0.0, 1.0);
    }
}

/// All of a shadow, for a box of this size
pub fn stretched(shade: &Shade, size: [usize; 2]) -> (Vec<f32>, usize) {
    let all = size.map(|length| length + 2 * shade.around);
    // Those at the ends stay, and all others are the one in the middle.
    let from = |i: usize, all: usize, own: usize| match (i < own / 2, all - i <= own / 2) {
        _ if all == own => i,
        (true, _) => i,
        (_, true) => own - (all - i),
        _ => own / 2,
    };
    let columns: Vec<usize> = (0..all[0]).map(|x| from(x, all[0], shade.width)).collect();
    let mut alpha = Vec::with_capacity(all[0] * all[1]);
    for y in 0..all[1] {
        let line = from(y, all[1], shade.height) * shade.width;
        alpha.extend(columns.iter().map(|x| shade.alpha[line + x]));
    }
    (alpha, all[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_as_large_as_needed() {
        let all = shade([1000, 20], [4.0; 4], 2.0);
        assert_eq!(all.around, 6);
        assert_eq!((all.width, all.height), (2 * 11 + 1 + 12, 20 + 12));
        // In the middle there is all of it, and at the edge of the box half.
        let line = all.height / 2 * all.width;
        assert!((all.alpha[line + all.width / 2] - 1.0).abs() < 0.01);
        let edge = (all.alpha[line + 5] + all.alpha[line + 6]) / 2.0;
        assert!((edge - 0.5).abs() < 0.02, "{edge}");
    }

    #[test]
    fn without_blur() {
        let all = shade([8, 8], [0.0; 4], 0.0);
        assert_eq!(all.around, 0);
        assert!(all.alpha.iter().all(|a| *a == 1.0));
        let round = shade([8, 8], [4.0; 4], 0.0);
        assert!(round.alpha[0] < 0.2);
    }

    #[test]
    fn what_is_below_the_box_is_missing() {
        let all = shade([30, 30], [0.0; 4], 1.0);
        let (mut alpha, width) = stretched(&all, [30, 30]);
        assert_eq!(width, 36);
        cut_out(&mut alpha, width, [3.0, 3.0, 30.0, 30.0], [0.0; 4]);
        assert_eq!(alpha[18 * width + 18], 0.0);
        assert_eq!(alpha[18 * width + 3], 0.0);
        assert!(alpha[18 * width + 2] > 0.2);
    }

    #[test]
    fn stretching_keeps_both_ends() {
        let small = shade([100, 100], [3.0; 4], 1.0);
        let (alpha, width) = stretched(&small, [100, 100]);
        assert_eq!((width, alpha.len()), (106, 106 * 106));
        assert_eq!(alpha[53 * width], alpha[53 * width + width - 1]);
        assert_eq!(
            alpha[53 * width + 50],
            small.alpha[small.height / 2 * small.width + small.width / 2]
        );
    }
}
