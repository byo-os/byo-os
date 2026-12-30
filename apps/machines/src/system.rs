//! What depends on the system that this runs on.

use std::fs::{self, DirBuilder};
use std::io;
#[cfg(not(target_os = "wasi"))]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};

use crate::machine::Arch;

pub use platform::*;

/// How many processors this computer has
pub fn cpus() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

/// Whether machines of a kind can run on the processor itself, and why not
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Speed {
    /// With what QEMU calls this
    Fast(&'static str),
    /// It is a different kind of processor.
    #[default]
    Different,
    /// The system has nothing for it, or doesn't let us, with what helps
    Slow(&'static str),
}

pub fn speed(arch: Arch) -> Speed {
    match Arch::of_host() == Some(arch) {
        true => accelerator(),
        false => Speed::Different,
    }
}

/// A folder that nobody else may look into, for sockets. Their paths can only have about a hundred characters.
#[cfg(not(target_os = "wasi"))]
pub fn runtime_folder() -> io::Result<PathBuf> {
    // SAFETY: It can't fail.
    let user = unsafe { libc::getuid() };
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = match folder.filter(|f| f.is_absolute() && f.as_os_str().len() < 60) {
        Some(folder) => folder.join("byo-machines"),
        None => std::env::temp_dir().join(format!("byo-machines-{user}")),
    };
    private_folder(&folder, user)?;
    Ok(folder)
}

/// Make it, or make sure that it is ours. Somebody else could have made it before.
#[cfg(not(target_os = "wasi"))]
fn private_folder(folder: &Path, user: u32) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let found = fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != user || found.mode() & 0o077 != 0 {
        let path = folder.display();
        let why = format!("“{path}” can be opened by other people");
        return Err(io::Error::other(why));
    }
    Ok(())
}

/// The same inside of one that is ours
#[cfg(not(target_os = "wasi"))]
pub fn private_subfolder(folder: &Path) -> io::Result<()> {
    // SAFETY: It can't fail.
    private_folder(folder, unsafe { libc::getuid() })
}

#[cfg(target_os = "wasi")]
pub fn runtime_folder() -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "QEMU needs a BYO host.",
    ))
}

#[cfg(target_os = "wasi")]
pub fn private_subfolder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Speed;

    /// What plays sound, the best one first
    pub const SOUND: &[&str] = &["coreaudio"];

    pub fn has_sound(_name: &str) -> bool {
        true
    }

    fn read<T: Default>(name: &std::ffi::CStr) -> Option<T> {
        let mut value = T::default();
        let mut size = size_of::<T>();
        // SAFETY: There is as much space as `size` says, and only numbers are read.
        let result = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&raw mut value).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (result == 0 && size == size_of::<T>()).then_some(value)
    }

    /// The memory of this computer, in megabytes
    pub fn memory() -> u32 {
        read::<u64>(c"hw.memsize").map_or(4096, |bytes| (bytes >> 20) as u32)
    }

    pub fn accelerator() -> Speed {
        match read::<i32>(c"kern.hv_support") {
            Some(1) => Speed::Fast("hvf"),
            _ => Speed::Slow("This Mac doesn’t support hardware virtualization."),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use std::fs::File;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::Speed;

    /// What plays sound, the best one first
    pub const SOUND: &[&str] = &["pipewire", "pa", "alsa"];

    /// QEMU ends at once if it can't have what it was told to use.
    pub fn has_sound(name: &str) -> bool {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let has = |path: &str| folder.as_ref().is_some_and(|f| f.join(path).exists());
        match name {
            "pipewire" => has("pipewire-0"),
            "pa" => has("pulse/native"),
            _ => Path::new("/dev/snd/controlC0").exists(),
        }
    }

    /// The memory of this computer, in megabytes
    pub fn memory() -> u32 {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let line = text.lines().find_map(|l| l.strip_prefix("MemTotal:"));
        let kilobytes = line.and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
        kilobytes.map_or(4096, |k| (k >> 10) as u32)
    }

    pub fn accelerator() -> Speed {
        match File::options().read(true).write(true).open("/dev/kvm") {
            Ok(_) => Speed::Fast("kvm"),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Speed::Slow(
                "You don’t have permission to use KVM. Add your account to the “kvm” group, then log in again.",
            ),
            Err(_) => Speed::Slow(
                "KVM isn’t available. Hardware virtualization may be turned off in the firmware settings of this computer.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer() {
        assert!(cpus() > 0 && memory() > 0);
    }

    #[test]
    fn others_may_not_look() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("byo-machines-own-{}", std::process::id()));
        private_subfolder(&folder).unwrap();
        private_subfolder(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(private_subfolder(&folder).is_err());
        fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink("/", &folder).unwrap();
        assert!(private_subfolder(&folder).is_err());
        fs::remove_file(&folder).unwrap();
    }
}
