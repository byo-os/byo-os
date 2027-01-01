//! Dialogs for choosing files and folders: `IFileDialog`

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{E_FAIL, ERROR_CANCELLED, HWND, LPARAM, S_FALSE, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, Interface, PCWSTR, Ref, Result, implement};

use super::{Answer, Asked, Link, Shown, attach, label, look_again};
use crate::theme::wide;
use crate::widgets::Props;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Open,
    Save,
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Files {
    mode: Mode,
    title: String,
    /// What the button says
    accept: String,
    name: String,
    folder: Option<String>,
    is_multiple: bool,
    pub is_modeless: bool,
    filters: Vec<Filter>,
    filter: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct Filter {
    name: String,
    /// Such as `*.md`
    patterns: Vec<String>,
}

impl Filter {
    /// All of them, as `services/files` reads them
    fn all(text: &str) -> Vec<Self> {
        let all = text.split(';').filter_map(|one| one.split_once(':'));
        all.map(|(name, patterns)| {
            let patterns = patterns.split([' ', ',']).filter(|p| !p.is_empty());
            Self {
                name: name.trim().to_owned(),
                patterns: patterns.map(str::to_owned).collect(),
            }
        })
        .collect()
    }

    /// How Windows wants the patterns
    fn for_windows(&self) -> String {
        let all = self.patterns.iter().map(|pattern| match pattern.as_str() {
            "*" => "*.*",
            other => other,
        });
        let all = all.collect::<Vec<_>>().join(";");
        if all.is_empty() {
            "*.*".to_owned()
        } else {
            all
        }
    }

    /// The endings that it allows, each with its dot. None if there are others, too.
    fn endings(&self) -> Option<Vec<&str>> {
        let all = self.patterns.iter().map(|pattern| {
            let ending = pattern.strip_prefix('*')?;
            let is_plain = ending.starts_with('.') && !ending.contains(['*', '?']);
            (is_plain && ending.len() > 1).then_some(ending)
        });
        let all: Vec<&str> = all.collect::<Option<_>>()?;
        (!all.is_empty()).then_some(all)
    }

    /// What has to come after a name that has none of the endings
    fn missing(&self, name: &str) -> Option<&str> {
        let endings = self.endings()?;
        let name = name.to_lowercase();
        let has_one = endings.iter().any(|e| name.ends_with(&e.to_lowercase()));
        if has_one { None } else { Some(endings[0]) }
    }

    /// The ending that Windows adds by itself, without its dot
    fn usual(&self) -> &str {
        let endings = self.endings().unwrap_or_default();
        endings.first().map_or("", |ending| &ending[1..])
    }
}

/// The functions of Windows for paths only know its own separator.
fn for_windows(path: &str) -> String {
    let path = path.replace('/', r"\");
    let plain = path.strip_prefix(r"\\?\").filter(|rest| {
        // That of a server is another one.
        rest.as_bytes().get(1) == Some(&b':')
    });
    plain.map(str::to_owned).unwrap_or(path)
}

impl Files {
    pub fn of(props: Props) -> Self {
        let text = |name: &str| props.get(name).unwrap_or_default().to_owned();
        let filters = Filter::all(props.get("filters").unwrap_or_default());
        let chosen = props.get("filter");
        let filter = filters.iter().position(|f| Some(f.name.as_str()) == chosen);
        Self {
            mode: match props.get("mode") {
                Some("save") => Mode::Save,
                Some("folder") => Mode::Folder,
                _ => Mode::Open,
            },
            title: text("title"),
            accept: text("accept"),
            name: text("name"),
            folder: props.get("folder").map(for_windows),
            is_multiple: props.has("multiple"),
            is_modeless: props.has("modeless"),
            filter: filter.unwrap_or(0),
            filters,
        }
    }

    fn options(&self) -> FILEOPENDIALOGOPTIONS {
        // Apps need a path, and nothing else may depend on where someone looks for files.
        let mut options = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
        options |= match self.mode {
            Mode::Open => FOS_FILEMUSTEXIST,
            Mode::Save => FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN,
            Mode::Folder => FOS_PICKFOLDERS,
        };
        if self.is_multiple && self.mode != Mode::Save {
            options |= FOS_ALLOWMULTISELECT;
        }
        options
    }
}

/// Show one, and wait for the answer.
pub(super) fn show(files: &Files, owner: Option<HWND>, link: &Arc<Link>) -> Answer {
    match choose(files, owner, link) {
        Ok(answer) => answer,
        Err(e) => {
            if e.code() != ERROR_CANCELLED.to_hresult() {
                eprintln!("Windows can’t show a dialog for files: {e}");
            }
            Answer::Close
        }
    }
}

fn choose(files: &Files, owner: Option<HWND>, link: &Arc<Link>) -> Result<Answer> {
    let class = match files.mode {
        Mode::Save => &FileSaveDialog,
        _ => &FileOpenDialog,
    };
    // SAFETY: only calls, and all texts live until the end.
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | files.options())?;
        let texts = [&files.title, &files.accept, &files.name];
        let [title, accept, name] = texts.map(|text| (!text.is_empty()).then_some(text));
        if let Some(title) = title {
            dialog.SetTitle(PCWSTR(wide(title).as_ptr()))?;
        }
        if let Some(accept) = accept {
            dialog.SetOkButtonLabel(PCWSTR(wide(&label(accept)).as_ptr()))?;
        }
        if let Some(name) = name {
            dialog.SetFileName(PCWSTR(wide(name).as_ptr()))?;
        }
        // One that isn't there any more is no reason for having no dialog.
        if let Some(folder) = &files.folder
            && let Ok(folder) = item_at(folder)
        {
            let _ = dialog.SetFolder(&folder);
        }
        if files.mode != Mode::Folder && !files.filters.is_empty() {
            let all = files.filters.iter();
            let texts: Vec<[Vec<u16>; 2]> = all
                .map(|filter| [wide(&filter.name), wide(&filter.for_windows())])
                .collect();
            let all = texts.iter().map(|[name, patterns]| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(patterns.as_ptr()),
            });
            dialog.SetFileTypes(&all.collect::<Vec<_>>())?;
            // They are counted from 1.
            dialog.SetFileTypeIndex(files.filter as u32 + 1)?;
            files.say_ending(&dialog, files.filters.get(files.filter));
        }
        let watch = Watch {
            files: files.clone(),
            link: link.clone(),
            // While a dialog is open, Windows keeps its owner from being used. So one that isn't modal gets its owner later.
            owner: owner.filter(|_| files.is_modeless).map(|o| o.0 as isize),
            is_attached: AtomicBool::new(false),
            better: Arc::default(),
            tried: Mutex::default(),
        };
        let events: IFileDialogEvents = watch.into();
        let cookie = dialog.Advise(&events)?;
        let done = dialog.Show(owner.filter(|_| !files.is_modeless));
        let _ = dialog.Unadvise(cookie);
        done?;
        let paths = match files.mode {
            Mode::Save => vec![path_of(&dialog.GetResult()?)?],
            _ => {
                let all = dialog.cast::<IFileOpenDialog>()?.GetResults()?;
                let count = all.GetCount()?;
                let paths = (0..count).map(|at| path_of(&all.GetItemAt(at)?));
                paths.collect::<Result<Vec<_>>>()?
            }
        };
        if paths.is_empty() {
            return Ok(Answer::Close);
        }
        let filter = files.filter_of(&dialog).map(|filter| filter.name.clone());
        Ok(Answer::Chosen { paths, filter })
    }
}

fn item_at(path: &str) -> Result<IShellItem> {
    let path = wide(path);
    // SAFETY: the text lives as long as the call.
    unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }
}

fn path_of(item: &IShellItem) -> Result<String> {
    // SAFETY: the text is ours, and given back.
    unsafe {
        let text = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = text.to_string();
        CoTaskMemFree(Some(text.as_ptr().cast_const().cast()));
        // Another name instead could be that of another file.
        path.map_err(|e| Error::new(E_FAIL, e.to_string()))
    }
}

impl Files {
    /// The filter that someone has chosen
    fn filter_of(&self, dialog: &IFileDialog) -> Option<&Filter> {
        if self.mode == Mode::Folder {
            return None;
        }
        // SAFETY: only a call
        let number = unsafe { dialog.GetFileTypeIndex() }.ok()?;
        self.filters.get((number as usize).checked_sub(1)?)
    }

    /// Say which ending a name without one gets.
    fn say_ending(&self, dialog: &IFileDialog, filter: Option<&Filter>) {
        if let Some(filter) = filter.filter(|_| self.mode == Mode::Save) {
            let ending = wide(filter.usual());
            // SAFETY: the text lives as long as the call. Without it, `better_name` still does the same.
            let _ = unsafe { dialog.SetDefaultExtension(PCWSTR(ending.as_ptr())) };
        }
    }

    /// Another name for what someone wants to save, if that has none of the endings. Windows leaves those that it knows from
    /// other kinds of files.
    fn better_name(&self, dialog: &IFileDialog) -> Option<String> {
        let filter = self.filter_of(dialog).filter(|_| self.mode == Mode::Save)?;
        // SAFETY: only calls
        let (path, folder) = unsafe {
            let path = path_of(&dialog.GetResult().ok()?).ok()?;
            let folder = dialog.GetFolder().and_then(|folder| path_of(&folder));
            (PathBuf::from(path), folder.ok())
        };
        let name = path.file_name()?.to_str()?;
        let name = format!("{name}{}", filter.missing(name)?);
        // Someone may have typed a path to somewhere else.
        let is_here = path.parent() == folder.as_deref().map(Path::new);
        match is_here {
            true => Some(name),
            false => Some(path.with_file_name(name).to_str()?.to_owned()),
        }
    }
}

/// Hears what someone does in the dialog.
#[implement(IFileDialogEvents, Agile = false)]
struct Watch {
    files: Files,
    link: Arc<Link>,
    /// The window that the dialog has to belong to, as a number, which can be in any thread
    owner: Option<isize>,
    is_attached: AtomicBool,
    /// The name that the dialog has to go on with
    better: Arc<Mutex<Option<String>>>,
    /// The last one of those
    tried: Mutex<Option<String>>,
}

impl Watch {
    /// The dialog has its window now.
    fn opened(&self, dialog: Ref<IFileDialog>) {
        if self.is_attached.load(Ordering::Relaxed) {
            return;
        }
        let Some(dialog) = dialog.as_ref() else {
            return;
        };
        // SAFETY: only calls
        unsafe {
            let window = dialog.cast::<IOleWindow>().and_then(|w| w.GetWindow());
            let Some(window) = window.ok().filter(|window| !window.is_invalid()) else {
                return;
            };
            self.is_attached.store(true, Ordering::Relaxed);
            if let Some(owner) = self.owner {
                SetWindowLongPtrW(window, GWLP_HWNDPARENT, owner);
            }
            let page = Page {
                dialog: dialog.clone(),
                window,
                better: self.better.clone(),
            };
            attach(&self.link, window, Rc::new(page));
        }
    }
}

impl IFileDialogEvents_Impl for Watch_Impl {
    /// Someone has chosen something. An error keeps the dialog open.
    fn OnFileOk(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        let better = self.files.better_name(dialog.ok()?);
        // Whatever goes wrong, nobody is asked for the same one again.
        if better.is_none() || *self.tried.lock().unwrap() == better {
            return Ok(());
        }
        self.tried.lock().unwrap().clone_from(&better);
        *self.better.lock().unwrap() = better;
        // With the other name, Windows asks again if there is such a file.
        match look_again() {
            true => Err(Error::from_hresult(S_FALSE)),
            false => Ok(()),
        }
    }

    fn OnFolderChanging(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    /// Also when it opens
    fn OnFolderChange(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        self.opened(dialog);
        Ok(())
    }

    fn OnSelectionChange(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        self.opened(dialog);
        Ok(())
    }

    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }

    fn OnTypeChange(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        let dialog = dialog.ok()?;
        self.files.say_ending(dialog, self.files.filter_of(dialog));
        Ok(())
    }

    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}

struct Page {
    dialog: IFileDialog,
    window: HWND,
    better: Arc<Mutex<Option<String>>>,
}

impl Shown for Page {
    /// It is opened again instead.
    fn change(&self, _: Asked) {}

    fn close(&self) {
        // SAFETY: only calls, and this is the thread of the dialog.
        unsafe {
            // A question of its own, such as whether to replace a file, has to go first.
            if let Ok(above) = GetWindow(self.window, GW_ENABLEDPOPUP)
                && above != self.window
            {
                let _ = PostMessageW(Some(above), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = self.dialog.Close(ERROR_CANCELLED.to_hresult());
        }
    }

    fn looks_again(&self) {
        let Some(name) = self.better.lock().unwrap().take() else {
            return;
        };
        let name = wide(&name);
        // SAFETY: the text lives as long as the call.
        unsafe {
            if self.dialog.SetFileName(PCWSTR(name.as_ptr())).is_ok() {
                // As if someone had pressed the button again
                let button = WPARAM(IDOK.0 as usize);
                let _ = PostMessageW(Some(self.window), WM_COMMAND, button, LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn filters() {
        let all = Filter::all("Notes:*.md *.txt; All files :*;nothing");
        let names: Vec<_> = all.iter().map(|filter| filter.name.as_str()).collect();
        assert_eq!(names, ["Notes", "All files"]);
        let patterns: Vec<_> = all.iter().map(Filter::for_windows).collect();
        assert_eq!(patterns, ["*.md;*.txt", "*.*"]);
        assert_eq!(all[0].usual(), "md");
        assert_eq!(all[1].usual(), "");
    }

    #[test]
    fn endings() {
        let filter = |patterns: &str| Filter::all(&format!("A:{patterns}")).remove(0);
        let notes = filter("*.md *.txt");
        assert_eq!(notes.missing("a"), Some(".md"));
        assert_eq!(notes.missing("a.TXT"), None);
        assert_eq!(notes.missing("a.png"), Some(".md"));
        assert_eq!(filter("*.tar.gz").missing("a.gz"), Some(".tar.gz"));
        for other in ["*", "*.*", "*.md *", "README*"] {
            assert_eq!(filter(other).missing("a"), None, "{other}");
        }
    }

    #[test]
    fn paths() {
        assert_eq!(for_windows("C:/Users/Ana"), r"C:\Users\Ana");
        assert_eq!(for_windows(r"\\?\C:\Users"), r"C:\Users");
        assert_eq!(for_windows(r"\\server\a"), r"\\server\a");
        assert_eq!(for_windows(r"\\?\UNC\server\a"), r"\\?\UNC\server\a");
    }

    #[test]
    fn what_is_asked() {
        let props = [
            ("mode", "save"),
            ("multiple", ""),
            ("filters", "A:*.a;B:*.b"),
            ("filter", "B"),
        ];
        let props = props.map(|(k, v)| (k.to_owned(), v.to_owned()));
        let files = Files::of(Props(&BTreeMap::from(props)));
        assert_eq!((files.mode, files.filter), (Mode::Save, 1));
        let options = files.options();
        assert!(options.contains(FOS_OVERWRITEPROMPT));
        assert!(!options.contains(FOS_ALLOWMULTISELECT));
    }
}
