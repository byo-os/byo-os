//! AVFoundation produces video-range NV12. Reuse the existing camera
//! controller, image processing, effects and encoding without a subprocess.
use byo_cameras::{
    frame::Frame,
    source::{Backend, Camera, Facing, Feed, Wish},
};
use std::ffi::{CString, c_char, c_void};

unsafe extern "C" {
    fn apple_cameras(data: *mut c_char, capacity: usize) -> usize;
    fn apple_camera_open(id: *const c_char, w: usize, h: usize) -> *mut c_void;
    fn apple_camera_read(
        stream: *mut c_void,
        data: *mut u8,
        capacity: usize,
        w: *mut usize,
        h: *mut usize,
    ) -> isize;
    fn apple_camera_close(stream: *mut c_void);
}

pub struct Capture;
struct Stream(*mut c_void, Vec<u8>);
// SAFETY: a single owner reads the retained session. Swift serializes
// publication and shutdown independently of the worker thread identity.
unsafe impl Send for Stream {}
impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: releases the retain returned by apple_camera_open once.
        unsafe { apple_camera_close(self.0) }
    }
}

impl Feed for Stream {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: the retained stream fills at most the supplied length.
        let n =
            unsafe { apple_camera_read(self.0, self.1.as_mut_ptr(), self.1.len(), &mut w, &mut h) };
        if n == 0 {
            return Ok(None);
        }
        if n < 0 || w > 4096 || h > 4096 {
            return Err("Unsupported camera format".into());
        }
        Frame::from_nv12(&self.1[..n as usize], w, (w, h))
            .map(Some)
            .ok_or_else(|| "Incomplete camera frame".into())
    }
}
impl Backend for Capture {
    fn name(&self) -> &'static str {
        "apple"
    }
    fn list(&self) -> Result<Vec<Camera>, String> {
        let mut data = vec![0u8; 65536];
        // SAFETY: caller-owned buffer with explicit byte capacity.
        let n = unsafe { apple_cameras(data.as_mut_ptr().cast(), data.len()) };
        let devices: Vec<serde_json::Value> =
            serde_json::from_slice(&data[..n]).map_err(|e| e.to_string())?;
        Ok(devices
            .iter()
            .filter_map(|entry| {
                let id = entry["id"].as_str()?.to_owned();
                let facing = match entry["position"].as_str()? {
                    "1" => Facing::Back,
                    "2" => Facing::Front,
                    _ => Facing::Unknown,
                };
                Some(Camera {
                    id: id.clone(),
                    device: id,
                    name: entry["name"].as_str()?.to_owned(),
                    facing,
                    turn: 0,
                })
            })
            .collect())
    }
    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let id = CString::new(camera.device.clone()).map_err(|e| e.to_string())?;
        // SAFETY: Swift copies the borrowed string and returns one retain.
        let stream =
            unsafe { apple_camera_open(id.as_ptr(), wish.size.0 as usize, wish.size.1 as usize) };
        if stream.is_null() {
            return Err("Camera unavailable. Check Camera access in Settings.".into());
        }
        Ok(Box::new(Stream(stream, vec![0; 4096 * 2160 * 3 / 2])))
    }
}
