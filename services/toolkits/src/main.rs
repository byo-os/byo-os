//! Has apps with GTK and Qt look like those for BYO/OS. See `TOOLKITS.md`.
//!
//! The compositor says which colors there are, and this writes them down in the ways that these
//! toolkits know.

mod gtk;
mod icons;
mod pe;
mod qt;
mod resources;
mod wine;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has};

/// Where the plugins for GTK are
const GTK: &str = "/usr/lib/byo-os/gtk";

/// The name of our theme of mouse pointers, and how large they are without scaling
const POINTERS: &str = "BYO-pointers";
const POINTER_SIZE: f64 = 24.0;

/// Buttons of windows, on the right or left, as those that the window daemon draws
const BUTTONS: [&str; 2] = [":minimize,maximize,close", "close,minimize,maximize:"];

/// What says in the `appearance` object where they are
const SIDES: [&str; 2] = ["window-buttons", "window-signs"];

/// Whether they are on the left, if it says anything. GTK can also have them at both sides, but apps only leave
/// one place for ours, so that is the right one then.
fn side(look: &[Prop]) -> Option<bool> {
    match (get(look, SIDES[0]), get(look, SIDES[1])) {
        (Some("left"), _) => Some(true),
        (Some("right" | "split" | "split-minimize" | "split-zoom" | "menu" | "menu-only"), _)
        | (_, Some("squares" | "flat" | "boxes" | "arrows" | "blocks" | "strip" | "wedges")) => {
            Some(false)
        }
        _ => None,
    }
}

/// The colors by their names, as `#rrggbb` or `#rrggbbaa`
pub type Colors = BTreeMap<String, String>;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Look {
    pub dark: Colors,
    pub light: Colors,
    pub is_light: bool,
    /// Corners, sizes and so on in pixels, such as `control-radius`
    pub sizes: BTreeMap<String, f64>,
    /// Those of text, and of code
    pub fonts: [Option<String>; 2],
}

impl Look {
    fn font_names(&self) -> [&str; 2] {
        let [font, monospace] = &self.fonts;
        [
            font.as_deref().unwrap_or("Sans"),
            monospace.as_deref().unwrap_or("Monospace"),
        ]
    }

    /// How large text is. The others measure that in points.
    fn points(&self) -> f64 {
        self.sizes.get("font-size").unwrap_or(&14.0) * 0.75
    }

    fn set(&mut self, props: &[Prop]) {
        let is_light = get(props, "color-scheme") == Some("light");
        let colors = props.iter().filter_map(|p| match p {
            Prop::Value { key, value } if value.starts_with('#') => {
                Some((key.to_string(), value.to_string()))
            }
            _ => None,
        });
        let colors = colors.collect();
        match is_light {
            true => self.light = colors,
            false => self.dark = colors,
        }
        if has(props, "current") {
            self.sizes = props
                .iter()
                .filter_map(|p| match p {
                    Prop::Value { key, value } => Some((key.to_string(), value.parse().ok()?)),
                    _ => None,
                })
                .collect();
            self.fonts = ["font", "monospace-font"].map(|k| get(props, k).map(str::to_owned));
            self.is_light = is_light;
        }
    }

    fn is_complete(&self) -> bool {
        !self.dark.is_empty() && !self.light.is_empty()
    }

    pub fn current(&self) -> &Colors {
        if self.is_light {
            &self.light
        } else {
            &self.dark
        }
    }
}

/// Red, green, blue and alpha, from 0 to 1
pub fn parse(color: &str) -> Option<[f64; 4]> {
    let hex = color.strip_prefix('#')?;
    let part = |i: usize| Some(f64::from(u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()?) / 255.0);
    let alpha = if hex.len() > 6 { part(6)? } else { 1.0 };
    Some([part(0)?, part(2)?, part(4)?, alpha])
}

/// Write a file if something else is in it. Nobody ever finds half of it.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension(format!("new-{}", std::process::id()));
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

/// `$XDG_…`, or a folder in the home folder
fn folder(variable: &str, or: &str) -> Option<PathBuf> {
    let path = std::env::var_os(variable).map(PathBuf::from);
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(or));
    path.filter(|p| p.is_absolute()).or_else(home)
}

/// What the mouse pointer should look like
#[derive(Debug, Clone, PartialEq)]
struct Pointer {
    size: u32,
    look: byo_pointers::Look,
    /// Ours, instead of what the system has
    is_ours: bool,
}

impl Pointer {
    fn new(props: &[Prop]) -> Self {
        let color = get(props, "pointer-color").and_then(parse);
        let color =
            color.map(|c| byo_pointers::Look::colored([c[0], c[1], c[2]].map(|c| c as f32)));
        let size = byo_kit::props::number(props, "pointer-size").unwrap_or(1.0);
        Self {
            size: (size.clamp(0.5, 4.0) * POINTER_SIZE).round() as u32,
            look: color.unwrap_or_default(),
            is_ours: get(props, "pointer-theme") != Some("system"),
        }
    }
}

struct Toolkits {
    out: SharedOut,
    look: Look,
    written: Look,
    icon_theme: Option<String>,
    text_scale: f64,
    data: PathBuf,
    config: PathBuf,
    /// For what changes all the time
    runtime: PathBuf,
    /// What was told: the name of the theme, and that of the icons
    told: (String, Option<String>, f64, bool, Pointer),
    /// The buttons of windows are on the left, if `by_look` doesn't say anything else.
    is_left: bool,
    /// The same from the `appearance` object, which has what the theme says
    by_look: Option<bool>,
    pointer: Pointer,
    /// Variables for programs that are started
    environment: Vec<Prop>,
    wine: Wine,
}

/// What Windows programs have to know as well
struct Wine {
    tasks: Sender<wine::Task>,
    /// The setting with the folders, unless nobody has said yet what it is
    prefixes: Option<String>,
    /// The setting for our icons, likewise
    icons: Option<bool>,
    /// Where Xwayland is, and how many dots per inch it has
    x11: Option<(String, u32)>,
    asked: Option<wine::Task>,
}

impl Wine {
    fn new(tasks: Sender<wine::Task>) -> Self {
        Self {
            tasks,
            prefixes: None,
            icons: None,
            x11: None,
            asked: None,
        }
    }

    fn update(&mut self, look: &Look) {
        let (Some(prefixes), Some(icons), Some((display, dpi))) =
            (&self.prefixes, self.icons, &self.x11)
        else {
            return;
        };
        let task = wine::Task {
            look: look.clone(),
            display: display.clone(),
            dpi: *dpi,
            prefixes: wine::prefixes(prefixes),
            icons,
        };
        if self.asked.as_ref() != Some(&task) {
            self.asked = Some(task.clone());
            let _ = self.tasks.send(task);
        }
    }
}

impl Toolkits {
    fn start(&mut self) {
        let look = self.runtime.join(qt::FILE);
        let mut environment = vec![
            val("QT_QPA_PLATFORMTHEME", "byo"),
            val("BYO_LOOK", look.to_string_lossy()),
        ];
        // GTK 3 doesn't ask otherwise, and gets our dialogs for files as well.
        let service = "dbus-1/services/org.freedesktop.portal.Desktop.service";
        let folders = byo_kit::types::data_folders();
        if folders.iter().any(|f| f.join(service).exists()) {
            // GTK 3, and GTK 4
            environment.push(val("GTK_USE_PORTAL", "1"));
            environment.push(val("GDK_DEBUG", "portals"));
        }
        // What tells us where they have their buttons
        let modules = std::env::var_os("BYO_GTK_PATH").unwrap_or_else(|| GTK.into());
        let modules = PathBuf::from(modules);
        let (old, new) = (
            modules.join("libbyo-gtk3.so"),
            modules.join("4.0.0/immodules"),
        );
        let with_others = |name: &str, path: &Path| {
            let others = std::env::var(name).ok().filter(|o| !o.is_empty());
            let others = others.map(|o| format!(":{o}")).unwrap_or_default();
            val(name, format!("{}{others}", path.display()))
        };
        if old.exists() {
            environment.push(with_others("GTK_MODULES", &old));
        }
        if new.exists() {
            environment.push(with_others("GTK_PATH", &modules));
        }
        self.out.batch(|em| {
            em.observe_many(&["theme", "appearance", "x11-display"])?;
            let prefixes = [
                val("domain", "wine"),
                val("key", "prefixes"),
                val("default", "~/.wine"),
            ];
            em.upsert("setting", "prefixes", &prefixes)?;
            let icons = [
                val("domain", "wine"),
                val("key", "icons"),
                val("default", "true"),
            ];
            em.upsert("setting", "icons", &icons)?;
            let buttons = [
                val("domain", "windows"),
                val("key", "buttons"),
                val("default", "left"),
            ];
            em.upsert("setting", "buttons", &buttons)
        });
        self.environment = environment;
        self.set_pointer(Pointer::new(&[]));
    }

    /// Have others draw the same pointers.
    fn set_pointer(&mut self, pointer: Pointer) {
        let folder = self.data.join("icons").join(POINTERS);
        if pointer.is_ours
            && let Err(e) = byo_pointers::xcursor::write_theme(&folder, POINTERS, &pointer.look)
        {
            tracing::warn!("can't write the theme of pointers: {e}");
        }
        let mut environment = self.environment.clone();
        if pointer.is_ours {
            environment.push(val("XCURSOR_THEME", POINTERS));
            // X11 apps choose one that fits the screen otherwise.
            if f64::from(pointer.size) != POINTER_SIZE {
                environment.push(val("XCURSOR_SIZE", pointer.size.to_string()));
            }
        }
        self.pointer = pointer;
        self.out
            .batch(|em| em.upsert("environment", "toolkits", &environment));
    }

    fn update(&mut self, commands: Vec<Command>) {
        for command in commands {
            let is_new = matches!(command, Command::Upsert { .. });
            match command {
                Command::Upsert { kind, props, .. } if kind == "theme" => self.look.set(&props),
                Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                    if kind == "appearance" =>
                {
                    let pointer = Pointer::new(&props);
                    if pointer != self.pointer {
                        self.set_pointer(pointer);
                    }
                    if is_new || SIDES.iter().any(|name| has(&props, name)) {
                        self.by_look = side(&props);
                    }
                    let theme = get(&props, "icon-theme");
                    self.icon_theme = theme.map(str::to_owned).or(self.icon_theme.take());
                    let scale = byo_kit::props::number(&props, "text-scale");
                    self.text_scale = scale.unwrap_or(1.0).clamp(0.5, 3.0);
                }
                Command::Upsert { kind, props, .. } if kind == "x11-display" => {
                    let dpi = byo_kit::props::number(&props, "dpi").unwrap_or(96.0) as u32;
                    self.wine.x11 = get(&props, "name").map(|n| (n.to_owned(), dpi));
                }
                Command::Destroy { kind, .. } if kind == "x11-display" => self.wine.x11 = None,
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let is_ours = kind.as_str() == "change";
                    if is_ours && id.ends_with(":buttons") {
                        self.is_left = get(&props, "value") != Some("right");
                    } else if is_ours && id.ends_with("icons") {
                        self.wine.icons = Some(get(&props, "value") != Some("false"));
                    } else if is_ours {
                        self.wine.prefixes = get(&props, "value").map(str::to_owned);
                    }
                    let handled = [val("handled", is_ours.to_string())];
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                }
                _ => {}
            }
        }
        if self.look.is_complete() {
            self.show();
            self.wine.update(&self.look);
        }
    }

    fn has_left(&self) -> bool {
        self.by_look.unwrap_or(self.is_left)
    }

    fn show(&mut self) {
        if self.look != self.written {
            match gtk::write_theme(&self.look, &self.data) {
                Ok(name) => self.told.0 = name,
                Err(e) => tracing::warn!("can't write the theme for GTK: {e}"),
            }
            if let Err(e) = gtk::write_adwaita(&self.look, &self.config) {
                tracing::warn!("can't write the colors for libadwaita: {e}");
            }
            self.written = self.look.clone();
        } else if self.told.1 == self.icon_theme
            && self.told.2 == self.text_scale
            && self.told.3 == self.has_left()
            && self.told.4 == self.pointer
        {
            return;
        }
        let icons = self.icon_theme.as_deref().unwrap_or("Nudge");
        if let Err(e) = qt::write_look(&self.look, icons, self.text_scale, &self.runtime) {
            tracing::warn!("can't write the colors for Qt: {e}");
        }
        self.told.1 = self.icon_theme.clone();
        self.told.2 = self.text_scale;
        self.told.3 = self.has_left();
        self.told.4 = self.pointer.clone();
        let [font, monospace] = self.look.font_names();
        let size = self.look.points();
        let mut props = vec![
            val("gtk-theme", self.told.0.as_str()),
            val("icon-theme", icons),
            val("font", format!("{font} {size}")),
            val("monospace-font", format!("{monospace} {size}")),
            val("window-buttons", BUTTONS[usize::from(self.has_left())]),
        ];
        if self.pointer.is_ours {
            props.push(val("cursor-theme", POINTERS));
            props.push(val("cursor-size", self.pointer.size.to_string()));
        }
        self.out
            .batch(|em| em.upsert("toolkit-theme", "theme", &props));
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let data = folder("XDG_DATA_HOME", ".local/share");
    let (Some(data), Some(config)) = (data, folder("XDG_CONFIG_HOME", ".config")) else {
        tracing::error!("there is no folder for themes");
        return;
    };
    let runtime = folder("XDG_RUNTIME_DIR", ".cache").unwrap_or_else(|| data.clone());
    let mut toolkits = Toolkits {
        out: SharedOut::new(io::stdout()),
        look: Look::default(),
        written: Look::default(),
        icon_theme: None,
        text_scale: 1.0,
        data,
        config,
        runtime: runtime.join("byo-os"),
        told: (String::new(), None, 0.0, false, Pointer::new(&[])),
        is_left: true,
        by_look: None,
        pointer: Pointer::new(&[]),
        environment: Vec::new(),
        wine: Wine::new(wine::start()),
    };
    toolkits.start();
    byo_kit::input::read(|commands| toolkits.update(commands));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes() {
        let folder = std::env::temp_dir().join(format!("byo-toolkits-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let (tasks, asked) = std::sync::mpsc::channel();
        let mut toolkits = Toolkits {
            out,
            look: Look::default(),
            written: Look::default(),
            icon_theme: None,
            text_scale: 1.0,
            data: folder.join("data"),
            config: folder.join("config"),
            runtime: folder.join("run"),
            told: (String::new(), None, 0.0, false, Pointer::new(&[])),
            is_left: true,
            by_look: None,
            pointer: Pointer::new(&[]),
            environment: Vec::new(),
            wine: Wine::new(tasks),
        };
        let mut send = |text: &str| {
            toolkits.update(byo::parser::parse(text).unwrap());
            take()
        };
        let dark = "+theme c:d color-scheme=dark surface='#18181b' accent='#3b82f6' selected='#3b82f680' control-radius=6 control-size=24 control-padding=12 font=Inter font-size=14";
        let light =
            "+theme c:l color-scheme=light surface='#fafafa' accent='#3b82f6' control-radius=5";
        assert_eq!(send(&format!("{dark} current")), "", "that isn't all");
        let out = send(light);
        assert!(out.contains("gtk-theme=BYO-1-dark"), "{out}");
        let css = |name: &str, file: &str| {
            let theme = folder.join("data/themes").join(name);
            std::fs::read_to_string(theme.join(file)).unwrap()
        };
        let text = css("BYO-1-dark", "gtk-3.0/gtk.css");
        assert!(
            text.contains("@define-color byo_surface rgb(24,24,27);"),
            "{text}"
        );
        assert!(text.contains("byo_selected rgba(59,130,246,0.50"), "{text}");

        assert!(text.contains("border-radius: 6px;") && text.contains("min-height: 22px;"));

        // Apps notice only another name.
        let out = send(&format!("{dark} {light} current"));
        assert!(out.contains("gtk-theme=BYO-1"), "{out}");
        assert!(css("BYO-1", "gtk-4.0/gtk.css").contains("rgb(250,250,250)"));
        assert!(css("BYO-1", "gtk-4.0/gtk-dark.css").contains("rgb(24,24,27)"));
        let out = send("+appearance s:look icon-theme=breeze");
        assert!(out.contains("gtk-theme=BYO-1 icon-theme=breeze"), "{out}");
        let look = std::fs::read_to_string(folder.join("run").join(qt::FILE)).unwrap();
        assert!(look.contains("icon-theme=breeze\n") && look.contains("surface=#fafafa\n"));

        let look = "+appearance s:look icon-theme=breeze";
        let out = send(&format!("{look} pointer-size=1.5 pointer-color='#ffffff'"));
        assert!(
            out.contains("XCURSOR_THEME=BYO-pointers XCURSOR_SIZE=36"),
            "{out}"
        );
        assert!(
            out.contains("cursor-theme=BYO-pointers cursor-size=36"),
            "{out}"
        );
        assert!(
            folder
                .join("data/icons/BYO-pointers/cursors/left_ptr")
                .exists()
        );
        let out = send(&format!("{look} pointer-theme=system"));
        assert!(!out.contains("CURSOR") && !out.contains("cursor"), "{out}");

        // The theme counts more than the setting.
        let out = send(&format!("{look} window-buttons=split"));
        assert!(out.contains(":minimize,maximize,close"), "{out}");
        let out = send(look);
        assert!(!out.contains(":minimize,maximize,close"), "{out}");

        let out = send("+x11-display w:x11 name=:1 dpi=192 !change 0 prefixes value=/none");
        assert!(out.contains("!ack change 0 handled=true"), "{out}");
        assert!(
            asked.try_recv().is_err(),
            "nobody said whether it has icons"
        );
        send("!change 1 icons value=true type=bool");
        let task = asked.try_recv().unwrap();
        assert_eq!((task.display.as_str(), task.dpi), (":1", 192));
        assert!(task.look.is_light && task.prefixes.is_empty());
        send("+x11-display w:x11 name=:1 dpi=192");
        assert!(asked.try_recv().is_err(), "it was the same");
        assert!(task.icons);
        send("!change 2 icons value=false type=bool");
        assert!(!asked.try_recv().unwrap().icons);

        let own = folder.join("config/gtk-4.0/gtk.css");
        assert!(std::fs::read_to_string(&own).unwrap().contains("@import"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
