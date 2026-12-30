//! Icon lookup independent of the host filesystem and renderer.
use byo_kit::{same_icons, types};

mod tint;
pub use tint::Tint;

/// Names after that aren't looked for.
const MOST_NAMES: usize = 16;

/// The names without those that can't be right
pub fn names_of(text: &str) -> Vec<String> {
    let names = text.split_whitespace().take(MOST_NAMES);
    names.map(str::to_owned).collect()
}

/// Expand a request to catalogue keys. A file path is used only to infer its
/// type, never as a URL. Installed applications can supply their own fd: key.
pub fn candidates(text: &str, path: Option<&str>) -> Vec<String> {
    let mut result = Vec::new();
    let mut push = |key: String| {
        if !result.contains(&key) {
            result.push(key);
        }
    };
    let mut names = names_of(text);
    if let Some(path) = path {
        let kind = if path.ends_with('/') {
            types::FOLDER
        } else {
            types::by_name(path.rsplit('/').next().unwrap_or_default())
                .unwrap_or("application/octet-stream")
        };
        names.push(format!("mime:{kind}"));
    }
    for name in names {
        if let Some(kind) = name.strip_prefix("mime:") {
            for icon in types::icons_of(kind) {
                push(format!("fd:{icon}"));
            }
        } else if name.starts_with("emoji:") {
            push(name);
            break;
        } else if name.starts_with("sf:") {
            push(name.clone());
            for other in same_icons::of(&name) {
                push(other);
            }
        } else {
            let app = name.strip_prefix("app:").map(|id| id.replace('_', "."));
            let bare = !name.contains(':');
            let Some(key) = app
                .as_deref()
                .or_else(|| name.strip_prefix("fd:"))
                .or_else(|| bare.then_some(name.as_str()))
            else {
                continue;
            };
            if key.len() > 255 || key.contains('/') || key.starts_with('.') {
                continue;
            }
            for theme_name in same_icons::theme_names(key) {
                let full = format!("fd:{theme_name}");
                push(full.clone());
                for other in same_icons::of(&full) {
                    push(other);
                }
            }
            if bare {
                push(format!("sf:{key}"));
            }
        }
    }
    if path.is_some() {
        push("fd:text-x-generic".into());
    }
    result
}

/// Types known without asking a host for its installed MIME database.
pub fn mime_names() -> Vec<&'static str> {
    let mut kinds = types::all();
    kinds.push(types::FOLDER);
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_order() {
        assert_eq!(
            candidates("fd:go-previous emoji:🦆 sf:trash", None)[..3],
            ["fd:go-previous", "sf:chevron.left", "sf:arrow.left"]
        );
        assert!(
            candidates("app:org_byo_CharacterMap", None)
                .contains(&"fd:accessories-character-map".into())
        );
        assert_eq!(
            candidates("", Some("/private/Photo.PNG"))[0],
            "fd:image-png"
        );
        assert_eq!(
            candidates("mime:inode/directory;role=music", None)[0],
            "fd:folder-music"
        );
        assert_eq!(names_of(&"x ".repeat(20)).len(), 16);
    }
}
