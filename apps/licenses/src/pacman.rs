//! What pacman has written about a package, in `/var/lib/pacman/local/<package>/desc`.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installed {
    pub name: String,
    pub version: String,
    pub license: String,
    pub homepage: String,
    pub summary: String,
}

/// The lines of a field. Its name is between percent signs, and there is an empty line at the end.
fn field<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("%{name}%");
    let after = text.lines().skip_while(|l| *l != head);
    after.skip(1).take_while(|l| !l.is_empty()).collect()
}

pub fn desc(text: &str) -> Option<Installed> {
    let first = |name: &str| {
        let lines = field(text, name);
        lines.first().copied().unwrap_or_default().to_owned()
    };
    // `custom:OFL` has its text in the package.
    let licenses = field(text, "LICENSE").into_iter();
    let licenses = licenses.map(|l| l.strip_prefix("custom:").unwrap_or(l).trim());
    let licenses: Vec<_> = licenses.filter(|l| !l.is_empty()).collect();
    let license = match &licenses[..] {
        [only] => (*only).to_owned(),
        all => {
            let all = all.iter().map(|l| match l.contains(" OR ") {
                true => format!("({l})"),
                false => (*l).to_owned(),
            });
            all.collect::<Vec<_>>().join(" AND ")
        }
    };
    let found = Installed {
        name: first("NAME"),
        version: first("VERSION"),
        license,
        homepage: first("URL"),
        summary: first("DESC"),
    };
    (!found.name.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package() {
        let text = "%NAME%\nbash\n\n%VERSION%\n5.2-1\n\n%DESC%\nThe shell\n\n\
                    %URL%\nhttps://example.org/bash\n\n%LICENSE%\nGPL-3.0-or-later\ncustom:OFL\n\n%SIZE%\n1\n";
        let found = desc(text).unwrap();
        assert_eq!(found.name, "bash");
        assert_eq!(found.version, "5.2-1");
        assert_eq!(found.license, "GPL-3.0-or-later AND OFL");
        assert_eq!(found.homepage, "https://example.org/bash");
        assert_eq!(found.summary, "The shell");
        let license = |l: &str| {
            desc(&format!("%NAME%\na\n\n%LICENSE%\n{l}\n"))
                .unwrap()
                .license
        };
        assert_eq!(license("MIT OR Apache-2.0"), "MIT OR Apache-2.0");
        assert_eq!(license("A OR B\nC"), "(A OR B) AND C");
        assert_eq!(license(""), "");
        assert_eq!(desc("%VERSION%\n1\n"), None);
    }
}
