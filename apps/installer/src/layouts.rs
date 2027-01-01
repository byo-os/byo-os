//! Layouts of keyboards, from the list that all Linux systems have.

use std::sync::OnceLock;

const FOLDERS: [&str; 2] = [
    "/usr/share/X11/xkb/rules",
    "/run/current-system/sw/share/X11/xkb/rules",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// `de`, or `de(nodeadkeys)` for a variant
    pub id: String,
    pub name: String,
}

pub fn all() -> &'static [Layout] {
    static ALL: OnceLock<Vec<Layout>> = OnceLock::new();
    ALL.get_or_init(|| {
        // Programs of Nix have this one in another folder.
        let own = std::env::var("XKB_CONFIG_ROOT").map(|root| format!("{root}/rules"));
        let folders = own.into_iter().chain(FOLDERS.map(str::to_owned));
        let mut texts =
            folders.filter_map(|f| std::fs::read_to_string(format!("{f}/evdev.lst")).ok());
        read(&texts.next().unwrap_or_default())
    })
}

/// Lines such as `  de   German`, and for variants `  nodeadkeys   de: German (no dead keys)`
fn read(text: &str) -> Vec<Layout> {
    let mut all = Vec::new();
    let mut part = "";
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("! ") {
            part = name.trim();
            continue;
        }
        let Some((id, name)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let name = name.trim();
        let (id, name) = match part {
            "layout" if id != "custom" => (id.to_owned(), name),
            "variant" => match name.split_once(": ") {
                Some((layout, name)) => (format!("{layout}({id})"), name),
                None => continue,
            },
            _ => continue,
        };
        let name = name.to_owned();
        all.push(Layout { id, name });
    }
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// What this session has, which `byo-session` says to the program that shows our compositor
pub fn current() -> String {
    let of = |name| std::env::var(name).unwrap_or_default();
    match (
        of("XKB_DEFAULT_LAYOUT").as_str(),
        of("XKB_DEFAULT_VARIANT").as_str(),
    ) {
        ("", _) => "us".to_owned(),
        (layout, "") => layout.to_owned(),
        (layout, variant) => format!("{layout}({variant})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list() {
        let text = "! model\n  pc105  Generic\n\n! layout\n  us   English (US)\n  de   German\n  custom   A user-defined\n\
                    ! variant\n  nodeadkeys   de: German (no dead keys)\n! option\n  grp   Switching\n";
        let all = read(text);
        let ids: Vec<&str> = all.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["us", "de", "de(nodeadkeys)"]);
        assert_eq!(all[2].name, "German (no dead keys)");
    }
}
