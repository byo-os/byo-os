//! Finds faces in pictures, and says whether two are of the same person, on this computer and without a network.
//! See `FACES.md`.
//!
//! The models are files that someone has to download, see `services/components/list/face-models.toml`.

mod find;
mod picture;

use std::path::Path;

use rten::{Model, NodeId};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensorView, Tensor};

pub use picture::Picture;

/// The files in the folder of the models
pub const FILES: [&str; 4] = ["find.onnx", "know.onnx", "real-near.onnx", "real-far.onnx"];

/// From here on, two prints count as the same person. Those who made the model say 0.363, which is meant for sorting pictures. This
/// is for opening something, so it is better to ask once more than to take someone else.
pub const SAME: f32 = 0.5;

/// From here on, a face counts as one that is there, and not as a picture of one.
pub const REAL: f32 = 0.8;

/// How much of the picture around a face the two models that tell this want to see
const AROUND: [f32; 2] = [2.7, 4.0];

/// Where the eyes, the nose and the corners of the mouth have to be for `know`, in a picture of 112 pixels
const PLACES: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// A face in a picture, in pixels of that
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The eye at the left of the picture, the other one, the nose, and the corners of the mouth
    pub points: [[f32; 2]; 5],
    /// How sure it is, up to 1
    pub score: f32,
}

/// What is special about a face: 128 numbers, which together have the length 1. It is no picture, but others have made pictures from such
/// numbers that look similar, so nobody else should get it.
#[derive(Debug, Clone, PartialEq)]
pub struct Print(Vec<f32>);

impl Print {
    const LENGTH: usize = 128;

    pub fn new(numbers: Vec<f32>) -> Option<Self> {
        let length = numbers.iter().map(|n| n * n).sum::<f32>().sqrt();
        let is_fine = numbers.len() == Self::LENGTH && length.is_finite() && length > 1e-6;
        is_fine.then(|| Self(numbers.into_iter().map(|n| n / length).collect()))
    }

    pub fn numbers(&self) -> &[f32] {
        &self.0
    }

    /// From -1 to 1, which is the very same picture. See [`SAME`].
    pub fn likeness(&self, other: &Self) -> f32 {
        self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum()
    }
}

pub struct Models {
    find: Model,
    know: Model,
    real: [Model; 2],
}

impl Models {
    /// Takes about a fifth of a second. The error is for people.
    pub fn load(folder: &Path) -> Result<Self, String> {
        let load = |name: &str| {
            let model = Model::load_file(folder.join(name));
            model.map_err(|e| format!("The face models can’t be used ({name}: {e})."))
        };
        let [find, know, near, far] = FILES;
        Ok(Self {
            find: load(find)?,
            know: load(know)?,
            real: [load(near)?, load(far)?],
        })
    }

    /// All faces, the surest first
    pub fn find(&self, picture: &Picture) -> Result<Vec<Face>, String> {
        find::find(&self.find, picture)
    }

    pub fn print(&self, picture: &Picture, face: &Face) -> Result<Print, String> {
        const SIDE: usize = 112;
        let turned = picture::placing(&face.points, &PLACES).ok_or("The face is too small.")?;
        let part = picture.sampled((SIDE, SIDE), |x, y| turned.back(x, y));
        // Red first
        let numbers = run(&self.know, &part.planes([0, 1, 2]), SIDE)?;
        Print::new(numbers).ok_or_else(|| "The face can’t be read.".to_owned())
    }

    /// How sure it is that this is a person in front of the camera, and not a picture of one, from 0 to 1. It is made for light that
    /// people can see, and good pictures can still fool it. See [`REAL`].
    pub fn realness(&self, picture: &Picture, face: &Face) -> Result<f32, String> {
        const SIDE: usize = 80;
        let mut sum = 0.0;
        for (model, around) in self.real.iter().zip(AROUND) {
            let part = picture.around(face, around, SIDE);
            // Blue first
            let said = run(model, &part.planes([2, 1, 0]), SIDE)?;
            let &[_, real, _] = &said[..] else {
                return Err("A face model is another one than expected.".to_owned());
            };
            let most = said.iter().copied().fold(f32::MIN, f32::max);
            let all: f32 = said.iter().map(|n| (n - most).exp()).sum();
            sum += (real - most).exp() / all;
        }
        Ok(sum / self.real.len() as f32)
    }
}

/// Gives a square picture to a model that has one answer.
fn run(model: &Model, planes: &[f32], side: usize) -> Result<Vec<f32>, String> {
    let all = run_all(model, planes, side)?;
    let first = all.into_iter().next();
    first.ok_or_else(|| "A face model doesn’t answer.".to_owned())
}

/// All answers, in the order of the model
fn run_all(model: &Model, planes: &[f32], side: usize) -> Result<Vec<Vec<f32>>, String> {
    let input = NdTensorView::from_data([1, 3, side, side], planes);
    let wrong = |e: &dyn std::fmt::Display| format!("A face model doesn’t work ({e}).");
    let to = *model
        .input_ids()
        .first()
        .ok_or_else(|| wrong(&"no input"))?;
    let from: &[NodeId] = model.output_ids();
    let said = model.run(vec![(to, input.into())], from, None);
    let said = said.map_err(|e| wrong(&e))?;
    let numbers = said.into_iter().map(|value| {
        let value: Tensor<f32> = value.try_into().map_err(|_| wrong(&"no numbers"))?;
        Ok(value.to_vec())
    });
    numbers.collect()
}

#[cfg(test)]
mod tests;
