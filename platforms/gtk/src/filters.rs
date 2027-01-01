//! The `filters` of a dialog for files, such as `Notes:*.md *.txt;All files:*`

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub name: String,
    pub patterns: Vec<String>,
}

pub fn parse(text: &str) -> Vec<Filter> {
    let all = text.split(';').filter_map(|f| f.split_once(':'));
    let filter = |(name, patterns): (&str, &str)| Filter {
        name: name.trim().to_owned(),
        patterns: patterns
            .split([' ', ','])
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    all.map(filter).collect()
}

/// What files end with that a pattern such as `*.md` is for, without the point
pub fn ending(pattern: &str) -> Option<&str> {
    let ending = pattern.strip_prefix("*.")?;
    (!ending.is_empty() && !ending.contains(['*', '?', '['])).then_some(ending)
}

impl Filter {
    /// The name with the first ending, if it has none of them yet
    pub fn complete(&self, name: &str) -> Option<String> {
        if self.patterns.iter().any(|p| p == "*" || p == "*.*") {
            return None;
        }
        let lower = name.to_lowercase();
        let has = |ending: &str| lower.ends_with(&format!(".{}", ending.to_lowercase()));
        let mut endings = self.patterns.iter().filter_map(|p| ending(p));
        let first = endings.clone().next()?;
        (!endings.any(has)).then(|| format!("{name}.{first}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let all = parse("Notes: *.md *.txt; All files:*;nothing");
        let names: Vec<_> = all.iter().map(|f| &*f.name).collect();
        assert_eq!(names, ["Notes", "All files"]);
        assert_eq!(all[0].patterns, ["*.md", "*.txt"]);
        assert!(parse("").is_empty());
    }

    #[test]
    fn endings() {
        assert_eq!(ending("*.tar.gz"), Some("tar.gz"));
        for other in ["*", "*.", "*.*", "*.htm?", "Makefile"] {
            assert_eq!(ending(other), None, "{other}");
        }
        let all = parse("Notes:*.md *.txt;All:*;Both:*.md *;Makefiles:Makefile");
        assert_eq!(all[0].complete("a").as_deref(), Some("a.md"));
        assert_eq!(all[0].complete("a.png").as_deref(), Some("a.png.md"));
        assert_eq!(all[0].complete("a.TXT"), None);
        assert!(all[1..].iter().all(|f| f.complete("a").is_none()));
    }
}
