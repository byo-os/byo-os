//! “Keyboard and Pointer” on the page of displays: which devices are next to them, so that the pointer gets there over an
//! edge. `byo-reach` does that, see `services/reach/REACH.md`.

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::parts::{card_with_note, row, select, switch};
use crate::settings::Settings;

pub const OBSERVED: [&str; 2] = ["reach-device", "screen-neighbor"];

const SIDES: &str = "none=Not Next to It\nleft=Left\nright=Right\ntop=Above\nbottom=Below";

#[derive(Default)]
pub struct Neighbors {
    tree: ObjectTree,
    /// The number of the next request
    seq: u64,
}

/// Why the pointer can't go there now
fn why(state: &str) -> &'static str {
    match state {
        "offline" => "Not connected",
        "far" => "Not on the same network",
        "locked" => "Locked",
        "denied" => "Doesn’t allow control",
        "connecting" => "Connecting…",
        _ => "",
    }
}

impl Neighbors {
    /// Returns whether it was about one of them.
    pub fn update(&mut self, commands: &[Command]) -> bool {
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => OBSERVED.contains(&kind.as_ref()),
            _ => false,
        };
        if !commands.iter().any(is_ours) {
            return false;
        }
        self.tree.apply(commands, str::to_owned, |_, _| ());
        true
    }

    pub fn draw(&self, settings: &Settings, page: &mut Page) {
        let devices = self.tree.objects_of_type("reach-device");
        let mut devices: Vec<_> = devices.into_iter().filter(|d| is(d, "control")).collect();
        if devices.is_empty() {
            return;
        }
        devices.sort_by_key(|d| (text(d, "name"), text(d, "device")));
        let neighbors = self.tree.objects_of_type("screen-neighbor");
        let is_on = settings.get("devices-one-pointer") != "false";
        let note = "Push the pointer against the edge of the display to get to a device next to it";
        card_with_note("neighbors", "Keyboard and Pointer", note, page, |page| {
            let label = "One Keyboard and Pointer for All Devices";
            row("neighbors-r", label, "", page, |page| {
                switch("opt-devices-one-pointer", is_on, page);
            });
            for device in devices.iter().filter(|_| is_on) {
                let id = text(device, "device");
                let found = neighbors.iter().find(|n| text(n, "device") == id);
                let side = found.map_or("none", |n| text(n, "side"));
                let note = found.map_or("", |n| why(text(n, "state")));
                row(
                    &format!("neighbor-{id}-r"),
                    text(device, "name"),
                    note,
                    page,
                    |page| {
                        select(&format!("neighbor-{id}"), SIDES, side, page);
                    },
                );
            }
        });
    }

    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let Some(device) = id.strip_prefix("neighbor-").filter(|_| kind == "change") else {
            return false;
        };
        let side = get(props, "value").unwrap_or("none");
        let wanted = [val("device", device), val("side", side)];
        let seq = self.seq;
        self.seq += 1;
        out.batch(|em| em.request("arrange", seq, "reach:main", &wanted));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    #[test]
    fn another_side() {
        let (out, take) = test_out();
        let mut neighbors = Neighbors::default();
        let commands = "+reach-device r:d device=d1 name=Office control +view r:v";
        assert!(neighbors.update(&byo::parser::parse(commands).unwrap()));
        assert!(!neighbors.update(&byo::parser::parse("+view r:w").unwrap()));
        assert!(neighbors.event("change", "neighbor-d1", &[val("value", "left")], &out));
        assert!(take().contains("?arrange 0 reach:main device=d1 side=left"));
        assert!(!neighbors.event("press", "neighbor-d1", &[], &out));
    }
}
