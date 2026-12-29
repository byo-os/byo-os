//! What counts for everything that comes from other devices, however it does.

use std::fs::File;
use std::path::Path;

use byo::tree::ObjectTree;
use byo_kit::objects::{is, text};

/// No disk has room for more.
pub const LARGEST: u64 = 1 << 50;
/// So much has to stay free on the disk.
pub const RESERVE: u64 = 1_000_000_000;
/// The names of files and folders that aren't complete yet begin with this. They are never shown, sent or shared.
pub const HIDDEN: &str = ".byo-incoming-";

/// Whether all that goes over the network may cost something, from the `network` objects
pub fn is_metered(tree: &ObjectTree) -> bool {
    let all = tree.objects_of_type("network").into_iter();
    // A VPN goes over another one, which knows what it costs.
    let all = all.filter(|n| text(n, "state") == "connected" && text(n, "kind") != "vpn");
    let all: Vec<_> = all.collect();
    !all.is_empty() && all.iter().all(|n| is(n, "metered"))
}

/// Say that a file is from someone else, so that the system asks before it is opened as a program.
pub fn mark(file: &File) {
    let flags = rustix::fs::XattrFlags::empty();
    let (name, value) = match cfg!(target_os = "macos") {
        true => {
            let value = format!("0081;{:x};BYO/OS;", crate::send::now());
            ("com.apple.quarantine", value)
        }
        false => ("user.byo.received", "1".to_owned()),
    };
    // Not every disk can keep that.
    if let Err(e) = rustix::fs::fsetxattr(file, name, value.as_bytes(), flags) {
        tracing::debug!("can't mark a received file: {e}");
    }
}

/// How much more there is room for on a disk
pub fn room(folder: &Path) -> Option<u64> {
    let disk = rustix::fs::statvfs(folder).ok()?;
    Some(disk.f_bavail.saturating_mul(disk.f_frsize))
}
