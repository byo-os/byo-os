//! Dialogs in which people choose files: `org.freedesktop.impl.portal.FileChooser`.
//!
//! Each one is a `file-dialog`, so apps for other desktops get the same as those for this one.

use std::collections::HashMap;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use byo::Prop;
use byo_kit::out::{SharedOut, clean, flag, val};
use byo_kit::types;
use tokio::sync::oneshot;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant, interface};

use crate::prop;
use crate::windows::Windows;

/// A name, and patterns (0) or MIME types (1)
type Filter = (String, Vec<(u32, String)>);
type Options = HashMap<String, OwnedVariant>;

/// How a dialog ended: 0 if something was chosen, 1 if not, and 2 if it couldn't be shown.
type Response = (u32, Options);

type Waiting = HashMap<String, oneshot::Sender<Option<Vec<Prop>>>>;

#[derive(Clone)]
pub struct Files {
    out: SharedOut,
    windows: Windows,
    waiting: Arc<Mutex<(u64, Waiting)>>,
}

/// What the app can use to close a dialog by itself.
struct Request {
    files: Files,
    id: String,
}

#[interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    fn close(&self) {
        self.files.end(&self.id, None);
    }
}

fn get<T: TryFrom<Variant<'static>>>(options: &Options, name: &str) -> Option<T> {
    let value: &Variant<'static> = options.get(name)?;
    T::try_from(value.try_clone().ok()?).ok()
}

/// Paths are bytes that end with a zero.
fn path(options: &Options, name: &str) -> Option<PathBuf> {
    let mut bytes: Vec<u8> = get(options, name)?;
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    path.is_absolute().then_some(path)
}

/// `*.[pP][nN][gG]` is how others say that it doesn't matter how letters are written.
fn simple_glob(glob: &str) -> String {
    let mut result = String::new();
    let mut rest = glob;
    while let Some((before, after)) = rest.split_once('[') {
        result += before;
        let Some((inside, after)) = after.split_once(']') else {
            result.push('[');
            rest = after;
            continue;
        };
        let small = inside.to_lowercase();
        let mut chars = small.chars();
        let first = chars.next();
        match first.filter(|f| chars.all(|c| c == *f)) {
            Some(c) => result.push(c),
            // Close enough
            None => result.push('?'),
        }
        rest = after;
    }
    result + rest
}

/// What a dialog understands of filters, and the names that they have there.
fn filters_prop(filters: &[Filter]) -> Option<(Prop, Vec<String>)> {
    let mut names: Vec<String> = Vec::new();
    let mut parts = Vec::new();
    for (name, rules) in filters {
        let patterns = rules.iter().flat_map(|(kind, rule)| match kind {
            0 => vec![simple_glob(rule)],
            _ => types::patterns_of(rule),
        });
        // Those with a space can't be written.
        let patterns = patterns.filter(|p| !p.contains([' ', ',', ';']));
        let patterns: Vec<_> = patterns.collect();
        let mut shown = clean(name, 60)
            .replace([':', ';', '\n'], " ")
            .trim()
            .to_owned();
        while names.contains(&shown) {
            shown.push('\u{a0}');
        }
        parts.push(format!("{shown}:{}", patterns.join(" ")));
        names.push(shown);
    }
    (!parts.is_empty()).then(|| (val("filters", parts.join(";")), names))
}

fn uri_of(path: &Path) -> String {
    let mut uri = "file://".to_owned();
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => uri.push(char::from(*byte)),
            b if b"-_.~/".contains(b) => uri.push(char::from(*byte)),
            b => uri += &format!("%{b:02X}"),
        }
    }
    uri
}

impl Files {
    pub fn new(out: SharedOut, windows: Windows) -> Self {
        let waiting = Arc::default();
        Self {
            out,
            windows,
            waiting,
        }
    }

    /// An event for a dialog
    pub fn event(&self, kind: &str, id: &str, props: Vec<Prop>) {
        match kind {
            "select" => self.end(id, Some(props)),
            "close" => self.end(id, None),
            _ => {}
        }
    }

    fn end(&self, id: &str, chosen: Option<Vec<Prop>>) {
        let mut waiting = self.waiting.lock().expect("nobody panics with it");
        if let Some(sender) = waiting.1.remove(id) {
            self.out.batch(|em| em.destroy("file-dialog", id));
            // The app may be gone.
            let _ = sender.send(chosen);
        }
    }

    async fn ask(
        &self,
        connection: &Connection,
        handle: OwnedObjectPath,
        mut props: Vec<Prop>,
        options: &Options,
    ) -> Option<Vec<Prop>> {
        if let Some(label) = get::<String>(options, "accept_label") {
            // The underscore is for a key.
            props.push(val("accept", clean(&label.replace('_', ""), 40)));
        }
        if let Some(folder) = path(options, "current_folder")
            .as_deref()
            .and_then(Path::to_str)
        {
            props.push(val("folder", folder));
        }
        let (sender, answer) = oneshot::channel();
        let id = {
            let mut waiting = self.waiting.lock().expect("nobody panics with it");
            waiting.0 += 1;
            let id = format!("f{}", waiting.0);
            waiting.1.insert(id.clone(), sender);
            id
        };
        let request = Request {
            files: self.clone(),
            id: id.clone(),
        };
        let server = connection.object_server();
        if let Err(e) = server.at(&handle, request).await {
            tracing::debug!("this dialog can't be closed by the app: {e}");
        }
        self.out.batch(|em| em.upsert("file-dialog", &id, &props));
        let chosen = answer.await.ok().flatten();
        let _ = server.remove::<Request, _>(&handle).await;
        chosen
    }

    async fn choose(
        &self,
        connection: &Connection,
        handle: OwnedObjectPath,
        parent: &str,
        mut props: Vec<Prop>,
        options: &Options,
    ) -> Response {
        // It is a sheet of that window, which can't be used until it is closed.
        if get(options, "modal") != Some(false)
            && let Some(window) = self.windows.find(parent).await
        {
            props.push(val("parent", window));
        }
        let filters: Vec<Filter> = get(options, "filters").unwrap_or_default();
        let current: Option<Filter> = get(options, "current_filter");
        let shown = filters_prop(&filters);
        if let Some((prop, names)) = &shown {
            props.push(prop.clone());
            if let Some(at) = filters.iter().position(|f| Some(f) == current.as_ref()) {
                props.push(val("filter", &*names[at]));
            }
        }
        let Some(chosen) = self.ask(connection, handle, props, options).await else {
            return (1, Options::new());
        };
        let paths = prop(&chosen, "paths").unwrap_or_default();
        let mut uris: Vec<String> = paths.lines().map(|p| uri_of(Path::new(p))).collect();
        // Several files in one folder
        let files: Vec<Vec<u8>> = get(options, "files").unwrap_or_default();
        if !files.is_empty() {
            let folder = Path::new(paths);
            let names = files.iter().map(|f| f.strip_suffix(&[0]).unwrap_or(f));
            let names = names.filter_map(|n| Path::new(std::ffi::OsStr::from_bytes(n)).file_name());
            uris = names
                .map(|n| uri_of(&free_path(folder, Path::new(n))))
                .collect();
        }
        let mut results: Vec<(&str, Variant)> = vec![("uris", uris.into())];
        let at = prop(&chosen, "filter").zip(shown);
        let at = at.and_then(|(name, (_, names))| names.iter().position(|n| n == name));
        if let Some(filter) = at.map(|i| filters[i].clone()) {
            results.push(("current_filter", filter.into()));
        }
        results.push(("writable", true.into()));
        let owned = results
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_owned(), v.try_into_owned().ok()?)));
        (0, owned.collect())
    }
}

/// Nobody was asked whether to replace these.
fn free_path(folder: &Path, name: &Path) -> PathBuf {
    let path = folder.join(name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let end = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    let others = (2..).map(|i| {
        let end = end.as_deref().unwrap_or_default();
        folder.join(format!("{stem} ({i}){end}"))
    });
    let mut all = std::iter::once(path).chain(others);
    // A link that leads nowhere is something, too.
    let free = all.find(|p| std::fs::symlink_metadata(p).is_err());
    free.expect("there are many numbers")
}

fn titled(mode: &'static str, title: &str) -> Vec<Prop> {
    let mut props = vec![val("mode", mode)];
    if !title.is_empty() {
        props.push(val("title", clean(title, 200)));
    }
    props
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Files {
    async fn open_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent: &str,
        title: &str,
        options: Options,
        #[zbus(connection)] connection: &Connection,
    ) -> Response {
        let is_folder = get(&options, "directory") == Some(true);
        let mut props = titled(if is_folder { "folder" } else { "open" }, title);
        if get(&options, "multiple") == Some(true) {
            props.push(flag("multiple"));
        }
        self.choose(connection, handle, parent, props, &options)
            .await
    }

    async fn save_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent: &str,
        title: &str,
        mut options: Options,
        #[zbus(connection)] connection: &Connection,
    ) -> Response {
        let mut props = titled("save", title);
        // One that exists says both where and what.
        let file = path(&options, "current_file");
        if let Some(folder) = file.as_ref().and_then(|f| f.parent()) {
            let folder = folder.as_os_str().as_bytes().to_vec();
            if let Ok(folder) = Variant::from(folder).try_into_owned() {
                options.insert("current_folder".into(), folder);
            }
        }
        let name = file.as_ref().and_then(|f| f.file_name());
        let name = name.map(|n| n.to_string_lossy().into_owned());
        if let Some(name) = name.or_else(|| get(&options, "current_name")) {
            props.push(val("name", clean(&name, 255)));
        }
        self.choose(connection, handle, parent, props, &options)
            .await
    }

    async fn save_files(
        &self,
        handle: OwnedObjectPath,
        _app_id: &str,
        parent: &str,
        title: &str,
        options: Options,
        #[zbus(connection)] connection: &Connection,
    ) -> Response {
        let props = titled("folder", title);
        self.choose(connection, handle, parent, props, &options)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert_eq!(simple_glob("*.[pP][nN][gG]"), "*.png");
        assert_eq!(simple_glob("a[bc]d[e"), "a?d[e");
    }

    #[test]
    fn filters_for_dialogs() {
        let filters = [
            (
                "Pictures: all".into(),
                vec![(0, "*.png".into()), (0, "a b".into())],
            ),
            ("All".into(), vec![(0, "*".into())]),
            ("All".into(), vec![]),
        ];
        let (prop, names) = filters_prop(&filters).unwrap();
        assert_eq!(prop, val("filters", "Pictures  all:*.png;All:*;All\u{a0}:"));
        assert_eq!(names.len(), 3);
        assert_eq!(filters_prop(&[]), None);
    }

    #[test]
    fn names_that_are_free() {
        let folder = std::env::temp_dir().join(format!("byo-free-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let name = Path::new("a.txt");
        assert_eq!(free_path(&folder, name), folder.join("a.txt"));
        std::fs::write(folder.join("a.txt"), "").unwrap();
        assert_eq!(free_path(&folder, name), folder.join("a (2).txt"));
        assert_eq!(uri_of(Path::new("/a b")), "file:///a%20b");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
