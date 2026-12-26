//! What apk has written about packages, in `/lib/apk/db/installed`.

use crate::pacman::Installed;

/// Packages have an empty line between them, and lines with a letter for what they say.
pub fn installed(text: &str) -> Vec<Installed> {
    let all = text.split("\n\n").map(|part| {
        let field = |name: &str| {
            let found = part.lines().find_map(|l| l.strip_prefix(name));
            found.unwrap_or_default().trim().to_owned()
        };
        Installed {
            name: field("P:"),
            version: field("V:"),
            license: field("L:"),
            homepage: field("U:"),
            summary: field("T:"),
        }
    });
    all.filter(|p| !p.name.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages() {
        let text = "C:Q1x=\nP:musl\nV:1.2.5-r0\nT:the C library\nU:https://example.org/musl\nL:MIT\nF:lib\nR:x\n\n\
                    C:Q2x=\nP:zlib\nV:1.3-r2\nL:Zlib\n\n";
        let all = installed(text);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "musl");
        assert_eq!(all[0].version, "1.2.5-r0");
        assert_eq!(all[0].license, "MIT");
        assert_eq!(all[0].homepage, "https://example.org/musl");
        assert_eq!(all[1].summary, "");
    }
}
