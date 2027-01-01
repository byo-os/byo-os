//! RAR and CAB, with the library that `bsdtar` is made of. It is loaded when it is needed, so
//! nothing has to be there to build this. macOS has it, and so do most Linux systems.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use libloading::Library;
use rustix::fs::RawMode;

use crate::formats::{Each, MAX_ENTRIES, Raw, Raws, What, too_many};
use crate::names::parts_of;
use crate::trouble::{Result, Trouble};
use byo_kit::tr;

const NAMES: [&str; 6] = [
    "libarchive.so.13",
    "libarchive.so",
    "/usr/lib/libarchive.2.dylib",
    "/opt/homebrew/opt/libarchive/lib/libarchive.13.dylib",
    "/usr/local/opt/libarchive/lib/libarchive.13.dylib",
    "/opt/local/lib/libarchive.13.dylib",
];

type Handle = *mut c_void;

const OK: c_int = 0;
const END: c_int = 1;
/// Something is strange, but it goes on.
const WARN: c_int = -20;

/// How much is read of the file at once
const BLOCK: usize = 128 * 1024;

/// The functions that we use, as in `archive.h` and `archive_entry.h`
struct Functions {
    new: unsafe extern "C" fn() -> Handle,
    free: unsafe extern "C" fn(Handle) -> c_int,
    support: [unsafe extern "C" fn(Handle) -> c_int; 2],
    open: unsafe extern "C" fn(Handle, *const c_char, usize) -> c_int,
    next: unsafe extern "C" fn(Handle, *mut Handle) -> c_int,
    data: unsafe extern "C" fn(Handle, *mut c_void, usize) -> isize,
    error: unsafe extern "C" fn(Handle) -> *const c_char,
    path: unsafe extern "C" fn(Handle) -> *const c_char,
    path_utf8: unsafe extern "C" fn(Handle) -> *const c_char,
    link: unsafe extern "C" fn(Handle) -> *const c_char,
    size: unsafe extern "C" fn(Handle) -> i64,
    has_size: unsafe extern "C" fn(Handle) -> c_int,
    time: unsafe extern "C" fn(Handle) -> i64,
    kind: unsafe extern "C" fn(Handle) -> RawMode,
    rights: unsafe extern "C" fn(Handle) -> RawMode,
    /// Only newer versions have it.
    is_locked: Option<unsafe extern "C" fn(Handle) -> c_int>,
    // The functions are in it.
    _library: Library,
}

impl Functions {
    fn load() -> Option<Self> {
        // SAFETY: Loading it runs nothing that has to be thought of.
        let library = NAMES
            .iter()
            .find_map(|name| unsafe { Library::new(name) }.ok())?;
        macro_rules! function {
            ($name:literal) => {{
                let name = concat!($name, "\0").as_bytes();
                // SAFETY: These are the types that the headers say.
                *unsafe { library.get(name) }.ok()?
            }};
        }
        Some(Self {
            new: function!("archive_read_new"),
            free: function!("archive_read_free"),
            support: [
                function!("archive_read_support_filter_all"),
                function!("archive_read_support_format_all"),
            ],
            open: function!("archive_read_open_filename"),
            next: function!("archive_read_next_header"),
            data: function!("archive_read_data"),
            error: function!("archive_error_string"),
            path: function!("archive_entry_pathname"),
            path_utf8: function!("archive_entry_pathname_utf8"),
            link: function!("archive_entry_symlink"),
            size: function!("archive_entry_size"),
            has_size: function!("archive_entry_size_is_set"),
            time: function!("archive_entry_mtime"),
            kind: function!("archive_entry_filetype"),
            rights: function!("archive_entry_perm"),
            // SAFETY: See above.
            is_locked: unsafe { library.get(b"archive_entry_is_encrypted\0") }
                .ok()
                .map(|f| *f),
            _library: library,
        })
    }

    fn get() -> Option<&'static Self> {
        static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
        FUNCTIONS.get_or_init(Self::load).as_ref()
    }
}

/// An archive that is being read. Only one thread uses it.
struct Reader {
    functions: &'static Functions,
    handle: Handle,
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: Nobody uses it any more.
        unsafe { (self.functions.free)(self.handle) };
    }
}

impl Reader {
    fn open(path: &Path) -> Result<Self> {
        let functions = Functions::get().ok_or_else(|| {
            Trouble::unsupported(tr!(
                "This type of archive requires libarchive, which isn’t installed"
            ))
        })?;
        let name = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::from)?;
        // SAFETY: It is freed by `drop`.
        let handle = unsafe { (functions.new)() };
        if handle.is_null() {
            return Err(Trouble::new("failed"));
        }
        let reader = Self { functions, handle };
        for support in functions.support {
            // SAFETY: The handle is new. What it can't do isn't an error.
            unsafe { support(handle) };
        }
        // SAFETY: The name ends with 0, and is copied.
        let result = unsafe { (functions.open)(handle, name.as_ptr(), BLOCK) };
        reader.check(result)?;
        Ok(reader)
    }

    fn check(&self, result: c_int) -> Result {
        if result == OK || result == WARN {
            return Ok(());
        }
        // SAFETY: The text belongs to the handle, and is copied.
        let text = unsafe { text_of((self.functions.error)(self.handle)) };
        tracing::info!("libarchive: {}", text.as_deref().unwrap_or("no reason"));
        let text = text.unwrap_or_default().to_lowercase();
        Err(
            match text.contains("encrypt") || text.contains("passphrase") {
                true => {
                    Trouble::unsupported(tr!("Password-protected RAR archives aren’t supported"))
                }
                false => Trouble::damaged(),
            },
        )
    }

    /// The next thing in it. It is only valid until the one after that.
    fn next(&mut self) -> Result<Option<Handle>> {
        let mut entry = std::ptr::null_mut();
        // SAFETY: The handle is open.
        match unsafe { (self.functions.next)(self.handle, &raw mut entry) } {
            END => Ok(None),
            result => self.check(result).map(|()| Some(entry)),
        }
    }

    fn describe(&self, entry: Handle) -> Option<Raw> {
        let f = self.functions;
        // SAFETY: The entry is the current one, and texts are copied.
        let (name, link) = unsafe {
            let name = text_of((f.path_utf8)(entry)).or_else(|| text_of((f.path)(entry)));
            (name?, text_of((f.link)(entry)))
        };
        // How long a mode is depends on the system.
        #[allow(clippy::useless_conversion)]
        // SAFETY: See above.
        let (kind, rights, size, time, is_locked) = unsafe {
            (
                u32::from((f.kind)(entry)),
                u32::from((f.rights)(entry)),
                ((f.has_size)(entry) != 0).then(|| (f.size)(entry)),
                (f.time)(entry),
                f.is_locked.is_some_and(|is_locked| is_locked(entry) != 0),
            )
        };
        let what = match kind {
            0o100_000 => What::File,
            0o040_000 => What::Folder,
            0o120_000 => What::Link(Some(link?)),
            _ => return None,
        };
        Some(Raw {
            // Both have lines of either kind between folders.
            parts: parts_of(&name, true)?,
            what,
            size: size.and_then(|s| s.try_into().ok()),
            time: time.try_into().ok().filter(|t| *t > 0),
            mode: rights & 0o777,
            is_locked,
        })
    }
}

/// # Safety
/// It is a text of the library, or null.
unsafe fn text_of(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: The caller says so.
    let text = unsafe { CStr::from_ptr(text) };
    Some(text.to_string_lossy().into_owned())
}

impl Read for Reader {
    /// What is in the current thing
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: The buffer is as large as it says.
        let count =
            unsafe { (self.functions.data)(self.handle, buffer.as_mut_ptr().cast(), buffer.len()) };
        usize::try_from(count).map_err(|_| {
            // It has said why in the log.
            let _ = self.check(-1);
            io::ErrorKind::InvalidData.into()
        })
    }
}

pub fn list(path: &Path, name: &str) -> Result<Raws> {
    let mut reader = Reader::open(path)?;
    let mut raws = Vec::new();
    while let Some(entry) = reader.next()? {
        if raws.len() > MAX_ENTRIES {
            return Err(too_many());
        }
        raws.push(reader.describe(entry));
    }
    tracing::debug!("{} things in a {name} archive", raws.len());
    Ok(raws)
}

pub fn each(path: &Path, wanted: &dyn Fn(usize) -> bool, f: &mut Each) -> Result {
    let mut reader = Reader::open(path)?;
    let mut number = 0;
    while let Some(entry) = reader.next()? {
        if wanted(number) {
            if reader.describe(entry).is_some_and(|raw| raw.is_locked) {
                let text = tr!("Password-protected RAR archives aren’t supported");
                return Err(Trouble::unsupported(text));
            }
            f(number, &mut reader)?;
        }
        number += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_archives_too() {
        // Nobody can make a RAR without their program, but the library reads the others as well.
        if Functions::get().is_none() {
            return;
        }
        let path = std::env::temp_dir().join(format!("byo-libarchive-{}.tar", std::process::id()));
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o755);
        header.set_mtime(1_766_660_000);
        builder
            .append_data(&mut header, "a/ü.txt", &b"hello"[..])
            .unwrap();
        std::fs::write(&path, builder.into_inner().unwrap()).unwrap();
        let raws = list(&path, "tar").unwrap();
        let raw = raws[0].as_ref().unwrap();
        assert_eq!(raw.parts[0], "a");
        assert_eq!(
            (raw.size, raw.time, raw.mode),
            (Some(5), Some(1_766_660_000), 0o755)
        );
        let mut found = String::new();
        each(&path, &|i| i == 0, &mut |_, data| {
            data.read_to_string(&mut found)?;
            Ok(())
        })
        .unwrap();
        assert_eq!(found, "hello");
        std::fs::write(&path, "nothing of the kind").unwrap();
        assert!(list(&path, "RAR").is_err());
        std::fs::remove_file(path).unwrap();
    }
}
