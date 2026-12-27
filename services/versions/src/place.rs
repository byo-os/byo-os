//! Which folders are on other computers. Looking for changes means to look at each file there, which can take minutes, so
//! that only happens if someone asks for it. If the connection is gone, even looking at such a folder never ends, so on Linux it is
//! found out without that.

use std::path::Path;

#[cfg(target_os = "linux")]
pub fn is_far(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mounts = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    is_far_in(&mounts, folder.as_os_str().as_bytes())
}

#[cfg(target_os = "macos")]
pub fn is_far(folder: &Path) -> bool {
    /// `MNT_LOCAL`
    const LOCAL: u32 = 0x1000;
    rustix::fs::statfs(folder).is_ok_and(|s| s.f_flags & LOCAL == 0)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn is_far(_: &Path) -> bool {
    false
}

/// What `mountinfo` calls those of other computers. Something with `fuse` can be anything, such as `sshfs`.
#[cfg(any(target_os = "linux", test))]
fn is_far_kind(kind: &[u8]) -> bool {
    let far: [&[u8]; 14] = [
        b"nfs",
        b"nfs4",
        b"cifs",
        b"smb3",
        b"smbfs",
        b"9p",
        b"afs",
        b"ceph",
        b"glusterfs",
        b"ncpfs",
        b"davfs",
        b"virtiofs",
        b"vboxsf",
        b"autofs",
    ];
    far.contains(&kind) || kind.starts_with(b"fuse.")
}

/// Whether the last thing that is mounted above a folder is one of those
#[cfg(any(target_os = "linux", test))]
fn is_far_in(mounts: &[u8], folder: &[u8]) -> bool {
    let mut best = (0, false);
    for line in mounts.split(|b| *b == b'\n') {
        let mut fields = line.split(|b| *b == b' ');
        let Some(point) = fields.nth(4).map(plain) else {
            continue;
        };
        let mut rest = fields.skip_while(|f| *f != b"-").skip(1);
        let Some(kind) = rest.next() else {
            continue;
        };
        let is_above = folder
            .strip_prefix(&*point)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/") || point.ends_with(b"/"));
        // Something can be mounted on top of another one.
        if is_above && point.len() >= best.0 {
            best = (point.len(), is_far_kind(kind));
        }
    }
    best.1
}

/// Spaces and so on are written as `\040`.
#[cfg(any(target_os = "linux", test))]
fn plain(field: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((first, after)) = rest.split_first() {
        let digits = after.get(..3).filter(|_| *first == b'\\');
        let digits = digits.and_then(|d| std::str::from_utf8(d).ok());
        match digits.and_then(|d| u8::from_str_radix(d, 8).ok()) {
            Some(byte) => {
                all.push(byte);
                rest = &after[3..];
            }
            None => {
                all.push(*first);
                rest = after;
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_computers() {
        let mounts = br"22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
40 22 0:50 / /mnt/my\040share rw - nfs4 server:/a rw
41 22 0:51 / /home/ana/far rw - fuse.sshfs ana@b: rw
42 40 8:2 / /mnt/my\040share/disk rw - xfs /dev/sdb1 rw
";
        let is_far = |path: &str| is_far_in(mounts, path.as_bytes());
        assert!(is_far("/mnt/my share"));
        assert!(is_far("/mnt/my share/a/b"));
        assert!(!is_far("/mnt/my share/disk/a"));
        assert!(!is_far("/mnt/my shared"));
        assert!(is_far("/home/ana/far/x"));
        assert!(!is_far("/home/ana"));
    }
}
