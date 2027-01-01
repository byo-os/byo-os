//! What someone opens with an app, or shares with it, and how its pages get that.
//!
//! The pages belong to a website, so they never hear where a file is, and get what is in it only from us.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::props::get;
use byo_kit::{tr, trn};
use byo_kit::{types, uri};
use byo_webview::launch::{FILES, MOST};
use serde_json::{Value, json};

use crate::handlers::ShareTarget;
use crate::store::App;

/// How long an address can be. Servers don't take longer ones either.
const LONGEST: usize = 32 * 1024;

/// What a page gets
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Launch {
    /// The page
    pub url: String,
    /// Where it is sent as a form
    pub post: Option<String>,
    pub fields: Vec<(String, String)>,
    /// With the field that each belongs to
    pub files: Vec<(PathBuf, String)>,
}

/// What was in the files, in memory that `byo-webview` can read
#[derive(Debug, Default)]
pub struct Contents {
    pub memory: Option<File>,
    pub files: Vec<Value>,
}

/// Paths and `file://` addresses, and the first other address
pub fn sort(items: &[String]) -> (Vec<PathBuf>, Option<String>) {
    let (mut paths, mut address) = (Vec::new(), None);
    for item in items {
        if item.starts_with('/') {
            paths.push(PathBuf::from(item));
        } else if item.starts_with("file://") {
            paths.extend(uri::to_paths(item));
        } else if item.contains(':') {
            address.get_or_insert_with(|| item.clone());
        }
    }
    (paths, address)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn kind_of(path: &Path) -> &'static str {
    types::by_name(&name_of(path)).unwrap_or(types::UNKNOWN)
}

/// Files for the page that says it opens such ones. All go to the same.
pub fn files(app: &App, paths: Vec<PathBuf>) -> Option<Launch> {
    let kinds = types::with_parents(kind_of(paths.first()?));
    let fitting = kinds.iter().find_map(|kind| app.handlers.page_for(kind));
    // What is in it may have said what it is, instead of its name.
    let url = fitting.or(app.handlers.files.first().map(|f| &f.url))?;
    Some(Launch {
        url: url.to_string(),
        files: paths.into_iter().map(|p| (p, String::new())).collect(),
        ..Launch::default()
    })
}

/// The page for an address, such as a `mailto:` one
pub fn address(app: &App, address: &str) -> Option<String> {
    let mut protocols = app.handlers.protocols.iter();
    let page = protocols.find_map(|p| p.page(address))?;
    Some(page).filter(|p| p.len() <= LONGEST && app.has(p))
}

/// What is in `!share`
pub fn shared(app: &App, target: &ShareTarget, props: &[Prop]) -> Option<Launch> {
    let text = |name: &str| get(props, name).unwrap_or_default();
    let fields = target.fields(text("title"), text("text"), text("url"));
    let paths = text("paths").lines().filter(|p| p.starts_with('/'));
    let files = paths.filter_map(|path| {
        let path = PathBuf::from(path);
        let field = target.field(kind_of(&path))?.to_owned();
        Some((path, field))
    });
    let files: Vec<_> = files.collect();
    if fields.is_empty() && files.is_empty() {
        return None;
    }
    if target.is_post {
        return Some(Launch {
            url: app.start.to_string(),
            post: Some(target.url.to_string()),
            fields,
            files,
        });
    }
    let url = target.page(&fields);
    (url.len() <= LONGEST).then(|| Launch {
        url,
        ..Launch::default()
    })
}

impl Launch {
    /// A page that only has to be loaded
    pub fn is_plain(&self) -> bool {
        self.post.is_none() && self.files.is_empty()
    }

    /// Whether the app may have the files
    pub fn question(&self, app: &str) -> String {
        match &self.files[..] {
            [(path, _)] => tr!("Open “{file}” in “{app}”?", file = name_of(path), app),
            files => trn!(
                "Open {count} item in “{app}”?",
                "Open {count} items in “{app}”?",
                files.len(),
                app
            ),
        }
    }

    /// That the files can’t be opened
    pub fn failure(&self) -> String {
        match &self.files[..] {
            [(path, _)] => tr!("Can’t open “{file}”", file = name_of(path)),
            files => trn!(
                "Can’t open {count} item",
                "Can’t open {count} items",
                files.len()
            ),
        }
    }

    /// For `?launch` of a `web-view`
    pub fn props(&self, contents: &Contents) -> Vec<Prop> {
        use byo_kit::out::val;
        let about = json!({ "post": self.post, "fields": self.fields, "files": contents.files });
        let mut props = vec![val("url", &*self.url), val("about", about.to_string())];
        let memory = contents.memory.as_ref();
        props.extend(memory.map(|m| val("path", byo::memory::path_of(m))));
        props
    }
}

/// Read the files, which takes a while if they are somewhere else. Says why if one can't be read.
pub fn read(files: &[(PathBuf, String)]) -> Result<Contents, String> {
    if files.is_empty() {
        return Ok(Contents::default());
    }
    if files.len() > FILES {
        return Err(trn!(
            "You can open up to {count} file at once.",
            "You can open up to {count} files at once.",
            FILES
        ));
    }
    let mut memory = byo::memory::anonymous().map_err(|e| e.to_string())?;
    let (mut left, mut about) = (MOST, Vec::new());
    for (path, field) in files {
        let name = name_of(path);
        let data = byo::memory::open(&path.to_string_lossy())
            .and_then(|f| f.metadata())
            .and_then(|info| match info.len() > left {
                true => Ok(None),
                false => byo::memory::read(&path.to_string_lossy(), left).map(Some),
            });
        let data = data.map_err(|e| tr!("“{name}” can’t be read: {error}", name, error = e))?;
        let Some(data) = data else {
            let most = MOST >> 20;
            return Err(tr!("Web apps can open up to {most} MB at once.", most));
        };
        memory.write_all(&data).map_err(|e| e.to_string())?;
        left -= data.len() as u64;
        let kind = match kind_of(path) {
            types::UNKNOWN => types::by_content(&data[..data.len().min(4096)]),
            kind => kind,
        };
        about.push(json!({ "name": name, "type": kind, "size": data.len(), "field": field }));
    }
    Ok(Contents {
        memory: Some(memory),
        files: about,
    })
}

#[cfg(test)]
mod tests {
    use byo_kit::out::val;

    use super::*;
    use crate::store::tests::{Folder, found};

    fn app() -> App {
        App::new(&found().manifest, "Notes")
    }

    #[test]
    fn what_someone_opens() {
        let items = ["file:///a%20b.txt", "/c", "web+note:1", "web+note:2", "x"];
        let items = items.map(str::to_owned);
        let (paths, address) = sort(&items);
        assert_eq!(paths, [Path::new("/a b.txt"), Path::new("/c")]);
        assert_eq!(address.as_deref(), Some("web+note:1"));
        let app = app();
        let launch = files(&app, paths).unwrap();
        assert_eq!(launch.url, "https://www.a.org/notes/open");
        assert_eq!(launch.question("App"), "Open 2 items in “App”?");
        assert!(!launch.is_plain() && files(&app, Vec::new()).is_none());
        assert_eq!(
            super::address(&app, "web+note:1").as_deref(),
            Some("https://www.a.org/notes/?n=web%2Bnote%3A1")
        );
        assert_eq!(super::address(&app, "mailto:a@b.org"), None);
        assert_eq!(
            super::address(&app, &format!("web+note:{}", "x".repeat(LONGEST))),
            None
        );
    }

    #[test]
    fn what_someone_shares() {
        let app = app();
        let target = app.handlers.share.clone().unwrap();
        let props = [val("text", "Hi"), val("paths", "/a.png\n/b.zip\nc.png")];
        let launch = shared(&app, &target, &props).unwrap();
        assert_eq!(launch.url, "https://www.a.org/notes/");
        assert_eq!(
            launch.post.as_deref(),
            Some("https://www.a.org/notes/share")
        );
        assert_eq!(launch.fields, [("t".to_owned(), "Hi".to_owned())]);
        // Only what it takes
        assert_eq!(launch.files, [(PathBuf::from("/a.png"), "f".to_owned())]);
        assert_eq!(shared(&app, &target, &[]), None);
        let get = ShareTarget {
            is_post: false,
            ..target
        };
        let launch = shared(&app, &get, &props[..1]).unwrap();
        assert!(launch.is_plain());
        assert_eq!(launch.url, "https://www.a.org/notes/share?t=Hi");
    }

    #[test]
    fn files_are_read_into_memory() {
        let folder = Folder::new("read");
        let (one, two) = (folder.0.join("a.txt"), folder.0.join("b.txt"));
        std::fs::write(&one, "ab").unwrap();
        std::fs::write(&two, "c").unwrap();
        let all = [(one, String::new()), (two, "f".to_owned())];
        let contents = read(&all).unwrap();
        assert_eq!(contents.files[0]["name"], "a.txt");
        assert_eq!(contents.files[1]["size"], 1);
        assert_eq!(contents.files[1]["field"], "f");
        let path = byo::memory::path_of(contents.memory.as_ref().unwrap());
        assert_eq!(byo::memory::read(&path, 100).unwrap(), b"abc");
        // The website doesn't hear where they are.
        let launch = Launch {
            url: "https://a.org/".into(),
            ..Launch::default()
        };
        let props = launch.props(&contents);
        let folder = folder.0.to_string_lossy().into_owned();
        assert!(!get(&props, "about").unwrap().contains(&folder));
        assert!(read(&[("/nowhere/x".into(), String::new())]).is_err());
        assert!(read(&[("/".into(), String::new())]).is_err());
        assert!(read(&[]).unwrap().memory.is_none());
    }
}
