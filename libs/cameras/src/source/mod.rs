//! Where pictures come from. Each kind of camera is a [`Backend`], which only has to list what there is, and give one [`Frame`]
//! after the other. To add one, write it next to these, and put it into [`all`].

// Both are only text and other programs, so their tests run everywhere.
#[cfg(any(not(target_os = "linux"), test))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod avfoundation;
mod pattern;
mod pipe;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod pipewire;
#[cfg(target_os = "linux")]
mod v4l2;

use std::path::PathBuf;
use std::time::Duration;

use byo::screens::Screens;

use crate::frame::Frame;

/// How long a [`Feed`] waits for a picture before it says that there is none yet
pub const WAIT: Duration = Duration::from_millis(200);

/// If a camera gives nothing for so long, it doesn't work.
pub const LONGEST: Duration = Duration::from_secs(12);

/// Where a camera looks
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Facing {
    /// At whoever holds the device
    Front,
    Back,
    /// It isn't built in, or nobody knows. On a computer, it nearly always looks at whoever sits there.
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    /// What it is saved as. It stays the same as long as the camera is plugged in at the same place.
    pub id: String,
    /// For people
    pub name: String,
    pub facing: Facing,
    /// How far its pictures have to be turned to the left, in quarters, to be upright while the device is
    pub turn: u32,
    /// Where the backend finds it now
    pub device: String,
}

impl Camera {
    /// How far to turn its pictures to the left now. One that isn't built in doesn't turn with the device.
    pub fn turned(&self, screens: &Screens) -> u32 {
        let device = screens.iter().find(|s| s.is_phone());
        let orientation = device.and_then(|s| s.orientation.as_deref());
        // The device was turned to the left by so many quarters, and the world to the right for what is on its back.
        let quarters = orientation.and_then(|o| byo::screens::quarters(o, false));
        let quarters = u32::from(quarters.unwrap_or(0));
        let more = match self.facing {
            Facing::Back => quarters,
            Facing::Front => 4 - quarters,
            Facing::Unknown => 0,
        };
        (self.turn + more) % 4
    }
}

/// The one to begin with. On a phone, the one on the back is the good one.
pub fn usual(cameras: &[Camera], is_phone: bool) -> Option<&Camera> {
    let mut all = cameras.iter();
    let back = all.find(|c| is_phone && c.facing == Facing::Back);
    back.or_else(|| cameras.first())
}

/// The one that looks the other way, or else the next one
pub fn other<'a>(cameras: &'a [Camera], now: &Camera) -> Option<&'a Camera> {
    let facing = match now.facing {
        Facing::Front => Some(Facing::Back),
        Facing::Back => Some(Facing::Front),
        Facing::Unknown => None,
    };
    let at = cameras.iter().position(|c| c.id == now.id).unwrap_or(0);
    let opposite = cameras.iter().position(|c| Some(c.facing) == facing);
    let next = opposite.unwrap_or((at + 1) % cameras.len().max(1));
    cameras.get(next).filter(|_| next != at)
}

/// What people want
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wish {
    /// The largest size, in pixels
    pub size: (u32, u32),
}

/// A camera that is on. It is off once this is dropped.
pub trait Feed: Send {
    /// The next picture, or `None` if there is none within [`WAIT`]. An error is for people, and the last thing that comes.
    fn next(&mut self) -> Result<Option<Frame>, String>;
}

pub trait Backend: Send + Sync {
    /// In the ID of its cameras
    fn name(&self) -> &'static str;
    /// Which cameras there are. The error is for people, if there are some that can't be used.
    fn list(&self) -> Result<Vec<Camera>, String>;
    /// Turn one on. The error is for people.
    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String>;
}

/// If this variable is there, a picture that moves is the only camera, for tests and pictures of the app. If it is the path of a
/// picture (PNG or JPEG), the camera shows that.
pub const PATTERN: &str = "BYO_CAMERA_PATTERN";

/// An embedded host can supply the capture API that owns device permissions.
/// A fresh backend is constructed for each controller.
static HOST: std::sync::OnceLock<fn() -> Box<dyn Backend>> = std::sync::OnceLock::new();

pub fn install(factory: fn() -> Box<dyn Backend>) {
    let _ = HOST.set(factory);
}

/// Those for this system
pub fn all() -> Vec<Box<dyn Backend>> {
    if let Some(value) = std::env::var_os(PATTERN) {
        let path = PathBuf::from(value);
        let path = path.is_file().then_some(path);
        return vec![Box::new(pattern::Pattern { path })];
    }
    if let Some(make) = HOST.get() {
        return vec![make()];
    }
    #[cfg(target_os = "linux")]
    let all: Vec<Box<dyn Backend>> = vec![Box::new(v4l2::V4l2), Box::new(pipewire::PipeWire)];
    #[cfg(not(target_os = "linux"))]
    let all: Vec<Box<dyn Backend>> = vec![Box::new(avfoundation::AvFoundation)];
    all
}

/// All cameras of these, and why some can't be used
pub fn list(backends: &[Box<dyn Backend>]) -> (Vec<Camera>, Option<String>) {
    let mut trouble = None;
    let mut cameras = Vec::new();
    for backend in backends {
        match backend.list() {
            Ok(found) => cameras.extend(found.into_iter().map(|c| Camera {
                id: format!("{}:{}", backend.name(), c.id),
                ..c
            })),
            Err(e) => trouble = trouble.or(Some(e)),
        }
    }
    (cameras, trouble)
}

pub fn open(
    backends: &[Box<dyn Backend>],
    camera: &Camera,
    wish: Wish,
) -> Result<Box<dyn Feed>, String> {
    let name = camera.id.split(':').next().unwrap_or_default();
    let backend = backends.iter().find(|b| b.name() == name);
    let backend = backend.ok_or_else(|| "This camera is no longer available.".to_owned())?;
    backend.open(camera, wish)
}

/// Tell each time that a camera may have come or gone, as long as that returns true. Nobody tells us on a Mac.
pub fn watch(tell: impl Fn() -> bool + Send + 'static) {
    #[cfg(target_os = "linux")]
    v4l2::watch(tell);
    #[cfg(not(target_os = "linux"))]
    drop(tell);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(id: &str, facing: Facing) -> Camera {
        Camera {
            id: id.to_owned(),
            name: id.to_owned(),
            facing,
            turn: 0,
            device: String::new(),
        }
    }

    #[test]
    fn which_one() {
        let all = [
            camera("a", Facing::Front),
            camera("b", Facing::Unknown),
            camera("c", Facing::Back),
        ];
        let id = |c: Option<&Camera>| c.map(|c| c.id.clone()).unwrap_or_default();
        assert_eq!(id(usual(&all, false)), "a");
        assert_eq!(id(usual(&all, true)), "c");
        assert_eq!(id(usual(&all[..2], true)), "a");
        assert_eq!(id(usual(&[], true)), "");
        assert_eq!(id(other(&all, &all[0])), "c");
        assert_eq!(id(other(&all, &all[1])), "c");
        assert_eq!(id(other(&all, &all[2])), "a");
        assert_eq!(id(other(&all[..1], &all[0])), "");
    }
}
