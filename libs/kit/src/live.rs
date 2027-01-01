//! Whether this is a system that someone only tries, from a disc or stick, and what it is called. See `distro/LIVE.md`.

use std::path::PathBuf;
use std::sync::LazyLock;

use crate::tr;

/// Nothing stays after a restart, and nobody has a password. `byo-session` says so.
pub fn is_live() -> bool {
    static LIVE: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("BYO_LIVE").is_some_and(|v| v == "1"));
    *LIVE
}

/// What the whole system is called, such as “BYO/OS”. Whoever makes one of their own can have another name for it.
pub fn system_name() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| {
        let name = about().and_then(|about| value(&about, "NAME"));
        name.unwrap_or_else(|| "BYO/OS".to_owned())
    });
    &NAME
}

/// Which version of it this is, and what it is based on, such as “Version 0.1, based on Ubuntu 26.04 LTS”. Nothing if it isn't
/// based on anything else.
pub fn system_base() -> Option<String> {
    based_on(&about()?)
}

fn based_on(about: &str) -> Option<String> {
    let base = value(about, "BYO_BASE")?;
    Some(
        match value(about, "BYO_VERSION").or_else(|| value(about, "VERSION")) {
            Some(version) => tr!("Version {version}, based on {base}", version, base),
            None => tr!("Based on {base}", base),
        },
    )
}

/// A picture of the logo of the whole system, if whoever made it has said which one that is
pub fn system_logo() -> Option<PathBuf> {
    let name = value(&about()?, "LOGO")?;
    // It is a name, and not a path.
    if name.contains('/') {
        return None;
    }
    let folders = crate::folders::shared("XDG_DATA_DIRS", "/usr/local/share:/usr/share");
    let mut files = folders
        .into_iter()
        .map(|f| f.join(format!("pixmaps/{name}.png")));
    files.find(|f| f.is_file())
}

fn about() -> Option<String> {
    let read = |path| std::fs::read_to_string(path).ok();
    read("/etc/os-release").or_else(|| read("/usr/lib/os-release"))
}

/// What has this name in `os-release`
fn value(about: &str, name: &str) -> Option<String> {
    let value = |line: &str| Some(line.strip_prefix(name)?.strip_prefix('=')?.to_owned());
    let value = about.lines().find_map(value)?;
    let value = value.trim().trim_matches(['"', '\'']);
    (!value.is_empty()).then(|| crate::plain::line(value, 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let about = "PRETTY_NAME=\"BYO/OS 26.04\"\nNAME=\"BYO/OS\"\nID=byo-os\nLOGO=byo-os-logo\n";
        assert_eq!(value(about, "NAME").as_deref(), Some("BYO/OS"));
        assert_eq!(value(about, "LOGO").as_deref(), Some("byo-os-logo"));
        assert_eq!(value("NAME=Arch\n", "NAME").as_deref(), Some("Arch"));
        assert_eq!(value("NAME=\"\"\n", "NAME"), None);
        assert_eq!(value("", "NAME"), None);
        let base = "VERSION=\"0.1\"\nBYO_BASE=\"Ubuntu 26.04 LTS\"\n";
        let text = "Version 0.1, based on Ubuntu 26.04 LTS";
        assert_eq!(based_on(base).as_deref(), Some(text));
        assert_eq!(
            based_on("BYO_BASE=Arch\n").as_deref(),
            Some("Based on Arch")
        );
        assert_eq!(based_on(about), None);
    }
}
