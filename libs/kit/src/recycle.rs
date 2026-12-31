//! The Recycle Bin of Windows. Each drive has one, with a folder for each person. A file in it is called `$R1A2B3C.txt`, and
//! `$I1A2B3C.txt` next to it says what it was.

use std::path::{Path, PathBuf};

/// Its folder on each drive
pub const FOLDER: &str = "$Recycle.Bin";

/// Where it says what a file in it was. `None` if it isn't there
pub fn info_of(path: &Path) -> Option<PathBuf> {
    let bin = path.parent()?.parent()?.file_name()?.to_str()?;
    let name = path.file_name()?.to_str()?.strip_prefix("$R")?;
    let is_bin = bin.eq_ignore_ascii_case(FOLDER);
    is_bin.then(|| path.with_file_name(format!("$I{name}")))
}

pub fn is_info(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    name.is_some_and(|n| n.starts_with("$I"))
}

/// The path in a file with what something was: after a version, its size and when it was deleted, each with 8 bytes, there is
/// how long the path is since version 2, and the path in UTF-16 until a 0.
pub fn origin_in(data: &[u8]) -> Option<PathBuf> {
    let version = u64::from_le_bytes(data.get(..8)?.try_into().ok()?);
    let text = match version {
        1 => data.get(24..)?,
        2 => data.get(28..)?,
        _ => return None,
    };
    let units = text
        .chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]));
    let units: Vec<u16> = units.take_while(|u| *u != 0).collect();
    let path = String::from_utf16(&units).ok()?;
    (!path.is_empty()).then(|| path.into())
}

#[cfg(windows)]
pub use shell::put;

#[cfg(windows)]
mod shell {
    use std::cell::{Cell, RefCell};
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::rc::Rc;

    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NO_CONNECTED_ELEMENTS, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
        IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
        SHCreateItemFromParsingName, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows::core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

    use super::{FOLDER, info_of, is_info, origin_in};

    /// Returns where it is now. Nothing is ever deleted for good instead.
    pub fn put(path: &Path) -> io::Result<PathBuf> {
        std::fs::symlink_metadata(path)?;
        let path = plain(&std::path::absolute(path)?);
        // The shell wants a thread that has nothing to do with others.
        let thread = std::thread::spawn(move || put_here(&path));
        thread
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the Recycle Bin doesn’t respond")))
    }

    /// The shell doesn't know paths that begin with `\\?\`.
    fn plain(path: &Path) -> PathBuf {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return path.to_owned();
        };
        let mut start = match prefix.kind() {
            Prefix::VerbatimDisk(letter) => OsString::from(format!("{}:", char::from(letter))),
            Prefix::VerbatimUNC(computer, share) => {
                let mut start = OsString::from("\\\\");
                start.push(computer);
                start.push("\\");
                start.push(share);
                start
            }
            _ => return path.to_owned(),
        };
        start.push(parts.as_path());
        start.into()
    }

    fn put_here(path: &Path) -> io::Result<PathBuf> {
        // SAFETY: It is a new thread, and all that was made in it is gone before it is done with COM.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(described)?;
            let result = ask_shell(path);
            CoUninitialize();
            result
        }
    }

    /// # Safety
    /// COM has to be there in this thread.
    unsafe fn ask_shell(path: &Path) -> io::Result<PathBuf> {
        let seen = Rc::new(Seen::default());
        let start = || -> Result<()> {
            // SAFETY: All of these are only used in this thread, as long as `CoUninitialize` hasn't been called.
            unsafe {
                let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                work.SetOperationFlags(
                    FOF_ALLOWUNDO
                        | FOF_NOCONFIRMATION
                        | FOF_NOERRORUI
                        | FOF_NO_CONNECTED_ELEMENTS
                        | FOF_SILENT
                        | FOFX_EARLYFAILURE
                        | FOFX_RECYCLEONDELETE,
                )?;
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
                let sink: IFileOperationProgressSink = Sink(seen.clone()).into();
                work.DeleteItem(&item, &sink)?;
                work.PerformOperations()?;
                match work.GetAnyOperationsAborted()?.as_bool() {
                    true => Err(E_ABORT.into()),
                    false => Ok(()),
                }
            }
        };
        let result = start();
        if seen.is_refused.get() {
            return Err(io::Error::other(
                "this volume has no Recycle Bin, or the item is too large for it",
            ));
        }
        result.map_err(described)?;
        if let Some(problem) = seen.problem.take() {
            return Err(described(problem));
        }
        // Not every version of Windows says it.
        let to = seen.to.take().filter(|to| info_of(to).is_some());
        let to = to.or_else(|| find(path));
        to.ok_or_else(|| io::Error::other("it can’t be found in the Recycle Bin"))
    }

    /// Errors of files come from the shell with something before their number.
    fn described(error: Error) -> io::Error {
        const FACILITY_WIN32: u32 = 0x8007_0000;
        let code = error.code().0.cast_unsigned();
        match code & 0xFFFF_0000 == FACILITY_WIN32 {
            true => io::Error::from_raw_os_error((code & 0xFFFF).cast_signed()),
            false => io::Error::other(error.message()),
        }
    }

    /// The last thing that was at a path before
    fn find(path: &Path) -> Option<PathBuf> {
        let root = path.ancestors().last()?;
        let folders = std::fs::read_dir(root.join(FOLDER)).ok()?.flatten();
        // One can't look into those of others.
        let files = folders.filter_map(|f| std::fs::read_dir(f.path()).ok());
        let files = files.flatten().flatten().map(|f| f.path());
        let is_it = |file: &PathBuf| {
            let data = std::fs::read(file).unwrap_or_default();
            is_info(file) && origin_in(&data).as_deref() == Some(path)
        };
        let time = |file: &PathBuf| file.metadata().and_then(|m| m.modified()).ok();
        let info = files.filter(is_it).max_by_key(time)?;
        let name = info.file_name()?.to_str()?.strip_prefix("$I")?;
        let file = info.with_file_name(format!("$R{name}"));
        std::fs::symlink_metadata(&file).is_ok().then_some(file)
    }

    /// What the shell has said
    #[derive(Default)]
    struct Seen {
        /// It would have been deleted for good.
        is_refused: Cell<bool>,
        problem: RefCell<Option<Error>>,
        to: RefCell<Option<PathBuf>>,
    }

    #[implement(IFileOperationProgressSink, Agile = false)]
    struct Sink(Rc<Seen>);

    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0.cast_unsigned() != 0 {
                return Ok(());
            }
            self.0.is_refused.set(true);
            Err(E_ABORT.into())
        }

        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            result: HRESULT,
            new: Ref<IShellItem>,
        ) -> Result<()> {
            if let Err(e) = result.ok() {
                self.0.problem.replace(Some(e));
            }
            if let Some(new) = new.as_ref() {
                // SAFETY: The text that it gives is ours, ends with 0, and is freed after it was copied.
                let path = unsafe {
                    new.GetDisplayName(SIGDN_FILESYSPATH).map(|text| {
                        let path = OsString::from_wide(text.as_wide());
                        CoTaskMemFree(Some(text.0.cast_const().cast()));
                        path
                    })
                };
                self.0.to.replace(path.ok().map(PathBuf::from));
            }
            Ok(())
        }

        // The rest is about what we don't do.
        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there() {
        let path = "C:\\a\\ü.txt";
        let units = || path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
        let mut old = 1u64.to_le_bytes().to_vec();
        old.extend([0; 16]);
        let mut new = 2u64.to_le_bytes().to_vec();
        new.extend([0; 16]);
        new.extend(10u32.to_le_bytes());
        for mut data in [old, new] {
            assert_eq!(origin_in(&data), None);
            data.extend(units());
            assert_eq!(origin_in(&data), Some(path.into()));
        }
        assert_eq!(origin_in(&[0; 40]), None);
        assert_eq!(origin_in(b"x"), None);
    }

    #[test]
    fn next_to_it() {
        let bin = Path::new("/$RECYCLE.BIN/S-1-5");
        let info = info_of(&bin.join("$R12.txt")).unwrap();
        assert_eq!(info, bin.join("$I12.txt"));
        assert!(is_info(&info));
        assert_eq!(info_of(&bin.join("12.txt")), None);
        assert_eq!(info_of(Path::new("/a/b/$R12.txt")), None);
    }
}
