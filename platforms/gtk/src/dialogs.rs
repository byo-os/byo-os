//! Questions and dialogs for choosing files, for those in “Dialogs” of `platforms/WIDGETS.md`.
//!
//! A question is an `AdwAlertDialog`, and files are chosen in a `GtkFileDialog`. Neither has a loop of its own: GTK calls us once someone
//! has answered.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use byo_compositor::engine::{Dialog, Input, MenuItem, NodeId};
use byo_host_gtk::filters::{self, Filter};
use byo_host_gtk::props::Props;
use gtk::{gio, glib};

use crate::inbox;
use crate::pickers::{self, Picker};
use crate::window::Window;

/// What GTK calls it if someone closes a question without a button for that
const CLOSE: &str = "close";

/// What nothing in a question is called
const NOTHING: &str = "nothing";

/// All that the engine has, also those that people have answered already
#[derive(Default)]
pub struct Dialogs(HashMap<NodeId, Shown>);

struct Shown {
    /// The window that it is in front of
    window: Option<NodeId>,
    what: What,
}

enum What {
    Alert(Alert),
    Files(Rc<Files>),
    Picker(Rc<Picker>),
}

impl Dialogs {
    /// `window` is the one that can't be used until someone has answered.
    pub fn show(&mut self, dialog: &Dialog, window: Option<&Window>) {
        if let Some(known) = self.0.get_mut(&dialog.id)
            && known.set(dialog)
        {
            return;
        }
        if let Some(old) = self.0.remove(&dialog.id) {
            old.end();
        }
        let what = match dialog.kind.as_str() {
            "files" => {
                if let Some(window) = window {
                    window.let_go();
                }
                What::Files(Files::open(dialog, window))
            }
            kind if pickers::is_picker(kind) => {
                if let Some(window) = window {
                    window.let_go();
                }
                What::Picker(Picker::open(dialog, window))
            }
            _ => {
                if let Some(window) = window {
                    window.go_behind();
                }
                What::Alert(Alert::open(dialog, window))
            }
        };
        let window = window.map(|w| w.content.id());
        self.0.insert(dialog.id, Shown { window, what });
    }

    pub fn remove(&mut self, gone: &[NodeId]) {
        for id in gone {
            if let Some(shown) = self.0.remove(id) {
                shown.end();
            }
        }
    }

    /// A window is about to close, and so does all that is in front of it.
    pub fn leave(&mut self, window: NodeId) {
        for (_, shown) in self.0.extract_if(|_, s| s.window == Some(window)) {
            shown.end();
        }
    }
}

impl Shown {
    /// Whether it is still open, and shows this now. Otherwise, it has to be opened again.
    fn set(&mut self, dialog: &Dialog) -> bool {
        match &mut self.what {
            What::Alert(alert) if !alert.inside.is_over.get() => {
                alert.set(dialog);
                true
            }
            What::Files(files) => !files.is_over.get() && files.props == dialog.props,
            What::Picker(picker) => picker.shows(dialog),
            What::Alert(_) => false,
        }
    }

    /// The engine doesn't have it any more.
    fn end(self) {
        match self.what {
            What::Alert(alert) => {
                if !alert.inside.is_over.replace(true) {
                    close(&alert.dialog);
                }
            }
            What::Files(files) => files.end(),
            What::Picker(picker) => picker.end(),
        }
    }
}

pub fn tell(node: NodeId, event: &str, props: Vec<(String, String)>) {
    inbox::push(Input::Widget {
        node,
        event: event.to_owned(),
        props,
    });
}

/// Without an answer. Adwaita ignores that while a dialog is only about to come, so it is told until the dialog goes.
fn close(dialog: &adw::AlertDialog) {
    fn is_there(dialog: &adw::AlertDialog) -> bool {
        let window = dialog.root().and_downcast::<adw::Window>();
        window.is_some_and(|window| {
            let all = window.dialogs();
            let mut all = all.iter::<adw::Dialog>().flatten();
            all.any(|d| d == *dialog)
        })
    }
    dialog.force_close();
    if is_there(dialog) {
        dialog.add_tick_callback(|dialog, _| {
            dialog.force_close();
            match is_there(dialog) {
                true => glib::ControlFlow::Continue,
                false => glib::ControlFlow::Break,
            }
        });
    }
}

// -- Questions ----------------------------------------------------------------

struct Alert {
    dialog: adw::AlertDialog,
    props: BTreeMap<String, String>,
    items: Vec<MenuItem>,
    inside: Rc<Inside>,
}

/// What the answer depends on
#[derive(Default)]
struct Inside {
    field: RefCell<Option<gtk::Editable>>,
    check: RefCell<Option<gtk::CheckButton>>,
    /// The button that only works with something in the field
    needy: RefCell<Option<String>>,
    /// Someone has answered, or nobody wants to know any more.
    is_over: Cell<bool>,
}

impl Inside {
    fn text(&self) -> Option<String> {
        self.field.borrow().as_ref().map(|f| f.text().into())
    }

    fn update(&self, dialog: &adw::AlertDialog) {
        if let Some(button) = self.needy.borrow().as_deref() {
            let has_text = self.text().is_none_or(|t| !t.trim().is_empty());
            dialog.set_response_enabled(button, has_text);
        }
    }

    fn answer(&self) -> Vec<(String, String)> {
        let mut props = Vec::new();
        props.extend(self.text().map(|text| ("text".to_owned(), text)));
        let check = self.check.borrow();
        if check.as_ref().is_some_and(|c| c.is_active()) {
            props.push(("checked".to_owned(), "true".to_owned()));
        }
        props
    }
}

/// There is one, also if nothing is in it.
fn has_field(props: Props) -> bool {
    props.get("field").is_some()
}

fn has(item: &MenuItem, flag: &str) -> bool {
    Props(&item.props).has(flag)
}

/// The way out comes first, and what people want most last. With little space, they are below each other, from the last one to the first.
fn place(item: &MenuItem) -> u8 {
    match item {
        _ if has(item, "cancel") => 0,
        _ if has(item, "default") => 2,
        _ => 1,
    }
}

fn look(item: &MenuItem) -> adw::ResponseAppearance {
    match item {
        _ if has(item, "danger") => adw::ResponseAppearance::Destructive,
        _ if has(item, "default") && !has(item, "cancel") => adw::ResponseAppearance::Suggested,
        _ => adw::ResponseAppearance::Default,
    }
}

/// GTK would take a single line for the mark of a letter to press.
fn plain(label: &str) -> String {
    label.replace('_', "__")
}

impl Alert {
    fn open(wanted: &Dialog, window: Option<&Window>) -> Self {
        let dialog = adw::AlertDialog::new(None, None);
        let inside = Rc::new(Inside::default());
        let id = wanted.id;
        dialog.connect_response(None, {
            let inside = inside.clone();
            move |_, button| {
                if inside.is_over.replace(true) {
                    return;
                }
                match button.parse() {
                    Ok(item) => tell(item, "press", inside.answer()),
                    Err(_) => tell(id, "close", Vec::new()),
                }
            }
        });
        let mut new = Self {
            dialog,
            props: BTreeMap::new(),
            items: Vec::new(),
            inside,
        };
        new.set(wanted);
        new.dialog.present(window.map(|w| &w.window));
        new
    }

    fn set(&mut self, wanted: &Dialog) {
        let props = Props(&wanted.props);
        self.dialog.set_heading(Some(props.text("title")));
        self.dialog.set_body(props.text("text"));
        self.fill(props);
        let has_new_buttons = self.items != wanted.items;
        if has_new_buttons {
            self.set_buttons(&wanted.items);
        }
        let main = wanted.items.iter().find(|i| has(i, "default"));
        let needy = main.filter(|_| props.has("required"));
        let old = self.inside.needy.replace(needy.map(|i| i.id.to_string()));
        if let Some(old) = old.filter(|o| self.dialog.has_response(o)) {
            self.dialog.set_response_enabled(&old, true);
        }
        self.inside.update(&self.dialog);
        if has_new_buttons {
            self.focus_main(has_field(props));
        }
        self.props.clone_from(&wanted.props);
        self.items.clone_from(&wanted.items);
    }

    fn set_buttons(&self, items: &[MenuItem]) {
        let dialog = &self.dialog;
        if !self.items.is_empty() {
            // One can't be taken out while it is the default, and libadwaita crashes if it is told that there is none.
            dialog.set_default_response(Some(NOTHING));
        }
        for old in &self.items {
            dialog.remove_response(&old.id.to_string());
        }
        let mut all: Vec<_> = items.iter().collect();
        all.sort_by_key(|i| place(i));
        for item in all {
            let name = item.id.to_string();
            dialog.add_response(&name, &plain(Props(&item.props).text("label")));
            dialog.set_response_appearance(&name, look(item));
            if has(item, "default") {
                dialog.set_default_response(Some(&name));
            }
        }
        let way_out = items.iter().find(|i| has(i, "cancel"));
        let way_out = way_out.map_or(CLOSE.to_owned(), |i| i.id.to_string());
        dialog.set_close_response(&way_out);
    }

    /// What someone types goes into the field, if there is one. Otherwise, a checkbox would have the focus, and take Enter for itself.
    fn focus_main(&self, has_field: bool) {
        let field = self.inside.field.borrow();
        let field = field.as_ref().filter(|_| has_field);
        let field = field.map(|f| f.clone().upcast::<gtk::Widget>());
        let Some(main) = field.or_else(|| self.dialog.default_widget()) else {
            return;
        };
        match self.dialog.is_mapped() {
            true => {
                main.grab_focus();
            }
            false => AdwDialogExt::set_focus(&self.dialog, Some(&main)),
        }
    }

    /// The field and the checkbox
    fn fill(&self, props: Props) {
        let old = Props(&self.props);
        let inside = &self.inside;
        let shape = |props: Props| {
            let is_password = props.text("purpose") == "password";
            (
                has_field(props),
                is_password,
                props.text("check").to_owned(),
            )
        };
        // What someone has typed stays, unless the app says something else.
        let is_same_text = old.get("field") == props.get("field");
        let text = inside.text().filter(|_| is_same_text);
        let text = text.unwrap_or_else(|| props.text("field").to_owned());
        let was_checked = inside.check.borrow().as_ref().map(|c| c.is_active());
        let is_same_check = old.has("checked") == props.has("checked");
        let is_checked = was_checked.filter(|_| is_same_check);
        let is_checked = is_checked.unwrap_or(props.has("checked"));
        if shape(old) != shape(props) {
            self.make_inside(props);
        }
        if let Some(field) = inside.field.borrow().as_ref() {
            // Otherwise, the caret would go to the start.
            if field.text().as_str() != text {
                field.set_text(&text);
            }
            field.set_property("placeholder-text", props.get("placeholder"));
            let name = props.get("placeholder").unwrap_or(props.text("title"));
            let field: &gtk::Widget = field.upcast_ref();
            field.update_property(&[gtk::accessible::Property::Label(name)]);
        }
        if let Some(check) = inside.check.borrow().as_ref() {
            check.set_active(is_checked);
        }
    }

    fn make_inside(&self, props: Props) {
        let inside = &self.inside;
        let all = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let field = has_field(props).then(|| {
            let field: gtk::Editable = match props.text("purpose") {
                "password" => gtk::PasswordEntry::builder()
                    .show_peek_icon(true)
                    .activates_default(true)
                    .build()
                    .upcast(),
                _ => gtk::Entry::builder()
                    .activates_default(true)
                    .build()
                    .upcast(),
            };
            let (dialog, weak) = (self.dialog.downgrade(), Rc::downgrade(inside));
            field.connect_changed(move |_| {
                if let (Some(dialog), Some(inside)) = (dialog.upgrade(), weak.upgrade()) {
                    inside.update(&dialog);
                }
            });
            all.append(&field);
            field
        });
        let label = props.get("check").filter(|l| !l.is_empty());
        let check = label.map(|text| {
            let label = gtk::Label::builder().label(text).wrap(true).xalign(0.0);
            let check = gtk::CheckButton::builder()
                .child(&label.build())
                .halign(gtk::Align::Center)
                .build();
            check.update_property(&[gtk::accessible::Property::Label(text)]);
            all.append(&check);
            check
        });
        let is_empty = field.is_none() && check.is_none();
        inside.field.replace(field);
        inside.check.replace(check);
        self.dialog
            .set_extra_child(Some(&all).filter(|_| !is_empty));
    }
}

// -- Files --------------------------------------------------------------------

/// A dialog for choosing files. It is that of the desktop, if that has one.
struct Files {
    id: NodeId,
    props: BTreeMap<String, String>,
    filters: Vec<Filter>,
    /// The one that is chosen
    filter: Cell<usize>,
    parent: Option<glib::WeakRef<adw::Window>>,
    /// Closes it.
    cancel: RefCell<gio::Cancellable>,
    /// Whether to replace a file, if that is asked at the moment
    question: RefCell<Option<adw::AlertDialog>>,
    is_over: Cell<bool>,
}

impl Files {
    fn open(wanted: &Dialog, window: Option<&Window>) -> Rc<Self> {
        let props = Props(&wanted.props);
        let filters = filters::parse(props.text("filters"));
        let filter = filters.iter().position(|f| f.name == props.text("filter"));
        let new = Rc::new(Self {
            id: wanted.id,
            props: wanted.props.clone(),
            filter: Cell::new(filter.unwrap_or(0)),
            filters,
            parent: window.map(|w| w.window.downgrade()),
            cancel: RefCell::default(),
            question: RefCell::default(),
            is_over: Cell::default(),
        });
        new.show(props.get("folder").map(Path::new), props.text("name"));
        new
    }

    fn parent(&self) -> Option<adw::Window> {
        self.parent.as_ref().and_then(glib::WeakRef::upgrade)
    }

    fn show(self: &Rc<Self>, folder: Option<&Path>, name: &str) {
        let props = Props(&self.props);
        let mode = props.text("mode");
        let dialog = gtk::FileDialog::new();
        dialog.set_modal(!props.has("modeless"));
        if let Some(title) = props.get("title") {
            dialog.set_title(title);
        }
        dialog.set_accept_label(props.get("accept").map(plain).as_deref());
        dialog.set_initial_folder(folder.map(gio::File::for_path).as_ref());
        if mode == "save" && !name.is_empty() {
            dialog.set_initial_name(Some(name));
        }
        let filters: Vec<_> = self.filters.iter().map(filter_of).collect();
        if mode != "folder" && !filters.is_empty() {
            let all = gio::ListStore::new::<gtk::FileFilter>();
            all.extend_from_slice(&filters);
            dialog.set_filters(Some(&all));
            dialog.set_default_filter(filters.get(self.filter.get()));
        }
        let cancel = gio::Cancellable::new();
        self.cancel.replace(cancel.clone());
        let before = gtk::Window::list_toplevels();
        let (parent, cancel) = (self.parent(), Some(&cancel));
        let (parent, own) = (parent.as_ref(), self.clone());
        let one = move |file: Result<gio::File, glib::Error>| own.answered(file.map(|f| vec![f]));
        let own = self.clone();
        let several = move |files: Result<gio::ListModel, glib::Error>| {
            own.answered(files.map(|all| all.iter().flatten().collect()));
        };
        match (mode, props.has("multiple")) {
            ("save", _) => dialog.save(parent, cancel, one),
            ("folder", false) => dialog.select_folder(parent, cancel, one),
            ("folder", true) => dialog.select_multiple_folders(parent, cancel, several),
            (_, false) => dialog.open(parent, cancel, one),
            (_, true) => dialog.open_multiple(parent, cancel, several),
        }
        self.watch_filter(&before, filters);
    }

    /// A `GtkFileDialog` doesn't say which filter someone has chosen. But it always makes a dialog of GTK, also if that of the desktop is
    /// shown instead, and that one knows. It is the one that wasn't there `before`.
    #[allow(deprecated)]
    fn watch_filter(self: &Rc<Self>, before: &[gtk::Widget], filters: Vec<gtk::FileFilter>) {
        let all = gtk::Window::list_toplevels().into_iter();
        let mut new = all.filter(|w| !before.contains(w));
        let Some(dialog) = new.find_map(|w| w.downcast::<gtk::FileChooserDialog>().ok()) else {
            return;
        };
        let own = Rc::downgrade(self);
        dialog.connect_filter_notify(move |dialog| {
            let chosen = dialog.filter();
            let chosen = chosen.and_then(|c| filters.iter().position(|f| *f == c));
            if let (Some(own), Some(chosen)) = (own.upgrade(), chosen) {
                own.filter.set(chosen);
            }
        });
    }

    fn answered(self: &Rc<Self>, files: Result<Vec<gio::File>, glib::Error>) {
        if self.is_over.get() {
            return;
        }
        let files = files.unwrap_or_else(|e| {
            if !e.matches(gtk::DialogError::Dismissed) {
                eprintln!("byo-host-gtk: can't choose files: {e}");
            }
            Vec::new()
        });
        let path = |file: &gio::File| file.path()?.into_os_string().into_string().ok();
        let paths: Vec<String> = files.iter().filter_map(path).collect();
        if Props(&self.props).text("mode") == "save"
            && let Some(path) = paths.first().map(Path::new)
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(filter) = self.filters.get(self.filter.get())
            && let Some(name) = filter.complete(name)
        {
            // GTK has only asked about the name without the ending.
            let path = path.with_file_name(name);
            return match path.exists() {
                true => self.ask(&path),
                false => self.finish(&[path.to_string_lossy().into_owned()]),
            };
        }
        self.finish(&paths);
    }

    fn finish(&self, paths: &[String]) {
        if self.is_over.replace(true) {
            return;
        }
        if paths.is_empty() {
            return tell(self.id, "close", Vec::new());
        }
        let mut props = vec![("paths".to_owned(), paths.join("\n"))];
        let filter = self.filters.get(self.filter.get());
        props.extend(filter.map(|f| ("filter".to_owned(), f.name.clone())));
        tell(self.id, "select", props);
    }

    /// Whether to replace what is there. If not, someone can choose another name.
    fn ask(self: &Rc<Self>, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let props = Props(&self.props);
        let text = props.text("replace-text").replace("{name}", &name);
        let question = adw::AlertDialog::new(Some(&text), None);
        question.add_responses(&[
            ("cancel", &plain(props.text("cancel"))),
            ("replace", &plain(props.text("replace"))),
        ]);
        question.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
        question.set_default_response(Some("cancel"));
        question.set_close_response("cancel");
        let (own, path, name) = (self.clone(), path.to_owned(), name.into_owned());
        question.connect_response(None, move |_, button| {
            own.question.take();
            if own.is_over.get() {
                return;
            }
            match button {
                "replace" => own.finish(&[path.to_string_lossy().into_owned()]),
                _ => own.show(path.parent(), &name),
            }
        });
        self.question.replace(Some(question.clone()));
        question.present(self.parent().as_ref());
    }

    /// The engine doesn't have it any more.
    fn end(&self) {
        if self.is_over.replace(true) {
            return;
        }
        let cancel = self.cancel.borrow().clone();
        cancel.cancel();
        if let Some(question) = self.question.take() {
            close(&question);
        }
    }
}

fn filter_of(filter: &Filter) -> gtk::FileFilter {
    let new = gtk::FileFilter::new();
    new.set_name(Some(&filter.name));
    for pattern in &filter.patterns {
        match filters::ending(pattern) {
            // Also if it is written in capitals
            Some(ending) => new.add_suffix(ending),
            None => new.add_pattern(pattern),
        }
    }
    new
}
