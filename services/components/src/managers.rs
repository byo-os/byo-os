//! What package managers say about a package, and how they remove one. Reading that needs no rights, and what changes
//! something has all of its arguments from here and from the list, without a shell.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use byo_kit::component::{Manager, Package, program, system_program};
use byo_kit::programs;
use byo_kit::tr;

/// They only look something up, but some read long lists for that.
const PATIENCE: Duration = Duration::from_secs(60);

/// What a program has written, and whether it says that it worked
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub is_ok: bool,
    pub text: String,
}

/// The programs of this computer. Tests have others.
pub trait Programs {
    fn find(&self, name: &str) -> Option<PathBuf>;
    /// Only one of the system, see `byo_kit::component`
    fn find_system(&self, name: &str) -> Option<PathBuf>;
    /// `None` if it can't be started or takes too long
    fn run(&self, program: &Path, arguments: &[&str]) -> Option<Reply>;
}

pub struct Here;

impl Programs for Here {
    fn find(&self, name: &str) -> Option<PathBuf> {
        program(name)
    }

    fn find_system(&self, name: &str) -> Option<PathBuf> {
        system_program(name)
    }

    fn run(&self, program: &Path, arguments: &[&str]) -> Option<Reply> {
        let mut command = Command::new(program);
        // What is read here has to be the same everywhere.
        command.args(arguments).env("LC_ALL", "C");
        command.env("HOMEBREW_NO_AUTO_UPDATE", "1");
        command.env("HOMEBREW_NO_ENV_HINTS", "1");
        let done = programs::run(&mut command, PATIENCE)
            .inspect_err(|e| tracing::warn!("can't run {}: {e}", program.display()))
            .ok()?;
        Some(Reply {
            is_ok: done.is_right(),
            text: done.text(),
        })
    }
}

/// What is known about a package that is there
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installed {
    pub version: String,
    pub bytes: u64,
}

/// Whether a package is there. `None` also if its package manager isn't.
pub fn installed(package: &Package, on: &dyn Programs) -> Option<Installed> {
    let name = package.name;
    let run = |program: &str, arguments: &[&str]| -> Option<Reply> {
        let reply = on.run(&on.find_system(program)?, arguments)?;
        reply.is_ok.then_some(reply)
    };
    match package.manager {
        Manager::Apt => {
            let format = "--showformat=${db:Status-Status}\\t${Version}\\t${Installed-Size}\\n";
            read_dpkg(&run("dpkg-query", &["-W", format, name])?.text)
        }
        Manager::Dnf | Manager::Zypper => {
            // Both use this, but have other names for some packages.
            on.find_system(package.manager.program())?;
            let format = "%{VERSION}\\t%{SIZE}\\n";
            read_rpm(&run("rpm", &["-q", "--qf", format, name])?.text)
        }
        Manager::Pacman => read_pacman(&run("pacman", &["-Qi", name])?.text),
        Manager::Apk => {
            // The other command also knows those that could be installed.
            run("apk", &["info", "-e", name])?;
            read_apk(name, &run("apk", &["info", "-s", name])?.text)
        }
        Manager::Brew => in_cellar(&cellar(&on.find("brew")?)?.join(name)),
        // What `nix profile` has is a link in there, but nobody says which package that is from.
        Manager::Nix => None,
    }
}

/// Such as `installed\t7:7.1.1-1\t2520`, with the size in KiB. There can be a line for each architecture.
fn read_dpkg(text: &str) -> Option<Installed> {
    text.lines().find_map(|line| {
        let mut parts = line.split('\t');
        (parts.next()? == "installed").then_some(())?;
        Some(Installed {
            version: plain_version(parts.next()?),
            bytes: parts.next()?.trim().parse::<u64>().unwrap_or(0) * 1024,
        })
    })
}

fn read_rpm(text: &str) -> Option<Installed> {
    let (version, size) = text.lines().next()?.split_once('\t')?;
    Some(Installed {
        version: plain_version(version),
        bytes: size.trim().parse().unwrap_or(0),
    })
}

/// `Version         : 1:0.40.0-3`
fn read_pacman(text: &str) -> Option<Installed> {
    Some(Installed {
        version: plain_version(field(text, "Version")?),
        bytes: field(text, "Installed Size").map_or(0, bytes_in),
    })
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim_end() == name).then(|| value.trim())
    })
}

/// `ffmpeg-6.1.1-r8 installed size:`, and then `2412 KiB`, or only a number in older versions
fn read_apk(name: &str, text: &str) -> Option<Installed> {
    let mut lines = text.lines();
    let title = lines.find_map(|l| l.strip_suffix(" installed size:"))?;
    let version = title.strip_prefix(name)?.strip_prefix('-')?;
    Some(Installed {
        version: plain_version(version),
        bytes: lines.next().map_or(0, bytes_in),
    })
}

/// `27.35 MiB`
fn bytes_in(text: &str) -> u64 {
    let (number, unit) = text.trim().split_once(' ').unwrap_or((text.trim(), "B"));
    let factor: f64 = match unit.trim() {
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (number.parse::<f64>().unwrap_or(0.0).max(0.0) * factor) as u64
}

/// `7.1.1` from `7:7.1.1-1ubuntu2`, `0.40.0` from `1:0.40.0-3` and `7.1` from `7.1_3`
fn plain_version(text: &str) -> String {
    let text = text.trim();
    let text = text.split_once(':').map_or(text, |(_, rest)| rest);
    let end = text.find(['-', '_', '+', '~']).unwrap_or(text.len());
    text[..end].to_owned()
}

/// Where Homebrew has its packages, from where it is itself: `/opt/homebrew/bin/brew`
fn cellar(brew: &Path) -> Option<PathBuf> {
    Some(brew.parent()?.parent()?.join("Cellar"))
}

/// There is a folder for each version.
fn in_cellar(folder: &Path) -> Option<Installed> {
    let versions = folder.read_dir().ok()?.flatten();
    let versions = versions.filter_map(|e| e.file_name().into_string().ok());
    let newest = versions.filter(|v| !v.starts_with('.')).max_by(|a, b| {
        // Not exactly right, but there is hardly ever more than one.
        a.len().cmp(&b.len()).then_with(|| a.cmp(b))
    })?;
    Some(Installed {
        version: plain_version(&newest),
        bytes: size_of(folder),
    })
}

/// How large something is with all that is in it. Links count for themselves.
pub fn size_of(path: &Path) -> u64 {
    let mut left = vec![path.to_owned()];
    let mut sum = 0;
    while let Some(path) = left.pop() {
        let Ok(found) = path.symlink_metadata() else {
            continue;
        };
        if found.is_dir() {
            let inside = path.read_dir().into_iter().flatten().flatten();
            left.extend(inside.map(|e| e.path()));
        } else {
            sum += found.len();
        }
    }
    sum
}

// -- Who needs it ----------------------------------------------------------------

/// Which other packages would no longer work without it. An error means that nobody knows, so it has to stay.
pub fn needed_by(package: &Package, on: &dyn Programs) -> Result<Vec<String>, String> {
    let manager = package.manager.program();
    let unknown = || {
        tr!(
            "Couldn’t check whether other software requires it: {manager} isn’t responding.",
            manager
        )
    };
    ask_needed_by(package, on).ok_or_else(unknown)
}

fn ask_needed_by(package: &Package, on: &dyn Programs) -> Option<Vec<String>> {
    let name = package.name;
    let run = |program: &str, arguments: &[&str]| on.run(&on.find_system(program)?, arguments);
    let fine = |reply: Reply| reply.is_ok.then_some(reply.text);
    let all = match package.manager {
        Manager::Apt => read_simulation(&fine(run("apt-get", &["-s", "remove", name])?)?)?,
        Manager::Dnf | Manager::Zypper => {
            // Others need what is in it, such as a library, more often than its name.
            let has = fine(run("rpm", &["-q", "--provides", name])?)?;
            let mut has: Vec<&str> = has.lines().filter_map(|l| l.split(' ').next()).collect();
            has.dedup();
            let mut arguments = vec!["-q", "--qf", "%{NAME}\\n", "--whatrequires"];
            arguments.extend(has);
            // It says for each if there is nobody, and that this is an error.
            read_requires(&run("rpm", &arguments)?.text)?
        }
        Manager::Pacman => {
            let text = fine(run("pacman", &["-Qi", name])?)?;
            let all = field(&text, "Required By")?.split_whitespace();
            all.filter(|n| *n != "None").map(str::to_owned).collect()
        }
        Manager::Apk => read_apk_needed(&fine(run("apk", &["info", "-r", name])?)?)?,
        Manager::Brew => {
            let reply = on.run(&on.find("brew")?, &["uses", "--installed", name])?;
            let words = fine(reply)?;
            words.split_whitespace().map(str::to_owned).collect()
        }
        Manager::Nix => return None,
    };
    let mut others: Vec<String> = all.into_iter().filter(|n| n != name).collect();
    others.sort();
    others.dedup();
    Some(others)
}

/// What `apt-get -s` would do: `Remv libmpv2 [0.37.0]`. It has to say at least that about the package itself.
fn read_simulation(text: &str) -> Option<Vec<String>> {
    let names = text.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let is_change = matches!(words.next()?, "Remv" | "Purg" | "Inst");
        let name = words.next()?.split(':').next()?;
        is_change.then(|| name.to_owned())
    });
    let names: Vec<String> = names.collect();
    (!names.is_empty()).then_some(names)
}

/// `mpv`, or `no package requires libmpv.so.2()(64bit)`
fn read_requires(text: &str) -> Option<Vec<String>> {
    if text.trim().is_empty() {
        return None;
    }
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|l| !l.is_empty() && !l.starts_with("no package "));
    Some(lines.map(str::to_owned).collect())
}

/// `ffmpeg-6.1.1-r8 is required by:`, and then a line for each, such as `mpv-0.37.0-r0`
fn read_apk_needed(text: &str) -> Option<Vec<String>> {
    let mut lines = text.lines();
    lines.find(|l| l.ends_with(" is required by:"))?;
    let all = lines.map(str::trim).take_while(|l| !l.is_empty());
    let name = |full: &str| {
        let mut parts = full.rsplitn(3, '-');
        let is_release = parts.next().is_some_and(|r| r.starts_with('r'));
        let name = parts.nth(1).filter(|_| is_release);
        name.unwrap_or(full).to_owned()
    };
    Some(all.map(name).collect())
}

// -- Removing --------------------------------------------------------------------

/// What removes exactly this package, and refuses if others need it. `None` if nothing here can do that.
pub fn removal(package: &Package, on: &dyn Programs) -> Option<Command> {
    let root = |program: &str, arguments: &[&str]| {
        let program = on.find_system(program)?;
        let mut command = Command::new(on.find_system("pkexec")?);
        // Without this, it would ask in the terminal that this was started from.
        command.arg("--disable-internal-agent").arg(program);
        command.args(arguments).arg(package.name);
        Some(command)
    };
    match package.manager {
        Manager::Apt => root("dpkg", &["--remove"]),
        Manager::Dnf | Manager::Zypper => root("rpm", &["-e"]),
        Manager::Pacman => root("pacman", &["-R", "--noconfirm"]),
        Manager::Apk => root("apk", &["del"]),
        Manager::Brew => {
            let mut command = Command::new(on.find("brew")?);
            command.args(["uninstall", "--formula", package.name]);
            command.env("HOMEBREW_NO_ENV_HINTS", "1");
            // The question was only about this one.
            command.env("HOMEBREW_NO_AUTOREMOVE", "1");
            Some(command)
        }
        Manager::Nix => None,
    }
}

/// The same for someone to type
pub fn typed(package: &Package) -> String {
    let start = match package.manager {
        Manager::Apt => "sudo apt remove",
        Manager::Dnf => "sudo dnf remove",
        Manager::Pacman => "sudo pacman -R",
        Manager::Zypper => "sudo zypper remove",
        Manager::Apk => "sudo apk del",
        Manager::Brew => "brew uninstall",
        Manager::Nix => "nix profile remove",
    };
    format!("{start} {}", package.name)
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A computer with these programs of the system, and what they say
    #[derive(Default)]
    pub struct Invented {
        pub programs: Vec<&'static str>,
        pub says: HashMap<String, (bool, &'static str)>,
    }

    impl Invented {
        pub fn new(programs: &[&'static str], says: &[(&str, bool, &'static str)]) -> Self {
            let says = says.iter().map(|(c, ok, t)| ((*c).to_owned(), (*ok, *t)));
            Self {
                programs: programs.to_vec(),
                says: says.collect(),
            }
        }
    }

    impl Programs for Invented {
        fn find(&self, name: &str) -> Option<PathBuf> {
            self.find_system(name)
        }

        fn find_system(&self, name: &str) -> Option<PathBuf> {
            let is_there = self.programs.contains(&name);
            is_there.then(|| Path::new("/usr/bin").join(name))
        }

        fn run(&self, program: &Path, arguments: &[&str]) -> Option<Reply> {
            let name = program.file_name()?.to_str()?;
            let line = format!("{name} {}", arguments.join(" "));
            let (is_ok, text) = *self.says.get(&line)?;
            Some(Reply {
                is_ok,
                text: text.to_owned(),
            })
        }
    }

    fn package(manager: Manager) -> Package {
        Package::new(manager, "ffmpeg")
    }

    fn found(version: &str, bytes: u64) -> Option<Installed> {
        let version = version.to_owned();
        Some(Installed { version, bytes })
    }

    #[test]
    fn what_is_installed() {
        assert_eq!(
            read_dpkg("installed\t7:7.1.1-1ubuntu2\t2520\n"),
            found("7.1.1", 2520 * 1024)
        );
        assert_eq!(read_dpkg("config-files\t7:7.1.1-1\t2520\n"), None);
        assert_eq!(read_rpm("7.1.1\t2453120\n"), found("7.1.1", 2453120));
        let pacman = "Name            : ffmpeg\nVersion         : 2:7.1-3\nURL             : https://ffmpeg.org/\n\
                      Required By     : firefox  mpv\nInstalled Size  : 27.50 MiB\n";
        assert_eq!(read_pacman(pacman), found("7.1", 28835840));
        let apk = "ffmpeg-6.1.1-r8 installed size:\n2412 KiB\n\n";
        assert_eq!(read_apk("ffmpeg", apk), found("6.1.1", 2412 * 1024));
        assert_eq!(
            read_apk("ffmpeg", "ffmpeg-4.4-r0 installed size:\n5\n"),
            found("4.4", 5)
        );

        let on = Invented::new(
            &["rpm", "dnf"],
            &[(
                "rpm -q --qf %{VERSION}\\t%{SIZE}\\n ffmpeg",
                true,
                "7.0\t10\n",
            )],
        );
        assert_eq!(installed(&package(Manager::Dnf), &on), found("7.0", 10));
        assert_eq!(installed(&package(Manager::Zypper), &on), None);
        assert_eq!(installed(&package(Manager::Apt), &on), None);
    }

    #[test]
    fn in_the_cellar() {
        let folder = std::env::temp_dir().join(format!("byo-cellar-{}", std::process::id()));
        let version = folder.join("Cellar/ffmpeg/7.1_3");
        std::fs::create_dir_all(&version).unwrap();
        std::fs::write(version.join("ffmpeg"), [0; 100]).unwrap();
        let brew = folder.join("bin/brew");
        let ffmpeg = cellar(&brew).unwrap().join("ffmpeg");
        assert_eq!(in_cellar(&ffmpeg), found("7.1", 100));
        assert_eq!(in_cellar(&folder.join("Cellar/mpv")), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn who_needs_it() {
        let apt = |text: &'static str| {
            let says = [("apt-get -s remove ffmpeg", true, text)];
            needed_by(&package(Manager::Apt), &Invented::new(&["apt-get"], &says))
        };
        let only = "NOTE: This is only a simulation!\nRemv ffmpeg [7:6.1.1]\n";
        assert_eq!(apt(only), Ok(vec![]));
        let more = "Remv shotcut [23.0]\nRemv ffmpeg:amd64 [7:6.1.1] [shotcut:amd64 ]\n";
        assert_eq!(apt(more), Ok(vec!["shotcut".into()]));
        // It has to say so.
        assert!(apt("").is_err());

        let rpm = |says: &'static str| {
            let provides = "ffmpeg = 7.1\nlibx.so.1()(64bit)\n";
            let query = "rpm -q --qf %{NAME}\\n --whatrequires ffmpeg libx.so.1()(64bit)";
            let says = [
                ("rpm -q --provides ffmpeg", true, provides),
                (query, false, says),
            ];
            needed_by(&package(Manager::Dnf), &Invented::new(&["rpm"], &says))
        };
        let nobody = "no package requires ffmpeg\nno package requires libx.so.1()(64bit)\n";
        assert_eq!(rpm(nobody), Ok(vec![]));
        let some = "no package requires ffmpeg\nmpv\nffmpeg\nmpv\n";
        assert_eq!(rpm(some), Ok(vec!["mpv".into()]));
        assert!(rpm("").is_err());

        let pacman = |text: &'static str| {
            let says = [("pacman -Qi ffmpeg", true, text)];
            needed_by(
                &package(Manager::Pacman),
                &Invented::new(&["pacman"], &says),
            )
        };
        assert_eq!(pacman("Required By     : None\n"), Ok(vec![]));
        assert_eq!(
            pacman("Required By     : mpv  firefox\n"),
            Ok(vec!["firefox".into(), "mpv".into()])
        );
        assert!(pacman("error").is_err());

        let apk = "ffmpeg-6.1.1-r8 is required by:\nmpv-libs-0.37.0-r0\n\n";
        assert_eq!(read_apk_needed(apk), Some(vec!["mpv-libs".into()]));
        assert_eq!(
            read_apk_needed("ffmpeg-6-r8 is required by:\n\n"),
            Some(vec![])
        );

        let brew = |is_ok, text: &'static str| {
            let says = [("brew uses --installed ffmpeg", is_ok, text)];
            needed_by(&package(Manager::Brew), &Invented::new(&["brew"], &says))
        };
        assert_eq!(brew(true, ""), Ok(vec![]));
        assert_eq!(
            brew(true, "mpv\nyt-dlp\n"),
            Ok(vec!["mpv".into(), "yt-dlp".into()])
        );
        assert!(brew(false, "").is_err());
    }

    #[test]
    fn how_it_is_removed() {
        let on = Invented::new(&["pkexec", "dpkg", "rpm", "brew"], &[]);
        let line = |manager| {
            let command = removal(&package(manager), &on)?;
            let all = std::iter::once(command.get_program()).chain(command.get_args());
            let all: Vec<_> = all.map(|a| a.to_str().unwrap().to_owned()).collect();
            Some(all.join(" "))
        };
        let apt = "/usr/bin/pkexec --disable-internal-agent /usr/bin/dpkg --remove ffmpeg";
        assert_eq!(line(Manager::Apt).unwrap(), apt);
        let dnf = "/usr/bin/pkexec --disable-internal-agent /usr/bin/rpm -e ffmpeg";
        assert_eq!(line(Manager::Dnf).unwrap(), dnf);
        assert_eq!(
            line(Manager::Brew).unwrap(),
            "/usr/bin/brew uninstall --formula ffmpeg"
        );
        assert_eq!(line(Manager::Pacman), None);
        let without = Invented::new(&["dpkg"], &[]);
        assert!(removal(&package(Manager::Apt), &without).is_none());
        // Nothing is ever removed that others need.
        for manager in Manager::ALL {
            let command = line(manager).unwrap_or_default();
            assert!(!command.contains("nodeps") && !command.contains("force"));
        }
    }
}
