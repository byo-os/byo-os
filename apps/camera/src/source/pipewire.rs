//! Cameras that only PipeWire has. Those that the kernel gives us as they are come from `v4l2.rs`. But the cameras of many
//! phones and of newer laptops need libcamera, which PipeWire uses, and some are those of other programs or devices.
//!
//! GStreamer reads them, as a program: `gst-launch-1.0` with the plug-in of PipeWire.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use byo_kit::component;

use super::pipe::Pipe;
use super::{Backend, Camera, Facing, Feed, Wish};

const NAME: &str = "pipewire";

pub struct PipeWire;

fn program() -> Option<PathBuf> {
    component::program("gst-launch-1.0")
}

/// What `pw-dump` writes, as text. `None` if it isn't there or PipeWire doesn't run
fn dump() -> Option<String> {
    let mut command = Command::new(component::program("pw-dump")?);
    let output = command
        .arg("--no-colors")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let is_right = output.status.success();
    is_right.then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The cameras in that
fn of_dump(dump: &serde_json::Value) -> Vec<Camera> {
    let objects = dump.as_array().map(Vec::as_slice).unwrap_or_default();
    let cameras = objects.iter().filter_map(|object| {
        let props = &object["info"]["props"];
        let text = |name: &str| props[name].as_str();
        // `v4l2.rs` has the others.
        if text("media.class") != Some("Video/Source") || text("api.v4l2.path").is_some() {
            return None;
        }
        let id = text("node.name")?;
        let name = ["node.description", "node.nick"]
            .iter()
            .find_map(|n| text(n));
        let facing = match text("api.libcamera.location") {
            Some("front") => Facing::Front,
            Some("back") => Facing::Back,
            _ => Facing::Unknown,
        };
        Some(Camera {
            id: id.to_owned(),
            name: name.unwrap_or(id).to_owned(),
            facing,
            turn: 0,
            device: id.to_owned(),
        })
    });
    let mut cameras: Vec<Camera> = cameras.collect();
    cameras.sort_by(|a, b| a.id.cmp(&b.id));
    cameras
}

/// The steps of GStreamer: from the camera to `yuv4mpeg` on its stdout
fn steps(camera: &str, wish: Wish) -> Vec<String> {
    let (width, height) = wish.size;
    // A range, so that it is never made larger
    let size = format!(
        "video/x-raw,format=I420,width=[2,{width}],height=[2,{height}],pixel-aspect-ratio=1/1"
    );
    let source = format!("target-object={camera}");
    let steps: [&[&str]; 8] = [
        &["-q", "pipewiresrc", &source, "do-timestamp=true"],
        // JPEG and so on, if it is that
        &["decodebin"],
        // What is late isn't needed any more.
        &["queue", "leaky=downstream", "max-size-buffers=2"],
        &["videoconvert"],
        &["videoscale"],
        &[&size],
        &["y4menc"],
        &["fdsink", "fd=1", "sync=false"],
    ];
    let steps = steps.map(|s| s.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>());
    steps.join(&"!".to_owned())
}

impl Backend for PipeWire {
    fn name(&self) -> &'static str {
        NAME
    }

    fn list(&self) -> Result<Vec<Camera>, String> {
        let cameras = dump().and_then(|text| serde_json::from_str(&text).ok());
        let cameras = cameras.map(|all| of_dump(&all)).unwrap_or_default();
        if !cameras.is_empty() && program().is_none() {
            let name = &cameras[0].name;
            return Err(format!(
                "“{name}” requires GStreamer with its plug-in for PipeWire. Install both with your system’s package manager."
            ));
        }
        Ok(cameras)
    }

    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let failed = |why: &str| {
            tracing::warn!("GStreamer can't open {}: {why}", camera.device);
            format!("“{}” couldn’t be turned on.", camera.name)
        };
        let program = program().ok_or_else(|| failed("it isn't installed"))?;
        let mut command = Command::new(program);
        command.args(steps(&camera.device, wish));
        let mut pipe = Pipe::start(&mut command).map_err(|e| failed(&e.to_string()))?;
        pipe.begin().map_err(|e| failed(e.trim()))?;
        Ok(Box::new(pipe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_others_dont_have() {
        let dump = serde_json::json!([
            {"info": {"props": {"media.class": "Video/Source", "node.name": "libcamera_input.back",
                "node.description": "Back", "api.libcamera.location": "back"}}},
            {"info": {"props": {"media.class": "Video/Source", "node.name": "v4l2_input.usb",
                "api.v4l2.path": "/dev/video0"}}},
            {"info": {"props": {"media.class": "Audio/Source", "node.name": "mic"}}},
            {"id": 3},
        ]);
        let found = of_dump(&dump);
        assert_eq!(found.len(), 1);
        assert_eq!((&*found[0].name, found[0].facing), ("Back", Facing::Back));
        assert!(of_dump(&serde_json::Value::Null).is_empty());
    }

    #[test]
    fn what_gstreamer_does() {
        let wish = Wish { size: (1280, 720) };
        let steps = steps("a b", wish);
        assert_eq!(steps[..3], ["-q", "pipewiresrc", "target-object=a b"]);
        assert!(steps.iter().any(|s| s.contains("width=[2,1280]")));
        assert_eq!(steps.last().unwrap(), "sync=false");
        assert_eq!(steps.iter().filter(|s| *s == "!").count(), 7);
    }
}
