//! Who can use this computer, and with which desktops.

use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub user: String,
    /// What they are called
    pub name: String,
    pub home: PathBuf,
}

/// From a line of `/etc/passwd`
fn parse(line: &str) -> Option<(u32, Person, &str)> {
    let parts: Vec<&str> = line.split(':').collect();
    let [user, _, id, _, about, home, shell] = parts[..] else {
        return None;
    };
    let name = about.split(',').next().unwrap_or_default().trim();
    let person = Person {
        user: user.to_owned(),
        name: if name.is_empty() { user } else { name }.to_owned(),
        home: home.into(),
    };
    Some((id.parse().ok()?, person, shell))
}

/// Everyone who isn't there for a service
pub fn all(passwd: &str) -> Vec<Person> {
    let lines = passwd.lines().filter_map(parse);
    let real = lines.filter(|(id, _, shell)| {
        let can_log_in = !["nologin", "false"].iter().any(|s| shell.ends_with(s));
        (1000..60000).contains(id) && can_log_in
    });
    let mut all: Vec<Person> = real.map(|(_, person, _)| person).collect();
    all.sort_by_key(|p| p.name.to_lowercase());
    all
}

/// Whoever this program belongs to. That can also be someone who isn't in `/etc/passwd`.
pub fn me() -> Option<Person> {
    // SAFETY: nothing else here asks for users, and the texts are copied at once.
    unsafe {
        let entry = libc::getpwuid(libc::getuid()).as_ref()?;
        let text = |text: *const libc::c_char| match text.is_null() {
            true => String::new(),
            false => CStr::from_ptr(text).to_string_lossy().into_owned(),
        };
        let line = [
            text(entry.pw_name),
            text(entry.pw_gecos),
            text(entry.pw_dir),
        ];
        let [user, about, home] = line;
        parse(&format!("{user}:x:0:0:{}:{home}:", about.replace(':', " ")))
            .map(|(_, person, _)| person)
    }
}

impl Person {
    /// The picture that they have chosen
    pub fn picture(&self) -> Option<PathBuf> {
        let accounts = Path::new("/var/lib/AccountsService/icons").join(&self.user);
        let all = [
            self.home.join(".face"),
            self.home.join(".face.icon"),
            accounts,
        ];
        all.into_iter().find(|p| p.is_file())
    }

    pub fn initials(&self) -> String {
        let words = self
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()));
        let all: Vec<char> = words.collect();
        let some = match all[..] {
            [] => vec!['?'],
            [one] => vec![one],
            [first, .., last] => vec![first, last],
        };
        some.into_iter().flat_map(char::to_uppercase).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub command: Vec<String>,
    /// For `XDG_CURRENT_DESKTOP`
    desktops: String,
}

impl Session {
    fn parse(id: &str, text: &str) -> Option<Self> {
        let main = text
            .split("\n[")
            .find(|part| part.trim_start_matches('[').starts_with("Desktop Entry]"))?;
        let get = |name: &str| {
            main.lines()
                .find_map(|l| l.strip_prefix(name)?.trim_start().strip_prefix('='))
                .map(str::trim)
        };
        let is_hidden = ["Hidden", "NoDisplay"]
            .iter()
            .any(|n| get(n) == Some("true"));
        let command: Vec<String> = get("Exec")?
            .split_whitespace()
            .filter(|w| !w.starts_with('%'))
            .map(str::to_owned)
            .collect();
        (!is_hidden && !command.is_empty()).then(|| Self {
            id: id.to_owned(),
            name: get("Name").unwrap_or(id).to_owned(),
            command,
            desktops: get("DesktopNames")
                .unwrap_or_default()
                .trim_end_matches(';')
                .replace(';', ":"),
        })
    }

    /// What programs in it should know
    pub fn environment(&self) -> Vec<String> {
        let mut all = vec![
            "XDG_SESSION_TYPE=wayland".to_owned(),
            format!("XDG_SESSION_DESKTOP={}", self.id),
        ];
        if !self.desktops.is_empty() {
            all.push(format!("XDG_CURRENT_DESKTOP={}", self.desktops));
        }
        all
    }
}

/// Those that are installed. Ours is the first.
pub fn sessions(folders: &[PathBuf]) -> Vec<Session> {
    let mut all: Vec<Session> = Vec::new();
    for file in folders
        .iter()
        .filter_map(|f| fs::read_dir(f).ok())
        .flatten()
        .flatten()
    {
        let path = file.path();
        let Some(id) = path
            .file_name()
            .and_then(|n| n.to_str()?.strip_suffix(".desktop"))
        else {
            continue;
        };
        let session = fs::read_to_string(&path)
            .ok()
            .and_then(|text| Session::parse(id, &text));
        if let Some(session) = session.filter(|s| all.iter().all(|a| a.id != s.id)) {
            all.push(session);
        }
    }
    all.sort_by_key(|s| (s.id != "byo-os", s.name.to_lowercase()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_can_log_in() {
        let passwd = "root:x:0:0:root:/root:/bin/bash
ben:x:1001:1001::/home/ben:/bin/zsh
ada:x:1000:1000:Ada Lovelace,,,:/home/ada:/bin/bash
www:x:1002:1002::/srv:/usr/sbin/nologin
nobody:x:65534:65534:nobody:/:/bin/sh
broken";
        let all = all(passwd);
        let names: Vec<_> = all.iter().map(|p| (&*p.name, p.initials())).collect();
        assert_eq!(names, [("Ada Lovelace", "AL".into()), ("ben", "B".into())]);
        assert!(me().is_some());
    }

    #[test]
    fn what_can_be_started() {
        let text = "[Desktop Entry]\nName=Other\nName[de]=Anderes\nExec=other --session %U\nDesktopNames=Other;GNOME;\n\n[Desktop Action x]\nExec=no";
        let session = Session::parse("other", text).unwrap();
        assert_eq!(
            (&*session.name, session.command.join(" ")),
            ("Other", "other --session".into())
        );
        assert!(
            session
                .environment()
                .contains(&"XDG_CURRENT_DESKTOP=Other:GNOME".into())
        );
        assert!(Session::parse("x", "[Desktop Entry]\nExec=x\nHidden=true").is_none());
        assert!(Session::parse("x", "").is_none());
    }
}
