//! One's own other devices, for “Send to Device” in the menu of files. `byo-transfer` does the sending, and shows how far it is.

use std::collections::BTreeMap;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::shorten;
use byo_kit::props::{get, has};

pub const KIND: &str = "linked-device";
/// Who made these objects. Any other program is somebody else.
const FROM: &str = "devices:";
/// What gets the request
pub const TO: &str = "transfer:files";
/// What the answer is to
pub const REQUEST: &str = "send";
/// The IDs of alerts begin with that.
pub const FAILED: &str = "unsent";

#[derive(Default)]
struct Device {
    name: String,
    is_own: bool,
    is_this: bool,
}

#[derive(Default)]
pub struct Devices {
    all: BTreeMap<String, Device>,
    failed: u32,
}

impl Devices {
    pub fn observe(&mut self, id: &str, props: &[Prop], is_patch: bool) {
        let Some(id) = id.strip_prefix(FROM) else {
            return;
        };
        let device = self.all.entry(id.to_owned()).or_default();
        if !is_patch {
            *device = Device::default();
        }
        if let Some(name) = get(props, "name") {
            // Names are from the other device.
            let name: String = name.chars().filter(|c| !c.is_control()).collect();
            device.name = shorten(&name, 40);
        }
        // These never change.
        device.is_own |= has(props, "own");
        device.is_this |= has(props, "this");
    }

    pub fn forget(&mut self, id: &str) {
        if let Some(id) = id.strip_prefix(FROM) {
            self.all.remove(id);
        }
    }

    /// The IDs and names of those that something can be sent to
    pub fn others(&self) -> Vec<(&str, &str)> {
        let all = self.all.iter().filter(|(_, d)| d.is_own && !d.is_this);
        let mut all: Vec<_> = all.map(|(id, d)| (&**id, &*d.name)).collect();
        all.sort_by_key(|(_, name)| name.to_lowercase());
        all
    }

    /// The props for sending these, if the device is still there
    pub fn wanted(&self, id: &str, files: &[PathBuf]) -> Option<[Prop; 2]> {
        let (id, _) = self.others().into_iter().find(|(i, _)| *i == id)?;
        let paths: Vec<_> = files.iter().map(|p| p.to_string_lossy()).collect();
        Some([
            val("to", format!("device:{id}")),
            val("paths", paths.join("\n")),
        ])
    }

    /// Say so if it isn't possible. Everything after that is a `task` of `byo-transfer`.
    pub fn answered(&mut self, props: &[Prop], out: &SharedOut) {
        let text = match get(props, "error") {
            None => return,
            Some("unhandled") => "The service for sending files isn’t running.",
            Some(_) => get(props, "text").unwrap_or_default(),
        };
        self.failed += 1;
        let id = format!("{FAILED}{}", self.failed);
        out.page(|page| {
            Alert::new("The files couldn’t be sent")
                .text(text)
                .put(&id, page)
        });
    }
}
