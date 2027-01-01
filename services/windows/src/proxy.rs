//! What stands for a file next to a title: its icon, which can be dragged to wherever a file is of use,
//! and a menu of the folders that it is in. In a title bar, that is for the `path` of the window. Apps with
//! the title in their toolbar have a `document-title` there.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::out::{flag as set, val};
use byo_kit::page::{Page, shorten};
use byo_kit::uri;
use byo_kit::{tr, trc};

use crate::manager::seat_prop;
use crate::window::{Point, Window};
use crate::{CLICK, Daemon, flag, point, prop};

/// How far one has to move it until it is dragged
const FAR: f64 = 4.0;

/// How long it has to be pressed before that. Otherwise, the window is moved.
pub const HOLD: Duration = Duration::from_millis(250);

const TYPES: &str = "text/uri-list,x-special/gnome-copied-files,text/plain";

/// The start of the IDs of the items in the menu of folders, and the menu itself
const MENU: &str = "path-menu";

/// The app for folders
const FILES: &str = ":byo-explorer";

/// How large the icon in a `document-title` is
const ICON: &str = "18";

/// An icon that is pressed
struct Held {
    path: String,
    from: Point,
    since: Instant,
}

/// A `document-title`
struct Title {
    id: String,
    path: String,
    /// The window whose toolbar it is in, if the app says that, and what its title bar has instead, if there is one
    window: Option<String>,
    document: Document,
    class: String,
    /// The title bar is shown, so this isn't.
    is_above: bool,
}

/// What a title bar says about the file that a window is about, besides the title of the window
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub path: String,
    pub title: String,
    pub note: String,
}

fn title_class(own: &str, is_above: bool) -> String {
    let class = format!("min-w-0 max-w-full flex-row items-center gap-1.5 {own}");
    match is_above {
        true => format!("{} hidden", class.trim_end()),
        false => class.trim_end().to_owned(),
    }
}

#[derive(Default)]
pub struct Proxies {
    /// By seat
    held: HashMap<String, Held>,
    /// The files that are dragged, by the ID of the `drag`
    dragged: HashMap<String, String>,
    next: u64,
    /// By the start of the IDs of their parts
    titles: HashMap<String, Title>,
    /// What the items of the menu that is open stand for
    menu: Vec<String>,
    /// The files of titles that were pressed with ⌘, by seat
    asked: HashMap<String, (String, Point)>,
    requests: u64,
}

impl Proxies {
    /// The path that a part of a `document-title` is about
    fn of_title(&self, part: &str) -> Option<&Title> {
        self.titles.get(part.split_once('-')?.0)
    }
}

/// What a file or folder is in. Places such as `archive:/home/ana/a.zip/docs` have folders, too.
fn above(path: &str) -> Option<String> {
    let own = match path.split_once(':') {
        Some((_, own)) if !path.starts_with('/') => own,
        _ => path,
    };
    let scheme = &path[..path.len() - own.len()];
    if !scheme.is_empty() && !own.starts_with("//") && Path::new(own).is_file() {
        // This is all that is in it.
        return above(own);
    }
    match own.rsplit_once('/')? {
        ("", "") => None,
        ("", _) if scheme.is_empty() => Some("/".to_owned()),
        ("" | "/", _) => None,
        (folder, _) => Some(format!("{scheme}{folder}")),
    }
}

/// A file with all folders that it is in, the closest first
fn with_folders(path: &str) -> Vec<String> {
    let path = match path.trim_end_matches('/') {
        "" => "/",
        path => path,
    };
    std::iter::successors(Some(path.to_owned()), |p| above(p))
        .take(40)
        .collect()
}

fn name_of(path: &str) -> &str {
    match path.rsplit('/').next() {
        Some("") | None => tr!("Computer"),
        Some(name) => name,
    }
}

impl Daemon {
    /// Something is done with the icon or the title of a file. `place` is the start of the IDs of its parts.
    /// Returns whether it was handled. If not, it is for the title bar or toolbar that this is in.
    pub fn proxy_event(
        &mut self,
        kind: &EventKind,
        (place, part): (&str, &str),
        path: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let (at, seat) = (point(props), prop(props, "seat").unwrap_or_default());
        let is_icon = part == "proxy";
        match (kind, prop(props, "button")) {
            (EventKind::PointerDown, Some("2")) if !path.is_empty() => {
                self.open_path_menu(path, seat, at)?;
                Ok(true)
            }
            (EventKind::PointerDown, Some("0")) if is_icon => {
                let held = Held {
                    path: path.to_owned(),
                    from: at,
                    since: Instant::now(),
                };
                self.proxies.held.insert(seat.to_owned(), held);
                // The pointer may leave the icon before it has moved far enough.
                let part = format!("{place}-{part}");
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("capture", &part, &[] as &[Prop]))?;
                // Whoever moves it at once wants to move the window.
                Ok(false)
            }
            (EventKind::PointerUp, _) => {
                self.proxies.held.remove(seat);
                Ok(false)
            }
            (EventKind::PointerMove, _) if is_icon => {
                let Some(held) = self.proxies.held.get(seat) else {
                    return Ok(false);
                };
                let is_far = (at.x - held.from.x).hypot(at.y - held.from.y) >= FAR;
                let is_down = prop(props, "buttons") == Some("1");
                if is_down && !is_far {
                    return Ok(false);
                }
                let is_long = held.since.elapsed() >= HOLD;
                let held = self.proxies.held.remove(seat);
                let Some(held) = held.filter(|_| is_down && is_long) else {
                    return Ok(false);
                };
                // The window stays where it is.
                if let Some(drag) = self.drags.remove(seat) {
                    self.let_go(&drag.window);
                    if self.windows.contains_key(&drag.window) {
                        self.write_position(&drag.window)?;
                    }
                }
                self.drag_file(&held.path, seat)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Events of what isn't a part of the frame of a window. `None` if it is for something else.
    pub fn title_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        if let Some(item) = id.strip_prefix(MENU) {
            match (kind.as_str(), item.strip_prefix('-')) {
                ("close", None) => {
                    Emitter::new(&mut self.out).frame(|em| em.destroy("popup", MENU))?;
                }
                ("activate", Some(item)) => {
                    let item = item
                        .parse()
                        .ok()
                        .and_then(|i: usize| self.proxies.menu.get(i));
                    if let Some(path) = item.cloned() {
                        self.show_in_files(&path, &byo_kit::opening::asked_by(props))?;
                    }
                }
                _ => return Ok(Some(false)),
            }
            return Ok(Some(true));
        }
        let Some(title) = self.proxies.of_title(id) else {
            return Ok(None);
        };
        let path = title.path.clone();
        let place = id.split_once('-').unwrap_or((id, ""));
        self.proxy_event(kind, place, &path, props).map(Some)
    }

    /// Something was pressed with ⌘. If it is a title, that opens the menu once it is let go, unless the
    /// window was moved meanwhile.
    pub fn press_title(&mut self, target: Option<&str>, seat: &str, at: Point) {
        self.proxies.asked.remove(seat);
        let target = target.unwrap_or_default();
        let target = target.split_once(':').map_or(target, |(_, id)| id);
        let path = match (self.proxies.of_title(target), self.split(target)) {
            (Some(title), _) => title.path.clone(),
            (_, Some((prefix, "proxy" | "file" | "clip" | "title"))) => {
                let window = self.prefixes.get(prefix);
                let window = window.and_then(|w| self.windows.get(w));
                window
                    .map(|w| w.shown_path().to_owned())
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        if !path.is_empty() {
            let asked = (path, at);
            self.proxies.asked.insert(seat.to_owned(), asked);
        }
    }

    /// The title that was pressed with ⌘, if the pointer hasn't moved the window since
    pub fn clicked_title(&mut self, seat: &str) -> Option<(String, Point)> {
        let (path, at) = self.proxies.asked.remove(seat)?;
        let drag = self.drags.get(seat)?;
        let far = (drag.pointer.x - at.x).hypot(drag.pointer.y - at.y);
        // Without any movement, it doesn't know where the pointer is.
        (drag.from.is_none() || far < CLICK).then_some((path, at))
    }

    /// The folders that a file is in, each to be opened
    pub fn open_path_menu(&mut self, path: &str, seat: &str, at: Point) -> io::Result<()> {
        let all = with_folders(path);
        let mut props = vec![
            val("x", format!("{:.0}", at.x)),
            val("y", format!("{:.0}", at.y)),
        ];
        props.extend(seat_prop(seat));
        let mut page = Page::new(());
        page.put_with("popup", MENU, &props, |page| {
            for (i, path) in all.iter().enumerate() {
                let icon = match (i, path.as_str()) {
                    (_, "/") => "fd:drive-harddisk".to_owned(),
                    (0, path) if !Path::new(path).is_dir() => {
                        let kind = byo_kit::types::by_name(name_of(path));
                        format!("mime:{}", kind.unwrap_or(byo_kit::types::UNKNOWN))
                    }
                    _ => format!("mime:{}", byo_kit::types::FOLDER),
                };
                let props = [val("label", shorten(name_of(path), 50)), val("icon", icon)];
                page.put("menu-item", &format!("{MENU}-{i}"), &props);
            }
        });
        self.proxies.menu = all;
        Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands))
    }

    /// Open a folder, or that of a file, where the file is selected then.
    fn show_in_files(&mut self, path: &str, asked: &[Prop]) -> io::Result<()> {
        let apps = self.others.objects_of_type("application").into_iter();
        let files = apps.map(|a| a.id.clone()).find(|id| id.ends_with(FILES));
        let (kind, target) = match (files, self.opener.clone()) {
            (Some(files), _) => ("launch", files),
            (_, Some(opener)) => ("open", opener),
            _ => return Ok(()),
        };
        let mut props = vec![val("paths", path)];
        props.extend_from_slice(asked);
        let seq = self.proxies.requests;
        self.proxies.requests += 1;
        Emitter::new(&mut self.out).frame(|em| em.request(kind, seq, &target, &props))
    }

    /// Draw a `document-title`.
    pub fn expand_title(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        let mut titles = self.proxies.titles.iter();
        let known = titles.find(|(_, t)| t.id == id).map(|(p, _)| p.clone());
        let prefix = known.unwrap_or_else(|| {
            self.proxies.next += 1;
            format!("title{}", self.proxies.next)
        });
        let text = |name| prop(props, name).unwrap_or_default();
        let path = text("path").to_owned();
        let title = match text("title") {
            "" if !path.is_empty() => name_of(&path),
            title => title,
        };
        let edited = if flag(props, "edited") {
            trc!("document", "Edited")
        } else {
            ""
        };
        let note = [text("note"), edited].map(str::to_owned);
        let note: Vec<String> = note.into_iter().filter(|n| !n.is_empty()).collect();
        let note = note.join("  ·  ");
        let part = |name: &str| format!("{prefix}-{name}");
        let mut page = Page::new(());
        // What isn't for a button moves the window.
        // An app means one of its own.
        let client = id.split_once(':').map_or("", |(client, _)| client);
        let window = match text("window") {
            "" => None,
            window if window.contains(':') => Some(window.to_owned()),
            window => Some(format!("{client}:{window}")),
        };
        let is_above = self.has_title_bar(window.as_deref());
        let class = title_class(text("class"), is_above);
        page.view(&part("root"), &class, |page| {
            if !path.is_empty() {
                let icon = [
                    val("class", "shrink-0"),
                    val("events", "pointerdown,pointermove,pointerup"),
                    set("draggable"),
                ];
                page.put_with("view", &part("proxy"), &icon, |page| {
                    let icon = [
                        val("path", path.as_str()),
                        val("size", ICON),
                        val("class", "pointer-events-none"),
                    ];
                    page.put("file-icon", &part("file"), &icon);
                });
            }
            let texts = [
                val("class", "min-w-0 flex-col"),
                val("events", "pointerdown"),
            ];
            page.put_with("view", &part("texts"), &texts, |page| {
                let (color, muted) = match flag(props, "on-dark") {
                    true => ("text-white", "text-white/70"),
                    false => ("text-fg", "text-fg-muted"),
                };
                let class = format!(
                    "min-w-0 max-w-full text-sm font-semibold leading-tight truncate {color}"
                );
                page.text(&part("name"), title, &class);
                if !note.is_empty() {
                    let class =
                        format!("min-w-0 max-w-full text-xs leading-tight truncate {muted}");
                    page.text(&part("note"), &note, &class);
                }
            });
        });
        let title = Title {
            id: id.to_owned(),
            document: Document {
                path: path.clone(),
                title: title.to_owned(),
                note,
            },
            path,
            window,
            class: text("class").to_owned(),
            is_above,
        };
        self.proxies.titles.insert(prefix, title);
        let commands = page.commands;
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| em.raw(&commands)))
    }

    fn has_title_bar(&self, window: Option<&str>) -> bool {
        let window = window.and_then(|w| self.windows.get(w));
        window.is_some_and(Window::says_title)
    }

    /// Titles in toolbars are only there without a title bar. If there is one, it says what they would.
    pub fn update_titles(&mut self) -> io::Result<()> {
        let mut documents = HashMap::new();
        let mut changed = Vec::new();
        for (prefix, title) in &self.proxies.titles {
            let is_above = self.has_title_bar(title.window.as_deref());
            if is_above != title.is_above {
                changed.push((prefix.clone(), is_above));
            }
            if let Some(window) = &title.window {
                documents.insert(window.clone(), title.document.clone());
            }
        }
        for (prefix, is_above) in changed {
            let title = self.proxies.titles.get_mut(&prefix).expect("it is there");
            title.is_above = is_above;
            let class = [val("class", title_class(&title.class, is_above))];
            Emitter::new(&mut self.out)
                .frame(|em| em.patch("view", &format!("{prefix}-root"), &class))?;
        }
        for (id, window) in &mut self.windows {
            let document = documents.remove(id);
            if window.document == document {
                continue;
            }
            window.document = document;
            if window.phone.is_some() {
                Emitter::new(&mut self.out).frame(|em| window.draw_again(em))?;
            } else if window.title_bar() > 0.0 {
                let built = window.built();
                Emitter::new(&mut self.out).frame(|em| window.build_again(em, &built))?;
            }
        }
        Ok(())
    }

    pub fn forget_title(&mut self, id: &str) {
        self.proxies.titles.retain(|_, t| t.id != id);
    }

    fn drag_file(&mut self, path: &str, seat: &str) -> io::Result<()> {
        self.proxies.next += 1;
        let id = format!("file{}", self.proxies.next);
        let mut props = vec![
            val("types", TYPES),
            // The window still shows it, so it shouldn't be somewhere else then.
            val("actions", "copy"),
            val("x", "10"),
            val("y", "10"),
            val("name", name_of(path)),
        ];
        props.extend(seat_prop(seat));
        let mut page = Page::new(());
        page.put_with("drag", &id, &props, |page| {
            let class = "flex-row items-center gap-2 px-2 py-1 skin-drag-file";
            page.view(&format!("{id}-box"), class, |page| {
                let icon = [val("path", path), val("size", "18")];
                page.put("file-icon", &format!("{id}-icon"), &icon);
                let class = "text-sm text-fg whitespace-nowrap";
                page.text(&format!("{id}-name"), &shorten(name_of(path), 30), class);
            });
        });
        self.proxies.dragged.insert(id, path.to_owned());
        let commands = page.commands;
        Emitter::new(&mut self.out).frame(|em| em.raw(&commands))
    }

    /// Someone wants to have the file. `None` if there is no such `drag`.
    pub fn give_file(&self, target: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        let path = self.proxies.dragged.get(id)?;
        let types: Vec<&str> = TYPES.split(',').collect();
        let wanted = prop(props, "type").unwrap_or("*/*");
        let Some(kind) = byo::mime::choose(&types, wanted) else {
            return Some(vec![val("error", "no-such-type")]);
        };
        let list = uri::of_paths(&[path]);
        let text = match kind {
            "text/uri-list" => list,
            "text/plain" => path.clone(),
            _ => format!("copy\n{}", list.trim_end()),
        };
        Some(vec![val("type", kind), val("text", text)])
    }

    /// A `drag` of ours was let go. With `is_done`, whoever has taken it doesn't need it any more.
    pub fn end_file(&mut self, id: &str, is_done: bool) -> io::Result<()> {
        let id = id.split_once(':').map_or(id, |(_, id)| id);
        if is_done && self.proxies.dragged.remove(id).is_some() {
            return Emitter::new(&mut self.out).frame(|em| em.destroy("drag", id));
        }
        Ok(())
    }

    /// `!dragend` and `!dragtarget`. `None` if it isn't about a `drag` of ours.
    pub fn drag_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        props: &[Prop],
    ) -> Option<io::Result<bool>> {
        let local = id.split_once(':').map_or(id, |(_, id)| id);
        self.proxies.dragged.contains_key(local).then(|| {
            // Without an action, nobody takes it.
            let is_done = kind.as_str() == "dragend"
                && (prop(props, "action").is_none() || flag(props, "cancelled"));
            self.end_file(local, is_done).map(|()| true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_files() {
        let folders = |path| with_folders(path).join(" ");
        assert_eq!(folders("/a/b.txt"), "/a/b.txt /a /");
        assert_eq!(folders("/a/"), "/a /");
        assert_eq!(folders("/"), "/");
        assert_eq!(
            folders("ssh://host/a/b"),
            "ssh://host/a/b ssh://host/a ssh://host"
        );
        assert_eq!(name_of("/"), "Computer");
        assert_eq!(name_of("ssh://host"), "host");
        // What an archive is in is on this computer.
        let file = std::env::temp_dir().join(format!("byo-path-{}.zip", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let place = format!("archive:{}/docs", file.display());
        let found = with_folders(&place);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(found[1], format!("archive:{}", file.display()));
        assert_eq!(Path::new(&found[2]), file.parent().unwrap());
    }
}
