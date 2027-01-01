//! Finding faces with YuNet, and what its numbers mean

use rten::Model;

use crate::{Face, Picture, run_all};

/// The model only takes this size.
const SIDE: usize = 640;
/// It looks at squares of these sizes, each of which can say that there is a face.
const STEPS: [usize; 3] = [8, 16, 32];
/// Less sure ones are often none.
const SURE: f32 = 0.6;
/// If two share more than that, they are the same face.
const SHARED: f32 = 0.3;

pub fn find(model: &Model, picture: &Picture) -> Result<Vec<Face>, String> {
    // All of it has to fit, and the rest stays black. Small ones aren't made larger.
    let most = picture.width.max(picture.height) as f32;
    let scale = (most / SIDE as f32).max(1.0);
    let middle = (scale - 1.0) / 2.0;
    let input = picture.sampled((SIDE, SIDE), |x, y| {
        (x * scale + middle, y * scale + middle)
    });
    // Blue first
    let said = run_all(model, &input.planes([2, 1, 0]), SIDE)?;
    let mut faces = read(&said).ok_or("A face model is another one than expected.")?;
    for face in &mut faces {
        for n in [&mut face.x, &mut face.y, &mut face.width, &mut face.height] {
            *n *= scale;
        }
        for n in face.points.iter_mut().flatten() {
            *n *= scale;
        }
    }
    Ok(faces)
}

/// For each size of squares: whether it is a face, whether there is anything, where it is, and where the eyes and so on are
fn read(said: &[Vec<f32>]) -> Option<Vec<Face>> {
    let mut all = Vec::new();
    for (i, step) in STEPS.into_iter().enumerate() {
        let across = SIDE / step;
        let count = across * across;
        let of = |kind: usize, each: usize| {
            let numbers = said.get(kind * STEPS.len() + i)?;
            (numbers.len() == count * each).then_some(numbers)
        };
        let (faces, things, boxes, points) = (of(0, 1)?, of(1, 1)?, of(2, 4)?, of(3, 10)?);
        for at in 0..count {
            let score = (faces[at].clamp(0.0, 1.0) * things[at].clamp(0.0, 1.0)).sqrt();
            if score < SURE {
                continue;
            }
            let (column, row) = ((at % across) as f32, (at / across) as f32);
            let size = step as f32;
            let b = &boxes[at * 4..][..4];
            let (width, height) = (b[2].exp() * size, b[3].exp() * size);
            let p = &points[at * 10..][..10];
            let point = |n: usize| [(p[2 * n] + column) * size, (p[2 * n + 1] + row) * size];
            all.push(Face {
                x: (column + b[0]) * size - width / 2.0,
                y: (row + b[1]) * size - height / 2.0,
                width,
                height,
                points: [0, 1, 2, 3, 4].map(point),
                score,
            });
        }
    }
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for face in all {
        if kept.iter().all(|k| shared(k, &face) <= SHARED) {
            kept.push(face);
        }
    }
    Some(kept)
}

/// How much of both together is in both
fn shared(a: &Face, b: &Face) -> f32 {
    let overlap = |a: f32, a_size: f32, b: f32, b_size: f32| {
        ((a + a_size).min(b + b_size) - a.max(b)).max(0.0)
    };
    let both = overlap(a.x, a.width, b.x, b.width) * overlap(a.y, a.height, b.y, b.height);
    both / (a.width * a.height + b.width * b.height - both).max(1e-6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_numbers_mean() {
        let mut said: Vec<Vec<f32>> = [1, 1, 4, 10]
            .into_iter()
            .flat_map(|each| STEPS.map(|s| vec![0.0; (SIDE / s) * (SIDE / s) * each]))
            .collect();
        assert_eq!(read(&said), Some(Vec::new()));
        // The third square of the second row of the large ones, and one next to it that means the same
        for (at, score) in [(22, 1.0), (23, 0.9)] {
            (said[2][at], said[5][at]) = (score, score);
            said[8][at * 4] = 22.0 - at as f32;
            (said[8][at * 4 + 2], said[8][at * 4 + 3]) = (2f32.ln(), 4f32.ln());
        }
        let faces = read(&said).unwrap();
        assert_eq!(faces.len(), 1);
        let Face {
            x,
            y,
            width,
            height,
            points,
            score,
        } = faces[0];
        assert_eq!((x, y, score), (32.0, -32.0, 1.0));
        assert!((width - 64.0).abs() < 0.01 && (height - 128.0).abs() < 0.01);
        assert_eq!(points[0], [64.0, 32.0]);
        said.pop();
        assert_eq!(read(&said), None);
    }
}
