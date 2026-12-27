//! Apps of other computers as `.desktop` files of this one, so that `byo-apps` knows them like all others: they are in the
//! launcher, can stay in the dock, and are started and ended from there.

use std::io;
use std::path::{Path, PathBuf};

use crate::hosts::{is_id, write};

/// What the names of our files begin with
const PREFIX: &str = "remote.";

/// What stands for a command instead of the ID of an app
const COMMAND: &str = "run-";

/// An app that is installed on another computer
#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub comment: String,
    /// The name of its icon, and where that is there
    pub icon: String,
    pub icon_file: String,
}

/// What the helper says about apps
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    pub version: u32,
    pub apps: Vec<App>,
    /// How many there are that need a screen of their own
    pub others: usize,
}

impl Listed {
    /// `None` if it isn't an answer, or not all of it
    pub fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines().skip_while(|l| *l != byo_remote_helper::ANSWER);
        lines.next()?;
        let mut listed = Self::default();
        for line in lines {
            let fields: Vec<_> = line.split('\t').collect();
            match fields[..] {
                ["end"] => return Some(listed),
                ["version", number] => listed.version = number.parse().ok()?,
                ["others", number] => listed.others = number.parse().unwrap_or(0),
                ["app", id, name, comment, icon, file] => {
                    let of =
                        |field: &str| byo_kit::out::clean(&byo_remote_helper::decode(field), 200);
                    let app = App {
                        id: of(id),
                        name: of(name),
                        comment: of(comment),
                        icon: of(icon),
                        icon_file: byo_remote_helper::decode(file),
                    };
                    if is_app(&app.id) && !listed.apps.iter().any(|a| a.id == app.id) {
                        listed.apps.push(app);
                    }
                }
                _ => {}
            }
        }
        None
    }
}

/// Whether the name of an app of another computer can be that of a file here
pub fn is_app(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    !id.is_empty() && id.len() < 120 && !id.starts_with(['.', '-']) && id.bytes().all(is_fine)
}

/// A command as an app: its ID has all of it, so nothing has to be looked up when it starts.
pub fn of_command(line: &str) -> Option<App> {
    let line = line.trim();
    let word = line.split_whitespace().next()?;
    if line.len() > 2000 || line.chars().any(char::is_control) {
        return None;
    }
    let name = word.rsplit('/').next().unwrap_or(word);
    let name = name.strip_prefix("byo-").unwrap_or(name);
    // The same command is the same app, and different ones hardly ever are.
    let step = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    let hash = line.bytes().fold(0xcbf2_9ce4_8422_2325, step);
    Some(App {
        id: format!("{COMMAND}{hash:016x}"),
        name: name.to_owned(),
        comment: line.to_owned(),
        icon: "network-server".to_owned(),
        icon_file: String::new(),
    })
}

/// What `byo-remote-run` should start
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    App(String),
    Command(String),
}

impl What {
    fn words(app: &App) -> String {
        match app.id.starts_with(COMMAND) {
            // In a `.desktop` file, `%` and quotes mean something.
            true => {
                let hex = app.comment.bytes().map(|b| format!("{b:02x}"));
                format!("--command {}", hex.collect::<String>())
            }
            false => app.id.clone(),
        }
    }

    /// From the arguments after the computer. Returns the rest as well, which are files.
    pub fn read(words: &[String]) -> Option<(Self, &[String])> {
        match words {
            [flag, hex, rest @ ..] if flag == "--command" => {
                let digits = hex.as_bytes().chunks(2);
                let byte = |d: &[u8]| u8::from_str_radix(std::str::from_utf8(d).ok()?, 16).ok();
                let bytes = digits.map(byte).collect::<Option<Vec<u8>>>()?;
                Some((Self::Command(String::from_utf8(bytes).ok()?), rest))
            }
            [id, rest @ ..] if is_app(id) => Some((Self::App(id.clone()), rest)),
            _ => None,
        }
    }
}

/// What its windows and its `application` have as their `app-id`
pub fn app_id(computer: &str, app: &str) -> String {
    format!("{PREFIX}{computer}.{app}")
}

/// The other way around
pub fn parts(app_id: &str) -> Option<(&str, &str)> {
    let (computer, app) = app_id.strip_prefix(PREFIX)?.split_once('.')?;
    (is_id(computer) && is_app(app)).then_some((computer, app))
}

/// A value in a `.desktop` file. A line break in it would be a line of its own.
fn escaped(value: &str) -> String {
    let kept = value.chars().filter(|c| !c.is_control());
    kept.collect::<String>().replace('\\', "\\\\")
}

pub struct Entries {
    /// Where the data of programs is
    data: PathBuf,
}

/// Those of one that is there
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub app: App,
    /// It is in the launcher.
    pub is_kept: bool,
}

impl Entries {
    pub fn new(data: PathBuf) -> Self {
        Self { data }
    }

    fn file(&self, app_id: &str) -> PathBuf {
        let folder = self.data.join("applications");
        folder.join(format!("{app_id}.desktop"))
    }

    /// Where the icon of an app goes. `end` is `png` or `svg`.
    pub fn icon(&self, computer: &str, app: &str, end: &str) -> PathBuf {
        let folder = self.data.join("byo-os/remote").join(computer);
        folder.join(format!("{app}.{end}"))
    }

    fn icon_there(&self, computer: &str, app: &str) -> Option<PathBuf> {
        let both = ["png", "svg"].map(|end| self.icon(computer, app, end));
        both.into_iter().find(|p| p.is_file())
    }

    /// Make an app known here. Unless it is kept, launchers don't show it.
    pub fn put(&self, computer: (&str, &str), app: &App, is_kept: bool) -> io::Result<()> {
        let (id, name) = computer;
        if !is_id(id) || !is_app(&app.id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let path = self.file(&app_id(id, &app.id));
        let content = self.content(id, name, app, is_kept);
        // Others would read it again for nothing.
        if std::fs::read(&path).is_ok_and(|old| old == content.as_bytes()) {
            return Ok(());
        }
        write(&path, content.as_bytes())
    }

    fn content(&self, id: &str, name: &str, app: &App, is_kept: bool) -> String {
        let icon = self.icon_there(id, &app.id);
        let icon = icon.map_or(app.icon.clone(), |i| i.to_string_lossy().into_owned());
        let lines = [
            ("Type", "Application".to_owned()),
            ("Name", format!("{} ({name})", app.name)),
            ("Comment", app.comment.clone()),
            ("Keywords", format!("{name};remote;ssh;")),
            ("Icon", icon),
            (
                "Exec",
                format!("byo-remote-run {id} {} %F", What::words(app)),
            ),
            ("StartupWMClass", app_id(id, &app.id)),
            ("X-BYO-Protocol", "true".to_owned()),
            ("OnlyShowIn", "BYO;".to_owned()),
            ("NoDisplay", (!is_kept).to_string()),
            ("X-BYO-Remote-Name", app.name.clone()),
            ("X-BYO-Remote-Icon", app.icon.clone()),
        ];
        let lines = lines
            .iter()
            .map(|(key, value)| format!("{key}={}\n", escaped(value)));
        format!("[Desktop Entry]\n{}", lines.collect::<String>())
    }

    /// Those of a computer that were made here
    pub fn of(&self, computer: &str) -> Vec<Entry> {
        let files = std::fs::read_dir(self.data.join("applications"));
        let files = files.into_iter().flatten().flatten();
        let names = files.filter_map(|f| f.file_name().into_string().ok());
        let mut all: Vec<Entry> = names
            .filter_map(|name| {
                let (owner, app) = parts(name.strip_suffix(".desktop")?)?;
                (owner == computer).then(|| self.read(computer, app))?
            })
            .collect();
        all.sort_by(|a, b| a.app.name.cmp(&b.app.name).then(a.app.id.cmp(&b.app.id)));
        all
    }

    fn read(&self, computer: &str, app: &str) -> Option<Entry> {
        let content = std::fs::read_to_string(self.file(&app_id(computer, app))).ok()?;
        let get = |key: &str| {
            let mut lines = content.lines().filter_map(|l| l.split_once('='));
            let value = lines.find(|(k, _)| *k == key).map_or("", |(_, v)| v);
            value.replace("\\\\", "\\")
        };
        Some(Entry {
            app: App {
                id: app.to_owned(),
                name: get("X-BYO-Remote-Name"),
                comment: get("Comment"),
                icon: get("X-BYO-Remote-Icon"),
                icon_file: String::new(),
            },
            is_kept: get("NoDisplay") == "false",
        })
    }

    pub fn remove(&self, computer: &str, app: &str) {
        if is_id(computer) && is_app(app) {
            let _ = std::fs::remove_file(self.file(&app_id(computer, app)));
        }
    }

    /// All of a computer that isn't there any more
    pub fn remove_all(&self, computer: &str) {
        if !is_id(computer) {
            return;
        }
        for entry in self.of(computer) {
            self.remove(computer, &entry.app.id);
        }
        let _ = std::fs::remove_dir_all(self.data.join("byo-os/remote").join(computer));
    }
}

/// Where the data of programs of the user is
pub fn data_folder(home: &Path) -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    data.unwrap_or_else(|| home.join(".local/share"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "Welcome!\nbyo-remote-answer 1\nversion\t1\nothers\t12\n\
        app\tbyo-notes\tNotes\tWrite%20it%20down\torg.byo.Notes\t\n\
        app\t../evil\tEvil\t\t\t\napp\tb\tB%0AExec=x\t\tb\t/usr/share/b.png\nend\n";

    #[test]
    fn what_the_helper_says() {
        let listed = Listed::read(LIST).unwrap();
        assert_eq!((listed.version, listed.others), (1, 12));
        let ids: Vec<_> = listed.apps.iter().map(|a| &*a.id).collect();
        assert_eq!(ids, ["byo-notes", "b"]);
        assert_eq!(listed.apps[1].icon_file, "/usr/share/b.png");
        assert_eq!(Listed::read(LIST.strip_suffix("end\n").unwrap()), None);
        assert_eq!(Listed::read("byo-remote-no-helper\n"), None);
    }

    #[test]
    fn ids() {
        assert_eq!(
            parts("remote.b-ro.org.byo.Notes"),
            Some(("b-ro", "org.byo.Notes"))
        );
        for wrong in [
            "org.byo.Notes",
            "remote.office",
            "remote.a/b.c",
            "remote.a.../b",
        ] {
            assert_eq!(parts(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn commands() {
        let app = of_command(" /opt/byo-notes --title '50% \"off\"' ").unwrap();
        assert_eq!(app.name, "notes");
        let words = shlex::split(&What::words(&app)).unwrap();
        let (what, rest) = What::read(&words).unwrap();
        assert_eq!(
            what,
            What::Command("/opt/byo-notes --title '50% \"off\"'".into())
        );
        assert!(rest.is_empty() && is_app(&app.id));
        assert_eq!(of_command("  "), None);
        assert_eq!(of_command("a\nb"), None);
        let words = ["org.x".to_owned(), "/a b".to_owned()];
        let (what, rest) = What::read(&words).unwrap();
        assert_eq!((what, rest.len()), (What::App("org.x".into()), 1));
        for wrong in [
            &["--x".to_owned()][..],
            &["--command".to_owned(), "zz".into()],
            &[],
        ] {
            assert_eq!(What::read(wrong), None);
        }
    }

    #[test]
    fn files_for_apps() {
        let data = std::env::temp_dir().join(format!("byo-remote-entries-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let entries = Entries::new(data.clone());
        let listed = Listed::read(LIST).unwrap();
        let office = ("office", "Of\\fice\nExec=evil");
        entries.put(office, &listed.apps[0], true).unwrap();
        entries.put(office, &listed.apps[1], false).unwrap();
        entries.put(("nas", "NAS"), &listed.apps[0], true).unwrap();
        let content = std::fs::read_to_string(entries.file("remote.office.byo-notes")).unwrap();
        assert!(
            content.contains("\nExec=byo-remote-run office byo-notes %F\n"),
            "{content}"
        );
        assert!(
            content.contains("\nName=Notes (Of\\\\ficeExec=evil)\n"),
            "{content}"
        );
        assert!(content.contains("\nStartupWMClass=remote.office.byo-notes\n"));
        let all = entries.of("office");
        assert_eq!(all.len(), 2);
        assert!(!all[0].is_kept && all[1].is_kept);
        assert_eq!(all[1].app.name, "Notes");
        assert!(entries.put(("../x", ""), &listed.apps[0], true).is_err());
        entries.remove_all("office");
        assert!(entries.of("office").is_empty() && entries.of("nas").len() == 1);
        std::fs::remove_dir_all(data).unwrap();
    }
}
