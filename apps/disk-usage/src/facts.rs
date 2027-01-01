//! What a file system says about a file, which isn't the same everywhere

use std::ffi::OsString;
use std::fs::Metadata;

pub struct Facts {
    /// The volume that it is on. Where nobody says it, all have the same.
    pub device: u64,
    /// Its number on that volume, if there is one
    pub number: Option<u64>,
    /// It has several names.
    pub is_hard: bool,
    pub is_program: bool,
    /// What it takes on the disk, in bytes
    pub allocated: u64,
}

#[cfg(unix)]
pub fn facts(info: &Metadata, _: &[u8]) -> Facts {
    use std::os::unix::fs::MetadataExt as _;
    let number = Some(info.ino()).filter(|n| *n != 0);
    Facts {
        device: info.dev(),
        number,
        is_hard: info.is_file() && info.nlink() > 1 && number.is_some(),
        is_program: info.mode() & 0o111 != 0,
        // Always in units of 512 bytes, whatever those of the volume are
        allocated: info.blocks().saturating_mul(512),
    }
}

/// Windows only says more about a file that is opened, which would take far too long for all of them.
#[cfg(not(unix))]
pub fn facts(info: &Metadata, name: &[u8]) -> Facts {
    /// What NTFS gives to files, unless someone wanted something else for the volume
    const UNIT: u64 = 4096;
    let end = name.rsplit(|b| *b == b'.').next().unwrap_or_default();
    let is_here = info.is_file() && !is_far(info);
    Facts {
        device: 0,
        number: None,
        is_hard: false,
        is_program: end.eq_ignore_ascii_case(b"exe"),
        allocated: if is_here {
            info.len().next_multiple_of(UNIT)
        } else {
            0
        },
    }
}

/// Only its name is here, and its content is with a service such as OneDrive.
#[cfg(windows)]
pub fn is_far(info: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    info.file_attributes() & (RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(not(any(unix, windows)))]
fn is_far(_: &Metadata) -> bool {
    false
}

/// The name that some bytes of `OsStr::as_encoded_bytes` stand for
#[cfg(unix)]
pub fn name(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStringExt as _;
    OsString::from_vec(bytes.to_owned())
}

/// Windows allows names that aren't text, but hardly anything makes them.
#[cfg(not(unix))]
pub fn name(bytes: &[u8]) -> OsString {
    String::from_utf8_lossy(bytes).into_owned().into()
}
