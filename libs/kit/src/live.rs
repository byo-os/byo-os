//! Whether this is a system that someone only tries, from a disc or stick, and what it is called. See `distro/LIVE.md`.

use std::sync::LazyLock;

/// Nothing stays after a restart, and nobody has a password. `byo-session` says so.
pub fn is_live() -> bool {
    static LIVE: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("BYO_LIVE").is_some_and(|v| v == "1"));
    *LIVE
}

/// What the whole system is called, such as “BYO/OS”. Whoever makes one of their own can have another name for it.
pub fn system_name() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| {
        let read = |path| std::fs::read_to_string(path).ok();
        let about = read("/etc/os-release").or_else(|| read("/usr/lib/os-release"));
        about
            .and_then(|about| name_in(&about))
            .unwrap_or_else(|| "BYO/OS".to_owned())
    });
    &NAME
}

/// The `NAME` in `os-release`
fn name_in(about: &str) -> Option<String> {
    let line = about.lines().find_map(|l| l.strip_prefix("NAME="))?;
    let name = line.trim().trim_matches(['"', '\'']);
    (!name.is_empty()).then(|| crate::plain::line(name, 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let about = "PRETTY_NAME=\"BYO/OS 26.04\"\nNAME=\"BYO/OS\"\nID=byo-os\n";
        assert_eq!(name_in(about).as_deref(), Some("BYO/OS"));
        assert_eq!(name_in("NAME=Arch\n").as_deref(), Some("Arch"));
        assert_eq!(name_in("NAME=\"\"\n"), None);
        assert_eq!(name_in(""), None);
    }
}
