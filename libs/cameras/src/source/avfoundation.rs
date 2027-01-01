//! Cameras of a Mac, with `ffmpeg`, which knows AVFoundation. macOS asks once whether the program that has started BYO/OS, such as
//! Terminal, may use the camera.

use byo_kit::tr;
use std::process::Command;
use std::time::Duration;

use byo_kit::{component, programs};

use super::pipe::Pipe;
use super::{Backend, Camera, Facing, Feed, Wish};

/// What to try, one after the other, as a camera only takes sizes and speeds that it has
const SIZES: [(u32, u32); 3] = [(1920, 1080), (1280, 720), (640, 480)];

pub struct AvFoundation;

fn ffmpeg() -> Option<Command> {
    let mut command = Command::new(component::program("ffmpeg")?);
    command.args(["-hide_banner", "-f", "avfoundation"]);
    Some(command)
}

/// The names of cameras in what `ffmpeg` writes about devices, with the number of each
fn devices(text: &str) -> Vec<(String, String)> {
    let lines = text
        .lines()
        .skip_while(|l| !l.contains("video devices:"))
        .skip(1)
        .take_while(|l| !l.contains("audio devices:"));
    let devices = lines.filter_map(|line| {
        // `[AVFoundation indev @ 0x7f8] [0] FaceTime HD Camera`
        let (_, rest) = line.split_once("] [")?;
        let (number, name) = rest.split_once("] ")?;
        number.parse::<u32>().ok()?;
        let is_screen = name.starts_with("Capture screen");
        (!is_screen).then(|| (number.to_owned(), name.trim().to_owned()))
    });
    devices.collect()
}

impl Backend for AvFoundation {
    fn name(&self) -> &'static str {
        "avfoundation"
    }

    fn list(&self) -> Result<Vec<Camera>, String> {
        // Without it, the app offers to install it.
        let Some(mut command) = ffmpeg() else {
            return Ok(Vec::new());
        };
        command.args(["-list_devices", "true", "-i", ""]);
        let done = programs::run(&mut command, Duration::from_secs(20));
        let done = done.map_err(|e| tr!("ffmpeg couldn’t be started: {error}", error = e))?;
        let found = devices(&done.errors);
        let cameras = found.into_iter().map(|(number, name)| Camera {
            id: name.clone(),
            name,
            facing: Facing::Unknown,
            turn: 0,
            device: number,
        });
        Ok(cameras.collect())
    }

    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let is_wanted = |size: &&(u32, u32)| size.0 <= wish.size.0 && size.1 <= wish.size.1;
        let sizes = SIZES.iter().filter(is_wanted).copied().map(Some);
        let mut last = String::new();
        // Without a size at the end, whatever it has
        for size in sizes.chain([None]) {
            let mut command =
                ffmpeg().ok_or_else(|| component::list::component("ffmpeg").hint())?;
            command.args(["-loglevel", "error", "-framerate", "30"]);
            if let Some((width, height)) = size {
                command.args(["-video_size", &format!("{width}x{height}")]);
            }
            command.args(["-i", &format!("{}:none", camera.device)]);
            command.args(["-pix_fmt", "yuv420p", "-f", "yuv4mpegpipe", "pipe:1"]);
            let mut pipe = Pipe::start(&mut command)
                .map_err(|e| tr!("ffmpeg couldn’t be started: {error}", error = e))?;
            match pipe.begin() {
                Ok(()) => return Ok(Box::new(pipe)),
                Err(e) => last = e,
            }
        }
        tracing::warn!("ffmpeg can't open {}: {}", camera.name, last.trim());
        Err(format!(
            "“{}” couldn’t be turned on. The app that started BYO/OS, such as Terminal, may not be allowed to use the camera. \
             You can change this in System Settings > Privacy & Security > Camera.",
            camera.name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ffmpeg_lists() {
        let text = "[AVFoundation indev @ 0x7f8] AVFoundation video devices:
[AVFoundation indev @ 0x7f8] [0] FaceTime HD Camera
[AVFoundation indev @ 0x7f8] [1] Ana’s iPhone Camera
[AVFoundation indev @ 0x7f8] [2] Capture screen 0
[AVFoundation indev @ 0x7f8] AVFoundation audio devices:
[AVFoundation indev @ 0x7f8] [0] MacBook Pro Microphone
: Input/output error";
        let found = devices(text);
        let expected = [("0", "FaceTime HD Camera"), ("1", "Ana’s iPhone Camera")];
        let expected = expected.map(|(n, name)| (n.to_owned(), name.to_owned()));
        assert_eq!(found, expected);
        assert!(devices("ffmpeg: not found").is_empty());
    }
}
