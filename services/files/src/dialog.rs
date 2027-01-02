//! `file-dialog`: a window in which someone chooses files for an app.

use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::{tr, trn};

use crate::folder::Folders;
use crate::page::Page;
use crate::place;
use crate::view::{Settings, Told, View, join_paths, patterns};
use byo_kit::page::flag_if;
use byo_kit::props::{get, has};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Open,
    Save,
    Folder,
}

/// What the row at the bottom asks.
#[derive(Debug, Clone, PartialEq)]
enum Question {
    Replace(String),
    NewFolder,
    /// Something didn't work.
    Error(String),
}

/// How a dialog ends.
#[derive(Debug, PartialEq)]
pub enum End {
    Chosen(Vec<Prop>),
    Closed,
}

pub struct Dialog {
    prefix: String,
    pub view: View,
    mode: Mode,
    title: String,
    /// What the button says that ends it.
    accept: String,
    parent: Option<String>,
    /// Its parent can be used while it is open.
    is_modeless: bool,
    size: (f64, f64),
    has_corners: bool,
    /// The names and patterns to choose from, and which one it is.
    filters: Vec<(String, Vec<String>)>,
    filter: usize,
    name: String,
    folder_name: String,
    question: Option<Question>,
    /// What the platform is told for a dialog of its own, unless it is drawn here
    native: Option<Vec<Prop>>,
}

impl Dialog {
    pub fn new(prefix: String, client: &str, props: &[Prop]) -> Self {
        let mode = match get(props, "mode") {
            Some("save") => Mode::Save,
            Some("folder") => Mode::Folder,
            _ => Mode::Open,
        };
        let filters: Vec<_> = get(props, "filters")
            .unwrap_or_default()
            .split(';')
            .filter_map(|f| f.split_once(':'))
            .map(|(name, all)| (name.trim().to_owned(), patterns(all)))
            .collect();
        let chosen = get(props, "filter").and_then(|f| filters.iter().position(|(n, _)| n == f));
        let filter = chosen.unwrap_or(0);
        // It can also be the file that was opened before.
        let folder = get(props, "folder").map(PathBuf::from);
        let folder = folder.filter(|f| !place::is_local(f) || f.is_dir());
        let settings = Settings {
            // Whoever begins at a place of a source knows what those are.
            only_local: folder.as_deref().is_none_or(place::is_local),
            within: get(props, "within").map(PathBuf::from),
            path: folder,
            is_browser: true,
            is_multiple: has(props, "multiple") && mode != Mode::Save,
            adds_taps: has(props, "multiple") && mode == Mode::Open,
            only_folders: mode == Mode::Folder,
            filter: filters.get(filter).map_or(Vec::new(), |f| f.1.clone()),
            class: "flex-1 min-h-0 w-full".into(),
            others: match mode {
                Mode::Save => Vec::new(),
                _ => vec![flag("autofocus")],
            },
            ..Default::default()
        };
        let (title, accept) = match mode {
            Mode::Open => (tr!("Open"), tr!("Open")),
            Mode::Save => (tr!("Save"), tr!("Save")),
            Mode::Folder => (tr!("Choose a Folder"), tr!("Choose")),
        };
        let parent = get(props, "parent").map(|p| match p.contains(':') {
            true => p.to_owned(),
            false => format!("{client}:{p}"),
        });
        let mut view = View::new(prefix.clone(), settings);
        view.place(props);
        Self {
            prefix,
            mode,
            title: get(props, "title").unwrap_or(title).to_owned(),
            accept: get(props, "accept").unwrap_or(accept).to_owned(),
            parent,
            is_modeless: has(props, "modeless"),
            // On a phone, it is asked to be as high as there is space.
            size: (820.0, if view.is_phone() { 1000.0 } else { 520.0 }),
            view,
            has_corners: true,
            filters,
            filter,
            name: byo_kit::files::allowed(get(props, "name").unwrap_or_default()),
            folder_name: String::new(),
            question: None,
            native: None,
        }
    }

    /// Have the platform show one of its own. It only knows folders of this computer.
    pub fn use_platform(&mut self, props: &[Prop]) {
        let folder = get(props, "folder").map(PathBuf::from);
        if has(props, "within") || folder.as_deref().is_some_and(|f| !place::is_local(f)) {
            return;
        }
        let mode = match self.mode {
            Mode::Open => "open",
            Mode::Save => "save",
            Mode::Folder => "folder",
        };
        let mut all = vec![
            val("kind", "files"),
            val("mode", mode),
            val("title", &*self.title),
            val("accept", &*self.accept),
        ];
        let filters = ["filters", "filter"].map(|name| Some((name, get(props, name)?)));
        all.extend(filters.into_iter().flatten().map(|(n, v)| val(n, v)));
        let folder = folder.filter(|f| f.is_dir());
        all.extend(folder.map(|f| val("folder", f.to_string_lossy())));
        if self.mode == Mode::Save {
            all.push(val("name", &*self.name));
            // Not all platforms ask that themselves in the same way.
            let name = "{name}";
            all.push(val(
                "replace-text",
                tr!("“{name}” already exists. Replace it?", name),
            ));
            all.push(val("replace", tr!("Replace")));
            all.push(val("cancel", tr!("Cancel")));
        } else {
            flag_if(&mut all, "multiple", has(props, "multiple"));
            flag_if(&mut all, "photos", has(props, "photos"));
        }
        all.extend(self.parent.as_deref().map(|p| val("parent", p)));
        flag_if(&mut all, "modeless", self.is_modeless);
        self.native = Some(all);
    }

    /// What was chosen in that of the platform
    fn chosen_there(&mut self, props: &[Prop]) -> End {
        let paths = get(props, "paths").unwrap_or_default().lines();
        let paths: Vec<PathBuf> = paths.map(PathBuf::from).collect();
        if paths.is_empty() || !paths.iter().all(|p| p.is_absolute()) {
            return End::Closed;
        }
        let filter = get(props, "filter");
        let filter = filter.and_then(|f| self.filters.iter().position(|(name, _)| name == f));
        self.filter = filter.unwrap_or(self.filter);
        self.chosen(&paths)
    }

    fn id(&self, part: &str) -> String {
        format!("{}-{part}", self.prefix)
    }

    pub fn draw(&mut self, folders: &mut Folders, page: &mut Page) {
        if let Some(props) = &self.native {
            return page.put("native-dialog", &self.id("window"), props);
        }
        let mut props = vec![
            val("title", &*self.title),
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("min-width", "380"),
            val("min-height", "320"),
        ];
        if let Some(parent) = &self.parent {
            props.push(val("parent", &**parent));
            if !self.is_modeless {
                props.extend([flag("modal"), flag("sheet")]);
            }
        }
        page.put("app-window", &self.id("window"), &props);
        page.commands.extend(b" {");
        self.draw_outer(page);
        page.commands.extend(b" {");
        // The row at the end is above what covers the bottom, not the files.
        let files = [
            val("class", "w-full flex-1 min-h-0 flex-col"),
            val("safe-area", "inherit inherit 0 inherit"),
        ];
        page.put("view", &self.id("files"), &files);
        page.commands.extend(b" {");
        self.view.draw(folders, page);
        page.commands.extend(b"\n}");
        self.draw_foot(page);
        page.commands.extend(b"\n}\n}");
    }

    fn focus(&mut self, seat: &str, page: &mut Page) {
        match (&self.question, self.mode) {
            (Some(Question::NewFolder), _) => page.focus(&self.id("foot-folder-name"), seat),
            (_, Mode::Save) => page.focus(&self.id("foot-name"), seat),
            _ => self.view.focus(seat, page),
        }
    }

    fn draw_outer(&self, page: &mut Page) {
        let corners = if self.has_corners {
            "rounded-concentric"
        } else {
            ""
        };
        let class =
            format!("w-full h-full flex-col skin-window-content dir-auto overflow-clip {corners}");
        let props = [val("class", class), val("events", "keydown")];
        page.put("view", &self.id("outer"), &props);
    }

    fn draw_foot(&self, page: &mut Page) {
        let id = |part: &str| self.id(&format!("foot-{part}"));
        let class = "@container w-full flex-col shrink-0 border-t border-line-faint p-3 pb-safe-offset-3 gap-2";
        page.view(&id("all"), class, |page| {
            if let Some(question) = &self.question {
                self.draw_question(question, page);
            }
            // With little space, the buttons have a row of their own.
            let class = "w-full flex-row items-center gap-2 @max-md:flex-wrap @max-md:justify-end";
            page.view(&id("row"), class, |page| {
                if self.mode == Mode::Save {
                    page.text(&id("label"), tr!("Name"), "text-sm text-fg-muted");
                    page.view(&id("name-box"), "flex-1 @max-md:min-w-[70%]", |page| {
                        let field = [
                            val("value", &*self.name),
                            val("spelling", "off"),
                            val("events", "input"),
                            flag("autofocus"),
                        ];
                        page.put("text-field", &id("name"), &field);
                    });
                } else {
                    let count = self.view.selected().len();
                    let text = match (count, self.view.single()) {
                        (0, _) => String::new(),
                        (_, Some(one)) => byo_kit::page::shorten(&one.name, 40),
                        // Translators: Files and folders
                        (n, _) => trn!("{count} selected", "{count} selected", n),
                    };
                    let class = match count {
                        0 => "flex-1 min-w-0 overflow-clip @max-md:hidden",
                        _ => "flex-1 min-w-0 overflow-clip @max-md:min-w-full",
                    };
                    page.view(&id("space"), class, |page| {
                        let class = "text-sm text-fg-muted whitespace-nowrap";
                        page.text(&id("count"), &text, class);
                    });
                }
                if self.filters.len() > 1 {
                    let names = self.filters.iter().enumerate();
                    let options = names.map(|(i, (name, _))| format!("{i}={name}\n"));
                    let props = [
                        val("options", options.collect::<String>()),
                        val("value", self.filter.to_string()),
                        val("class", "@max-md:w-full"),
                    ];
                    page.put("select", &self.id("foot-filter"), &props);
                }
                if self.mode != Mode::Open && place::is_local(self.view.here()) {
                    self.button(page, "folder", tr!("New Folder"), "ghost", true);
                }
                self.button(page, "cancel", tr!("Cancel"), "default", true);
                self.button(page, "accept", &self.accept, "primary", self.is_ready());
            });
        });
    }

    fn button(&self, page: &mut Page, name: &str, label: &str, variant: &str, is_on: bool) {
        let mut props = vec![val("label", label), val("variant", variant)];
        flag_if(&mut props, "disabled", !is_on);
        page.put("button", &self.id(&format!("foot-{name}")), &props);
    }

    fn draw_question(&self, question: &Question, page: &mut Page) {
        let id = |part: &str| self.id(&format!("foot-{part}"));
        let class = "flex-row items-center gap-2 p-2 rounded-lg bg-raised border border-line";
        page.view(&id("ask"), class, |page| {
            let class = "text-sm text-fg";
            let space = "flex-1 min-w-0 overflow-clip";
            match question {
                Question::Replace(name) => {
                    let text = tr!("“{name}” already exists. Replace it?", name);
                    page.view(&id("ask-space"), space, |page| {
                        page.text(&id("ask-text"), &text, class);
                    });
                    self.button(page, "yes", tr!("Replace"), "danger", true);
                    self.button(page, "no", tr!("Cancel"), "default", true);
                }
                Question::NewFolder => {
                    page.view(&id("ask-box"), "flex-1", |page| {
                        let field = [
                            val("value", &*self.folder_name),
                            val("spelling", "off"),
                            val("placeholder", tr!("Folder name")),
                            val("events", "input"),
                            flag("autofocus"),
                        ];
                        page.put("text-field", &id("folder-name"), &field);
                    });
                    self.button(page, "no", tr!("Cancel"), "default", true);
                    self.button(page, "yes", tr!("Create"), "primary", true);
                }
                Question::Error(text) => {
                    page.view(&id("ask-space"), space, |page| {
                        page.text(&id("ask-text"), text, class);
                    });
                    self.button(page, "no", "OK", "default", true);
                }
            }
        });
    }

    fn redraw_foot(&self, page: &mut Page) {
        if self.question.is_none() {
            page.remove("view", &self.id("foot-ask"));
        }
        page.patch_with("view", &self.id("outer"), |page| self.draw_foot(page));
    }

    fn ask(&mut self, question: Option<Question>, page: &mut Page) {
        // Another one looks different.
        if self.question.is_some() {
            page.remove("view", &self.id("foot-ask"));
        }
        self.question = question;
        self.redraw_foot(page);
    }

    fn is_ready(&self) -> bool {
        match self.mode {
            Mode::Open => !self.view.selected().is_empty(),
            Mode::Save => !self.name.trim().is_empty(),
            Mode::Folder => true,
        }
    }

    /// What the view says has happened.
    pub fn told(&mut self, told: Vec<Told>, page: &mut Page) -> Option<End> {
        // Someone who can choose several files with taps isn't done with the first one.
        let has_more = self.view.is_phone() && self.view.settings.adds_taps;
        for one in told {
            match one {
                Told::Open(_) if has_more => {}
                Told::Open(path) if self.mode == Mode::Open => return Some(self.chosen(&[path])),
                Told::Run(_) | Told::Act(..) | Told::Options | Told::Measure(..) => {}
                Told::Tab(_) | Told::Settle | Told::Own(..) => {}
                Told::Selected | Told::Open(_) | Told::Moved => {
                    if self.mode == Mode::Save
                        && let Some(file) = self.view.single().filter(|e| !e.is_folder)
                    {
                        self.name.clone_from(&file.name);
                    }
                    match self.question {
                        // It was about another file.
                        Some(Question::Replace(_)) => self.ask(None, page),
                        _ => self.redraw_foot(page),
                    }
                }
            }
        }
        None
    }

    fn chosen(&self, paths: &[PathBuf]) -> End {
        let mut props = vec![val("paths", join_paths(paths))];
        if let Some((name, _)) = self.filters.get(self.filter) {
            props.push(val("filter", &**name));
        }
        End::Chosen(props)
    }

    /// The button that ends it, or Enter.
    fn accept(
        &mut self,
        seat: &str,
        is_sure: bool,
        folders: &mut Folders,
        page: &mut Page,
    ) -> Option<End> {
        if !self.is_ready() {
            return None;
        }
        let here = self.view.here().to_owned();
        match self.mode {
            Mode::Open => {
                // One can't open a folder as a file, but go there.
                if let Some(folder) = self.view.single().filter(|e| e.is_folder) {
                    let path = folder.path.clone();
                    let told = self.view.change(seat, folders, page, |v| v.navigate(path));
                    return self.told(told, page);
                }
                let files = self.view.selected().to_vec();
                Some(self.chosen(&files))
            }
            Mode::Folder => match self.view.selected() {
                [] => Some(self.chosen(&[here])),
                all => Some(self.chosen(all)),
            },
            Mode::Save => {
                let name = self.name.trim().to_owned();
                if let Some(problem) = byo_kit::files::problem_with(&name) {
                    self.ask(Some(Question::Error(problem.to_owned())), page);
                    return None;
                }
                let path = here.join(&name);
                // What is at a place of a source can only be known if it is shown.
                let known = self.view.entry_of(&path);
                let is_there = path.exists() || known.is_some();
                if path.is_dir() || known.is_some_and(|e| e.is_folder) {
                    let told = self.view.change(seat, folders, page, |v| v.navigate(path));
                    return self.told(told, page);
                }
                if is_there && !is_sure {
                    self.ask(Some(Question::Replace(name)), page);
                    return None;
                }
                Some(self.chosen(&[path]))
            }
        }
    }

    fn make_folder(&mut self, seat: &str, folders: &mut Folders, page: &mut Page) {
        let name = self.folder_name.trim().to_owned();
        if name.is_empty() {
            return self.ask(None, page);
        }
        match new_folder(self.view.here(), &name) {
            Ok(path) => {
                folders.changed(&path);
                self.ask(None, page);
                let told = self.view.change(seat, folders, page, |v| v.navigate(path));
                self.told(told, page);
            }
            Err(e) => self.ask(Some(Question::Error(e)), page),
        }
    }

    /// An event for one of its objects. Returns whether it was handled.
    pub fn event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        folders: &mut Folders,
        page: &mut Page,
    ) -> (bool, Option<End>) {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let end = match (part, kind) {
            ("window", "close") => Some(End::Closed),
            ("window", "select") => Some(self.chosen_there(props)),
            ("window", "configure") => {
                // The dialog itself isn't in anything, but its window is somewhere.
                if self.view.place(props) {
                    self.view.fit(page);
                }
                self.configure(props, page);
                None
            }
            ("window", "activate") => {
                self.focus(&seat, page);
                None
            }
            ("window", _) => None,
            ("outer", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" if self.question.is_some() => {
                    self.ask(None, page);
                    None
                }
                "Escape" => Some(End::Closed),
                "Enter" if self.question == Some(Question::NewFolder) => {
                    self.make_folder(&seat, folders, page);
                    None
                }
                "Enter" => {
                    let is_sure = matches!(self.question, Some(Question::Replace(_)));
                    self.accept(&seat, is_sure, folders, page)
                }
                _ => return (false, None),
            },
            ("foot-name", "input") => {
                let was = self.is_ready();
                self.name = get(props, "value").unwrap_or_default().to_owned();
                match self.question.is_some() {
                    true => self.ask(None, page),
                    false if was != self.is_ready() => self.redraw_foot(page),
                    false => {}
                }
                None
            }
            ("foot-folder-name", "input") => {
                self.folder_name = get(props, "value").unwrap_or_default().to_owned();
                None
            }
            ("foot-cancel", "press") => Some(End::Closed),
            ("foot-accept", "press") => self.accept(&seat, false, folders, page),
            ("foot-folder", "press") => {
                self.folder_name.clear();
                self.ask(Some(Question::NewFolder), page);
                self.focus(&seat, page);
                None
            }
            ("foot-filter", "change") => {
                let to = get(props, "value").and_then(|v| v.parse().ok());
                self.filter = to.unwrap_or(0).min(self.filters.len() - 1);
                let filter = self.filters[self.filter].1.clone();
                self.view.set_filter(filter, folders, page);
                self.redraw_foot(page);
                None
            }
            ("foot-no", "press") => {
                self.ask(None, page);
                None
            }
            ("foot-yes", "press") => match self.question {
                Some(Question::Replace(_)) => self.accept(&seat, true, folders, page),
                Some(Question::NewFolder) => {
                    self.make_folder(&seat, folders, page);
                    None
                }
                _ => None,
            },
            _ => {
                let mut told = Vec::new();
                let view = &mut self.view;
                let handled = view.event(kind, part, props, folders, page, &mut told);
                return (handled, self.told(told, page));
            }
        };
        (true, end)
    }

    fn configure(&mut self, props: &[Prop], page: &mut Page) {
        let number = |name| get(props, name)?.parse::<f64>().ok();
        let corners = number("radius") != Some(0.0);
        let size = (
            number("width").unwrap_or(self.size.0),
            number("height").unwrap_or(self.size.1),
        );
        if corners != self.has_corners {
            self.has_corners = corners;
            self.draw_outer_again(page);
        }
        if size != self.size {
            self.size = size;
            let size = [
                val("width", size.0.to_string()),
                val("height", size.1.to_string()),
            ];
            page.patch("app-window", &self.id("window"), &size);
        }
    }

    fn draw_outer_again(&self, page: &mut Page) {
        page.patch("app-window", &self.id("window"), &[]);
        page.commands.extend(b" {");
        self.draw_outer(page);
        page.commands.extend(b"\n}");
    }
}

/// Returns what to tell people if it doesn't work.
pub fn new_folder(inside: &Path, name: &str) -> Result<PathBuf, String> {
    if name.contains('/') || matches!(name, "" | "." | "..") {
        return Err(tr!("This name can’t be used for a folder").into());
    }
    if let Some(problem) = byo_kit::files::reserved(name) {
        return Err(problem.into());
    }
    let path = inside.join(name);
    match std::fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(tr!("“{name}” already exists", name))
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(tr!("You don’t have permission to create folders here").into())
        }
        Err(e) => Err(tr!("Can’t create the folder: {error}", error = e)),
    }
}
