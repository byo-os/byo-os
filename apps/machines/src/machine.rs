//! A machine: a folder with `machine.toml`, which people can also edit, and its disk.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use byo_kit::tr;
use byo_kit::{files, folders};
use toml_edit::{Array, DocumentMut, Item, Value};

pub const FILE: &str = "machine.toml";
pub const DISK: &str = "disk.qcow2";

/// What the firmware remembers, such as what to start from
pub const FIRMWARE: &str = "firmware.fd";

/// Files that are larger aren't ours.
const MOST_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X86,
    Arm,
}

impl Arch {
    pub const ALL: [Self; 2] = [Self::X86, Self::Arm];

    pub fn name(self) -> &'static str {
        match self {
            Self::X86 => "x86_64",
            Self::Arm => "aarch64",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X86 => tr!("Intel or AMD (x86_64)"),
            Self::Arm => tr!("ARM (aarch64)"),
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// That of this computer, if machines can be like it
    pub fn of_host() -> Option<Self> {
        Self::from_name(std::env::consts::ARCH)
    }
}

/// What will run in it, which decides what it has
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
    Other,
}

impl System {
    pub const ALL: [Self; 3] = [Self::Linux, Self::Windows, Self::Other];

    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::Windows => "Windows",
            Self::Other => tr!("Other"),
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Linux => "sf:terminal fd:distributor-logo-linux fd:computer",
            Self::Windows => "sf:macwindow fd:distributor-logo-windows fd:computer",
            Self::Other => "sf:pc fd:computer",
        }
    }
}

/// A port of this computer that leads to one of the machine. Only this computer itself can use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Port {
    pub here: u16,
    pub there: u16,
    pub is_udp: bool,
}

impl Port {
    /// `2222:22`, or `5353:53/udp`
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (ports, is_udp) = match text.split_once('/') {
            Some((ports, "udp")) => (ports, true),
            Some((ports, "tcp")) => (ports, false),
            Some(_) => return None,
            None => (text, false),
        };
        let (here, there) = ports.split_once(':')?;
        let port = |text: &str| {
            let is_number = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
            text.parse().ok().filter(|p: &u16| is_number && *p > 0)
        };
        Some(Self {
            here: port(here.trim())?,
            there: port(there.trim())?,
            is_udp,
        })
    }

    pub fn protocol(self) -> &'static str {
        if self.is_udp { "udp" } else { "tcp" }
    }
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}:{}", self.here, self.there)?;
        if self.is_udp {
            f.write_str("/udp")
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub name: String,
    pub system: System,
    pub arch: Arch,
    pub cpus: u32,
    /// In megabytes
    pub memory: u32,
    /// Or an old BIOS
    pub is_uefi: bool,
    /// The name of a file in its folder
    pub disk: String,
    /// The image in its CD drive
    pub cd: Option<PathBuf>,
    /// It starts from there, also if there is something on the disk.
    pub cd_first: bool,
    pub has_network: bool,
    pub ports: Vec<Port>,
    /// A folder of this computer that it can see
    pub folder: Option<PathBuf>,
    pub can_write: bool,
    pub has_sound: bool,
    pub has_clipboard: bool,
    /// It gets all pixels of the screen, instead of one for each logical one.
    pub is_sharp: bool,
}

impl Machine {
    /// What makes sense for a system. `cpus` and `memory` are what this computer has.
    pub fn new(system: System, arch: Arch, cpus: u32, memory: u32) -> Self {
        let wanted = match system {
            System::Linux => 4096,
            System::Windows => 8192,
            System::Other => 2048,
        };
        // Half of everything has to stay for this computer.
        let memory = wanted.min(memory / 2).max(512);
        Self {
            name: String::new(),
            system,
            arch,
            cpus: match system {
                System::Other => 1,
                _ => (cpus / 2).clamp(1, 4),
            },
            memory: memory / 256 * 256,
            is_uefi: arch == Arch::Arm || system != System::Other,
            disk: DISK.into(),
            cd: None,
            cd_first: false,
            has_network: true,
            ports: Vec::new(),
            folder: None,
            can_write: false,
            has_sound: true,
            has_clipboard: true,
            is_sharp: false,
        }
    }

    /// How large the disk should be, in gigabytes
    pub fn usual_disk(system: System) -> u32 {
        match system {
            System::Linux => 40,
            System::Windows => 80,
            System::Other => 20,
        }
    }

    /// What the file says. What isn't in it is as usual, and what makes no sense is an error that says where it is.
    pub fn parse(text: &str) -> Result<Self, String> {
        let document = text.parse::<DocumentMut>();
        let document = document.map_err(|e| invalid(&e))?;
        let fields = Fields(&document);
        // Translators: {key} is the name of a setting in a file
        let other = |key: &str, values: &str| {
            tr!(
                "“{key}” in “{file}” isn’t valid. Possible values: {values}",
                key,
                file = FILE,
                values
            )
        };
        let arch = match fields.text("architecture")? {
            None => Arch::of_host().unwrap_or(Arch::X86),
            Some(name) => {
                Arch::from_name(&name).ok_or_else(|| other("architecture", "x86_64, aarch64"))?
            }
        };
        let system = match fields.text("system")? {
            None => System::Other,
            Some(name) => {
                System::from_name(&name).ok_or_else(|| other("system", "linux, windows, other"))?
            }
        };
        let usual = Self::new(system, arch, 4, 8192);
        let is_uefi = match fields.text("firmware")?.as_deref() {
            None => usual.is_uefi,
            Some("uefi") => true,
            Some("bios") if arch == Arch::X86 => false,
            Some(_) if arch == Arch::X86 => return Err(other("firmware", "uefi, bios")),
            Some(_) => return Err(other("firmware", "uefi")),
        };
        let disk = fields.text("disk")?.unwrap_or(usual.disk);
        // It is a part of the machine, so that copying the folder copies all of it.
        if disk.is_empty() || disk.starts_with('.') || disk.contains(['/', '\0']) {
            return Err(tr!(
                "“{key}” in “{file}” must be the name of a file in the same folder.",
                key = "disk",
                file = FILE
            ));
        }
        let ports: Vec<Port> = match document.get("ports") {
            None => Vec::new(),
            Some(item) => item
                .as_array()
                .and_then(|all| all.iter().map(|p| Port::parse(p.as_str()?)).collect())
                .ok_or_else(|| {
                    let list = r#"["2222:22"]"#;
                    tr!(
                        "“{key}” in “{file}” must be a list such as {list}.",
                        key = "ports",
                        file = FILE,
                        list
                    )
                })?,
        };
        Ok(Self {
            name: fields.text("name")?.unwrap_or_default(),
            system,
            arch,
            cpus: fields.number("cpus", usual.cpus, 1..=255)?,
            memory: fields.number("memory", usual.memory, 16..=4 << 20)?,
            is_uefi,
            disk,
            cd: fields.path("cd")?,
            cd_first: fields.flag("start-from-cd", false)?,
            has_network: fields.flag("network", true)?,
            ports,
            folder: fields.path("shared-folder")?,
            can_write: fields.flag("shared-folder-writable", false)?,
            has_sound: fields.flag("sound", true)?,
            has_clipboard: fields.flag("clipboard", true)?,
            is_sharp: fields.flag("full-resolution", false)?,
        })
    }

    /// Change what is different in a file. Comments and what we don't know stay.
    pub fn write_into(&self, text: &str) -> Result<String, String> {
        let document = text.parse::<DocumentMut>();
        let mut document = document.map_err(|e| invalid(&e))?;
        let mut set = |key: &str, value: Option<Value>| match value {
            None => drop(document.remove(key)),
            Some(mut value) => match document.get_mut(key).and_then(Item::as_value_mut) {
                Some(old) => {
                    *value.decor_mut() = old.decor().clone();
                    *old = value;
                }
                None => drop(document.insert(key, Item::Value(value))),
            },
        };
        let path = |path: &Option<PathBuf>| {
            let path = path.as_ref()?;
            Some(Value::from(path.to_string_lossy().into_owned()))
        };
        set("name", Some(self.name.as_str().into()));
        set("system", Some(self.system.name().into()));
        set("architecture", Some(self.arch.name().into()));
        set("cpus", Some(i64::from(self.cpus).into()));
        set("memory", Some(i64::from(self.memory).into()));
        let firmware = if self.is_uefi { "uefi" } else { "bios" };
        set("firmware", Some(firmware.into()));
        set("disk", Some(self.disk.as_str().into()));
        set("cd", path(&self.cd));
        set("start-from-cd", Some(self.cd_first.into()));
        set("network", Some(self.has_network.into()));
        let ports: Array = self.ports.iter().map(Port::to_string).collect();
        set("ports", Some(ports.into()));
        set("shared-folder", path(&self.folder));
        set("shared-folder-writable", Some(self.can_write.into()));
        set("sound", Some(self.has_sound.into()));
        set("clipboard", Some(self.has_clipboard.into()));
        set("full-resolution", Some(self.is_sharp.into()));
        Ok(document.to_string())
    }

    /// Read that of a folder. One without a name is called like its folder.
    pub fn load(folder: &Path) -> Result<Self, String> {
        let text = read(&folder.join(FILE))
            .map_err(|e| tr!("Couldn’t read “{file}”: {error}", file = FILE, error = e))?;
        let mut machine = Self::parse(&text)?;
        if machine.name.trim().is_empty() {
            machine.name = name_of(folder);
        }
        Ok(machine)
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        let path = folder.join(FILE);
        let new = match read(&path) {
            Ok(old) => self.write_into(&old)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                format!("{HEADER}{}", self.write_into("")?)
            }
            Err(e) => {
                return Err(tr!(
                    "Couldn’t read “{file}”: {error}",
                    file = FILE,
                    error = e
                ));
            }
        };
        files::write(&path, new)
            .map_err(|e| tr!("Couldn’t save “{file}”: {error}", file = FILE, error = e))
    }
}

const HEADER: &str =
    "# A virtual machine. Changes count the next time it starts. Memory is in megabytes.\n\n";

struct Fields<'a>(&'a DocumentMut);

impl Fields<'_> {
    fn get<T>(
        &self,
        key: &str,
        wrong: impl Fn() -> String,
        read: impl Fn(&Item) -> Option<T>,
    ) -> Result<Option<T>, String> {
        let Some(item) = self.0.get(key) else {
            return Ok(None);
        };

        read(item).map(Some).ok_or_else(wrong)
    }

    fn text(&self, key: &str) -> Result<Option<String>, String> {
        let wrong = || tr!("“{key}” in “{file}” must be text.", key, file = FILE);
        self.get(key, wrong, |i| i.as_str().map(str::to_owned))
    }

    fn flag(&self, key: &str, usual: bool) -> Result<bool, String> {
        let wrong = || {
            tr!(
                "“{key}” in “{file}” must be true or false.",
                key,
                file = FILE
            )
        };
        let value = self.get(key, wrong, Item::as_bool)?;
        Ok(value.unwrap_or(usual))
    }

    fn number(
        &self,
        key: &str,
        usual: u32,
        range: std::ops::RangeInclusive<u32>,
    ) -> Result<u32, String> {
        let wrong = || {
            tr!(
                "“{key}” in “{file}” must be a number from {least} to {most}.",
                key,
                file = FILE,
                least = range.start(),
                most = range.end()
            )
        };
        let value = self.get(key, wrong, |i| {
            let number = u32::try_from(i.as_integer()?).ok()?;
            range.contains(&number).then_some(number)
        })?;
        Ok(value.unwrap_or(usual))
    }

    /// An absolute path, or one in the home folder
    fn path(&self, key: &str) -> Result<Option<PathBuf>, String> {
        let wrong = || {
            tr!(
                "“{key}” in “{file}” must be a whole path.",
                key,
                file = FILE
            )
        };
        let value = self.get(key, wrong, |i| {
            let text = i.as_str()?;
            let path = match text.strip_prefix("~/") {
                Some(rest) => folders::home().join(rest),
                None => PathBuf::from(text),
            };
            (text.is_empty() || path.is_absolute()).then_some(path)
        })?;
        Ok(value.filter(|p| !p.as_os_str().is_empty()))
    }
}

fn invalid(error: &toml_edit::TomlError) -> String {
    tr!(
        "“{file}” isn’t valid: {error}",
        file = FILE,
        error = error.message()
    )
}

fn read(path: &Path) -> io::Result<String> {
    use std::io::Read as _;
    let mut text = String::new();
    File::open(path)?
        .take(MOST_BYTES)
        .read_to_string(&mut text)?;
    Ok(text)
}

pub fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Make a new folder in `place`, called like the machine as far as that is possible.
pub fn new_folder(place: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(place)?;
    let is_fine = |c: char| !c.is_control() && !matches!(c, '/' | ':' | '\\');
    let name: String = name
        .chars()
        .map(|c| if is_fine(c) { c } else { '-' })
        .take(80)
        .collect();
    let name = match name.trim().trim_start_matches('.') {
        // Translators: the name of a folder for a virtual machine without a name
        "" => tr!("Machine"),
        name => name,
    };
    for number in 1_u32.. {
        let folder = place.join(match number {
            1 => name.to_owned(),
            n => format!("{name} {n}"),
        });
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// What an image is for, by its name, which is all that one can see of it at once
pub fn guess(file: &Path) -> (System, Option<Arch>, String) {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let small = stem.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| small.contains(w));
    let arch = if has(&["arm64", "aarch64"]) {
        Some(Arch::Arm)
    } else if has(&["amd64", "x86_64", "x86-64", "x64", "i386", "i686"]) {
        Some(Arch::X86)
    } else {
        None
    };
    let is_windows = small.starts_with("win") || has(&["windows"]);
    let others = [
        "freebsd", "openbsd", "netbsd", "freedos", "haiku", "reactos", "9front",
    ];
    let system = match () {
        () if is_windows => System::Windows,
        () if has(&others) => System::Other,
        () => System::Linux,
    };
    // The first words up to a number: `debian-13.2.0-amd64-netinst` is Debian 13.
    let mut name = String::new();
    for word in stem.split(['-', '_', ' ', '.']).filter(|w| !w.is_empty()) {
        let is_number = word.starts_with(|c: char| c.is_ascii_digit());
        if name.is_empty() {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string());
            name = first.unwrap_or_default() + chars.as_str();
        } else if is_number {
            name = format!("{name} {word}");
        }
        if is_number {
            break;
        }
    }
    (system, arch, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Machine {
        Machine {
            name: "Büro, \"alt\"".into(),
            cd: Some("/images/a,b.iso".into()),
            ports: vec![Port::parse("2222:22").unwrap()],
            ..Machine::new(System::Linux, Arch::X86, 8, 16384)
        }
    }

    #[test]
    fn there_and_back() {
        let machine = machine();
        let text = format!("{HEADER}{}", machine.write_into("").unwrap());
        assert_eq!(Machine::parse(&text).unwrap(), machine);
        // What someone has written stays.
        let own = "# Mine\nname = \"x\" # short\nnote = 'keep this'\ncd = '/old.iso'\n";
        let machine = Machine {
            cd: None,
            name: "y".into(),
            ..machine
        };
        let text = machine.write_into(own).unwrap();
        assert!(
            text.starts_with("# Mine\nname = \"y\" # short\nnote = 'keep this'\n"),
            "{text}"
        );
        assert!(!text.contains("old.iso"));
        assert_eq!(Machine::parse(&text).unwrap(), machine);
    }

    #[test]
    fn little_is_enough() {
        let machine = Machine::parse("system = 'windows'\narchitecture = 'x86_64'").unwrap();
        assert!(machine.is_uefi && machine.has_network && machine.cd.is_none());
        assert_eq!(machine.disk, DISK);
    }

    #[test]
    fn what_makes_no_sense() {
        for text in [
            "cpus = 0",
            "cpus = 'many'",
            "memory = 1",
            "disk = '../other.qcow2'",
            "disk = '/dev/sda'",
            "disk = ''",
            "ports = ['22']",
            "ports = ['99999:22']",
            "ports = ['80:80,hostfwd=tcp::1-:1']",
            "cd = 'relative.iso'",
            "firmware = 'none'",
            "architecture = 'aarch64'\nfirmware = 'bios'",
            "architecture = 'mips'",
            "network = 'yes'",
            "name = ",
        ] {
            assert!(Machine::parse(text).is_err(), "{text}");
        }
        let error = Machine::parse("cpus = 0").unwrap_err();
        assert_eq!(
            error,
            "“cpus” in “machine.toml” must be a number from 1 to 255."
        );
    }

    #[test]
    fn ports() {
        let port = Port::parse(" 5353:53/udp ").unwrap();
        assert_eq!((port.here, port.there, port.is_udp), (5353, 53, true));
        assert_eq!(port.to_string(), "5353:53/udp");
        for text in ["", ":", "1:", "0:1", "1:2:3", "+1:2", "1:2/sctp", "-1:2"] {
            assert_eq!(Port::parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_what_there_is() {
        let small = Machine::new(System::Windows, Arch::X86, 2, 4096);
        assert_eq!((small.cpus, small.memory), (1, 2048));
        let large = Machine::new(System::Windows, Arch::X86, 32, 65536);
        assert_eq!((large.cpus, large.memory), (4, 8192));
    }

    #[test]
    fn guesses() {
        let guess = |name: &str| guess(Path::new(name));
        let debian = guess("/a/debian-13.2.0-amd64-netinst.iso");
        assert_eq!(debian, (System::Linux, Some(Arch::X86), "Debian 13".into()));
        let windows = guess("Win11_24H2_English_Arm64.iso");
        assert_eq!((windows.0, windows.1), (System::Windows, Some(Arch::Arm)));
        assert_eq!(
            guess("FreeBSD-14.3-RELEASE-arm64-aarch64-disc1.iso").0,
            System::Other
        );
        assert_eq!(guess("ubuntu.iso").2, "Ubuntu");
    }

    #[test]
    fn folders_have_names() {
        let place = std::env::temp_dir().join(format!("byo-machines-new-{}", std::process::id()));
        let new = |name: &str| name_of(&new_folder(&place, name).unwrap());
        assert_eq!(new("A/B"), "A-B");
        assert_eq!(new("A/B"), "A-B 2");
        assert_eq!(new("../.."), "-..");
        assert_eq!(new(""), "Machine");
        fs::remove_dir_all(&place).unwrap();
    }
}
