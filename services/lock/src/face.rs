//! Faces, with a camera and the models of `byo-faces`. All of it happens here, and no picture is kept or sent anywhere.
//!
//! It is the weakest of the ways: an ordinary camera sees no depth, so a good picture of someone may do. That is why it only looks once
//! someone is there, and for a short time.

use byo_kit::tr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use byo_cameras::source::{self, Camera, Facing, Wish};
use byo_faces::{Face, Models, Picture, Print, REAL, SAME};
use byo_kit::component::list;

use crate::readers::{Read, Reader, Tell};
use crate::ways::Looks;

/// The ID of the component with the models
pub const MODELS: &str = "face-models";

const SIZE: (u32, u32) = (640, 480);
/// How long it looks for someone
const LOOKS: Duration = Duration::from_secs(8);
/// How long it may take to learn a face
const LEARNS: Duration = Duration::from_secs(60);
/// So many pictures in a row have to be right.
const IN_A_ROW: u32 = 2;
/// How many different ones it learns
const PRINTS: usize = 5;
/// What someone looks like has to be a bit different from the ones before, so that there is more than one.
const NEW: f32 = 0.97;
const BETWEEN: Duration = Duration::from_millis(600);
/// Whoever doesn't move for that long only looks like that.
const STILL: Duration = Duration::from_secs(3);
/// A face that is smaller than this part of the picture is too far away.
const CLOSE: f32 = 0.15;

/// Where the models are, if they are installed
pub fn models() -> Option<PathBuf> {
    let entry = list::find(MODELS)?;
    entry
        .is_there()
        .then(|| list::own_folder().join(entry.there))
}

/// The cameras that could look at whoever is in front of the screen
fn cameras() -> Result<Vec<Camera>, String> {
    let (cameras, trouble) = source::list(&source::all());
    let front = |c: &Camera| c.facing != Facing::Back;
    let mut cameras: Vec<_> = cameras.into_iter().filter(front).collect();
    cameras.sort_by_key(|c| c.facing != Facing::Front);
    match (cameras.is_empty(), trouble) {
        (true, Some(why)) => Err(why),
        (true, None) => Err(tr!("No camera was found.").to_owned()),
        _ => Ok(cameras),
    }
}

pub fn has_camera() -> bool {
    cameras().is_ok()
}

/// Gives each picture to `see`, until that has an answer, someone has stopped it or the time is over, which is `None`.
fn watch<T>(
    camera: Option<&str>,
    time: Duration,
    stops: &AtomicBool,
    tell: &Tell,
    mut see: impl FnMut(&Models, &Picture, &Camera) -> Result<Option<T>, String>,
) -> Result<Option<T>, String> {
    let models = models().ok_or(tr!("The face models aren’t installed."))?;
    let models = Models::load(&models)?;
    let cameras = cameras()?;
    let chosen = camera.and_then(|id| cameras.iter().find(|c| c.id == id));
    // Another camera sees someone nearly the same.
    let camera = chosen.unwrap_or(&cameras[0]);
    if stops.load(Ordering::Relaxed) {
        return Ok(None);
    }
    tell(Read::Camera(camera.name.clone()));
    let mut feed = source::open(&source::all(), camera, Wish { size: SIZE })?;
    tell(Read::Waits);
    let until = Instant::now() + time;
    while !stops.load(Ordering::Relaxed) && Instant::now() < until {
        let Some(picture) = feed.next()? else {
            continue;
        };
        let frame = picture.turned(camera.turn);
        let size = (frame.width, frame.height);
        let Some(picture) = Picture::new(frame.to_rgb(), size) else {
            continue;
        };
        if let Some(answer) = see(&models, &picture, camera)? {
            return Ok(Some(answer));
        }
    }
    Ok(None)
}

/// The one person in front of the camera. If there are several, it is the one who is closest.
fn closest(faces: &[Face], picture: &Picture) -> Option<Face> {
    let least = picture.width.min(picture.height) as f32 * CLOSE;
    let close = faces.iter().filter(|f| f.width >= least);
    close.max_by(|a, b| a.width.total_cmp(&b.width)).copied()
}

fn start(run: impl FnOnce(&AtomicBool, &Tell) -> Read + Send + 'static, tell: Tell) -> Reader {
    let stops = Arc::new(AtomicBool::new(false));
    let reader = Reader::new({
        let stops = stops.clone();
        move || stops.store(true, Ordering::Relaxed)
    });
    std::thread::spawn(move || {
        let last = run(&stops, &tell);
        tell(last);
    });
    reader
}

/// What is known after some pictures in which someone could be seen
#[derive(Debug, Default, PartialEq)]
pub struct Seen {
    right: u32,
    /// How many were of someone else, or no person at all
    wrong: u32,
}

impl Seen {
    /// `likeness` is how much it looks like them, and `real` how much like a person instead of a picture. Returns whether it is them.
    pub fn add(&mut self, likeness: f32, real: f32) -> bool {
        if likeness >= SAME && real >= REAL {
            self.right += 1;
        } else {
            self.right = 0;
            self.wrong += 1;
        }
        self.right >= IN_A_ROW
    }

    fn end(&self) -> Read {
        match self.wrong {
            0 => Read::Nobody,
            _ => Read::Wrong,
        }
    }
}

/// Look whether it is this person.
pub fn look(looks: Looks, tell: Tell) -> Reader {
    let run = move |stops: &AtomicBool, tell: &Tell| {
        let prints: Vec<Print> = looks.prints.into_iter().filter_map(Print::new).collect();
        let mut seen = Seen::default();
        let result = watch(
            Some(&looks.camera),
            LOOKS,
            stops,
            tell,
            |models, picture, _| {
                let Some(face) = closest(&models.find(picture)?, picture) else {
                    return Ok(None);
                };
                let print = models.print(picture, &face)?;
                let likeness = prints
                    .iter()
                    .map(|p| p.likeness(&print))
                    .fold(-1.0, f32::max);
                // There is no need to look closer at someone else.
                let real = match likeness >= SAME {
                    true => models.realness(picture, &face)?,
                    false => 0.0,
                };
                tracing::debug!("a face: likeness {likeness:.2}, real {real:.2}");
                Ok(seen.add(likeness, real).then_some(()))
            },
        );
        match result {
            Ok(Some(())) => Read::Right,
            Ok(None) => seen.end(),
            Err(why) => Read::Ended(why),
        }
    };
    start(run, tell)
}

/// Learn what someone looks like.
pub fn learn(tell: Tell) -> Reader {
    let run = |stops: &AtomicBool, tell: &Tell| {
        let mut prints: Vec<Print> = Vec::new();
        let mut last = Instant::now();
        let mut said = "";
        let result = watch(None, LEARNS, stops, tell, |models, picture, camera| {
            let mut hint = |text: &'static str| {
                if std::mem::replace(&mut said, text) != text {
                    tell(Read::Hint(text.to_owned()));
                }
                Ok(None)
            };
            let faces = models.find(picture)?;
            let face = match &faces[..] {
                [] => return hint(tr!("Look at the camera.")),
                [_] => closest(&faces, picture),
                _ => return hint(tr!("Only one person should be in front of the camera.")),
            };
            let Some(face) = face else {
                return hint(tr!("Move closer to the camera."));
            };
            if last.elapsed() < BETWEEN {
                return Ok(None);
            }
            // What doesn't count as a person here won't do so later.
            if models.realness(picture, &face)? < REAL {
                return hint(tr!(
                    "It’s hard to see you. Try more light in front of you, and less behind you."
                ));
            }
            let print = models.print(picture, &face)?;
            if last.elapsed() < STILL && prints.iter().any(|p| p.likeness(&print) > NEW) {
                return hint(tr!("Turn your head slowly."));
            }
            if prints.first().is_some_and(|p| p.likeness(&print) < SAME) {
                // Someone else, or very much turned to the side
                return hint(tr!("Look at the camera."));
            }
            prints.push(print);
            last = Instant::now();
            tell(Read::Step((prints.len() * 100 / PRINTS) as u8));
            hint(tr!("Turn your head slowly."))?;
            Ok((prints.len() == PRINTS).then(|| Looks {
                camera: camera.id.clone(),
                prints: prints.iter().map(|p| p.numbers().to_vec()).collect(),
            }))
        });
        match result {
            Ok(Some(looks)) => Read::Face(looks),
            Ok(None) => Read::Ended(
                tr!("Your face couldn’t be recorded. Try again with more light.").into(),
            ),
            Err(why) => Read::Ended(why),
        }
    };
    start(run, tell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_pictures_in_a_row() {
        let mut seen = Seen::default();
        assert_eq!(seen.end(), Read::Nobody);
        assert!(!seen.add(0.8, 0.9));
        // A picture of them
        assert!(!seen.add(0.8, 0.1));
        assert!(!seen.add(0.8, 0.9));
        assert!(!seen.add(0.3, 0.9));
        assert!(!seen.add(0.8, 0.9));
        assert!(seen.add(0.8, 0.9));
        assert_eq!(seen.end(), Read::Wrong);
    }

    #[test]
    fn who_is_closest() {
        let picture = Picture::new(vec![0; 640 * 480 * 3], (640, 480)).unwrap();
        let face = |width: f32| Face {
            x: 0.0,
            y: 0.0,
            width,
            height: width,
            points: [[0.0; 2]; 5],
            score: 1.0,
        };
        let all = [face(100.0), face(200.0), face(20.0)];
        assert_eq!(closest(&all, &picture).unwrap().width, 200.0);
        assert!(closest(&all[2..], &picture).is_none());
    }
}
