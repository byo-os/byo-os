//! License expressions such as `MIT OR (Apache-2.0 AND BSD-3-Clause)`, and which kind a license is.

use byo_kit::tr;
/// How deep parentheses can be
const DEEPEST: usize = 32;

/// What a license wants from those who use something. Those further down want more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    PublicDomain,
    Permissive,
    Weak,
    Copyleft,
    Other,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Permissive,
        Self::Weak,
        Self::Copyleft,
        Self::PublicDomain,
        Self::Other,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::PublicDomain => "public",
            Self::Permissive => "permissive",
            Self::Weak => "weak",
            Self::Copyleft => "copyleft",
            Self::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PublicDomain => tr!("Public domain"),
            // Translators: A kind of software licenses that allow almost everything
            Self::Permissive => tr!("Permissive"),
            Self::Weak => tr!("Weak copyleft"),
            Self::Copyleft => tr!("Strong copyleft"),
            Self::Other => tr!("Other"),
        }
    }

    /// What that means, in a few words
    pub fn note(self) -> &'static str {
        match self {
            Self::PublicDomain => tr!("No conditions"),
            Self::Permissive => tr!("Few conditions, such as keeping notices"),
            Self::Weak => tr!("Changes must stay open source"),
            Self::Copyleft => tr!("Works that include it must stay open source"),
            Self::Other => tr!("Unknown or custom terms"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    /// With an exception, if there is one: `Apache-2.0 WITH LLVM-exception`
    Id(String),
    All(Vec<Self>),
    Any(Vec<Self>),
}

struct Parser<'a> {
    words: std::iter::Peekable<std::vec::IntoIter<&'a str>>,
    depth: usize,
}

impl Parser<'_> {
    fn takes(&mut self, word: &str) -> bool {
        self.words
            .next_if(|w| w.eq_ignore_ascii_case(word))
            .is_some()
    }

    fn any(&mut self) -> Option<Expression> {
        let mut parts = vec![self.all()?];
        while self.takes("OR") {
            parts.push(self.all()?);
        }
        one_or(parts, Expression::Any)
    }

    fn all(&mut self) -> Option<Expression> {
        let mut parts = vec![self.one()?];
        while self.takes("AND") {
            parts.push(self.one()?);
        }
        one_or(parts, Expression::All)
    }

    fn one(&mut self) -> Option<Expression> {
        if self.takes("(") {
            self.depth += 1;
            if self.depth > DEEPEST {
                return None;
            }
            let inside = self.any()?;
            self.depth -= 1;
            return self.takes(")").then_some(inside);
        }
        let id = canonical(self.id()?);
        if !self.takes("WITH") {
            return Some(Expression::Id(id));
        }
        let exception = self.id()?;
        Some(Expression::Id(format!("{id} WITH {exception}")))
    }

    fn id(&mut self) -> Option<&str> {
        let is_id = |w: &&str| {
            let is_word = ["AND", "OR", "WITH"]
                .iter()
                .any(|o| w.eq_ignore_ascii_case(o));
            !is_word && !w.contains(['(', ')'])
        };
        self.words.next_if(is_id)
    }
}

fn one_or(
    mut parts: Vec<Expression>,
    many: impl FnOnce(Vec<Expression>) -> Expression,
) -> Option<Expression> {
    match parts.len() {
        1 => parts.pop(),
        _ => Some(many(parts)),
    }
}

/// `None` if it isn't one. A slash means "or", as it did in old versions of cargo.
pub fn parse(text: &str) -> Option<Expression> {
    let spaced = text
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let words: Vec<_> = spaced.split_whitespace().collect();
    let mut parser = Parser {
        words: words.into_iter().peekable(),
        depth: 0,
    };
    let all = parser.any()?;
    parser.words.next().is_none().then_some(all)
}

/// An expression as one writes it now: `MIT OR Apache-2.0` for `MIT/Apache-2.0`
pub fn written(text: &str) -> String {
    let new = text.replace('/', " OR ");
    let new = new.split_whitespace().collect::<Vec<_>>().join(" ");
    match parse(&new) {
        Some(_) => new,
        None => text.trim().to_owned(),
    }
}

/// Those of GNU were written in another way before.
fn canonical(id: &str) -> String {
    let is_gnu = ["GPL-", "LGPL-", "AGPL-", "GFDL-"]
        .iter()
        .any(|s| id.starts_with(s));
    if !is_gnu || id.ends_with("-only") || id.ends_with("-or-later") {
        return id.to_owned();
    }
    let (version, end) = match id.strip_suffix('+') {
        Some(version) => (version, "or-later"),
        None => (id, "only"),
    };
    // `GPL-2` is `GPL-2.0`.
    let zero = if version.contains('.') { "" } else { ".0" };
    format!("{version}{zero}-{end}")
}

impl Expression {
    /// All licenses in it, each once
    pub fn ids(&self) -> Vec<String> {
        let mut all = Vec::new();
        self.add_ids(&mut all);
        all
    }

    fn add_ids(&self, all: &mut Vec<String>) {
        match self {
            Self::Id(id) if !all.contains(id) => all.push(id.clone()),
            Self::Id(_) => {}
            Self::All(parts) | Self::Any(parts) => parts.iter().for_each(|p| p.add_ids(all)),
        }
    }

    /// One can choose among those with "or", so the one that wants the least counts. All of those with "and" count, so it
    /// is the one that wants the most. What nobody knows only counts if there is nothing else.
    pub fn kind(&self) -> Kind {
        match self {
            Self::Id(id) => kind_of(id),
            Self::Any(parts) => parts.iter().map(Self::kind).min().unwrap_or(Kind::Other),
            Self::All(parts) => {
                let known = parts.iter().map(Self::kind).filter(|k| *k != Kind::Other);
                known.max().unwrap_or(Kind::Other)
            }
        }
    }
}

/// The kind of one license, by its SPDX ID, with or without a version
pub fn kind_of(id: &str) -> Kind {
    const PUBLIC: &[&str] = &[
        "cc0",
        "unlicense",
        "public-domain",
        "public domain",
        "blessing",
        "sax-pd",
    ];
    const WEAK: &[&str] = &[
        "lgpl", "mpl", "epl", "cddl", "cpl-", "ipl-", "ofl", "artistic", "eupl", "apsl", "ms-rl",
    ];
    const COPYLEFT: &[&str] = &[
        "gpl",
        "agpl",
        "gfdl",
        "cc-by-sa",
        "osl-",
        "sleepycat",
        "sspl",
    ];
    const PERMISSIVE: &[&str] = &[
        "mit",
        "apache",
        "bsd",
        "0bsd",
        "isc",
        "zlib",
        "bsl-",
        "unicode",
        "x11",
        "ncsa",
        "psf",
        "python",
        "postgresql",
        "curl",
        "openssl",
        "hpnd",
        "ftl",
        "libpng",
        "icu",
        "bzip2",
        "wtfpl",
        "afl-",
        "php-",
        "zend",
        "tcl",
        "ntp",
        "vim",
        "w3c",
        "fsful",
        "fsfap",
        "beerware",
        "info-zip",
        "ijg",
        "expat",
        "libtiff",
        "upl-",
        "ms-pl",
        "ruby",
        "blueoak",
        "smlnj",
        "bitstream",
        "cc-by-",
    ];
    let id = id.to_lowercase();
    let starts = |all: &[&str]| all.iter().any(|s| id.starts_with(s));
    // Such as the exception for what a compiler puts into programs
    let is_excepted = id.contains(" with ") && starts(&["gpl"]);
    if starts(PUBLIC) {
        Kind::PublicDomain
    } else if starts(WEAK) || is_excepted {
        Kind::Weak
    } else if starts(COPYLEFT) {
        Kind::Copyleft
    } else if id.starts_with("cc-by-nc") || id.starts_with("cc-by-nd") {
        Kind::Other
    } else if starts(PERMISSIVE) {
        Kind::Permissive
    } else {
        Kind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        parse(text).expect(text).ids()
    }

    #[test]
    fn expressions() {
        assert_eq!(ids("MIT/Apache-2.0"), ["MIT", "Apache-2.0"]);
        assert_eq!(ids("Apache-2.0 / MIT"), ["Apache-2.0", "MIT"]);
        assert_eq!(
            ids("(MIT OR Apache-2.0) AND Unicode-3.0 AND MIT"),
            ["MIT", "Apache-2.0", "Unicode-3.0"]
        );
        assert_eq!(
            ids("Apache-2.0 WITH LLVM-exception or MIT"),
            ["Apache-2.0 WITH LLVM-exception", "MIT"]
        );
        assert_eq!(
            ids("GPL-2.0+ and LGPL-3"),
            ["GPL-2.0-or-later", "LGPL-3.0-only"]
        );
        // "And" comes before "or".
        let Some(Expression::Any(parts)) = parse("A AND B OR C") else {
            panic!("it is a choice");
        };
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn old_ways_to_write() {
        assert_eq!(written("MIT / Apache-2.0"), "MIT OR Apache-2.0");
        assert_eq!(written("(A OR B) AND C"), "(A OR B) AND C");
        assert_eq!(written(" see a/b c "), "see a/b c");
    }

    #[test]
    fn what_is_none() {
        for text in [
            "",
            "MIT OR",
            "(MIT",
            "MIT)",
            "see the website",
            "AND",
            "MIT WITH",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        assert_eq!(parse(&"(".repeat(100_000)), None);
    }

    #[test]
    fn kinds() {
        let kind = |text: &str| parse(text).expect(text).kind();
        assert_eq!(
            kind("MIT OR Apache-2.0 OR LGPL-2.1-or-later"),
            Kind::Permissive
        );
        assert_eq!(kind("MIT AND LGPL-2.1-or-later"), Kind::Weak);
        assert_eq!(kind("GPL-3.0-or-later"), Kind::Copyleft);
        assert_eq!(kind("GPL-3.0-or-later WITH GCC-exception-3.1"), Kind::Weak);
        assert_eq!(kind("CC0-1.0 OR MIT-0"), Kind::PublicDomain);
        assert_eq!(kind("CC-BY-4.0"), Kind::Permissive);
        assert_eq!(kind("CC-BY-SA-3.0"), Kind::Copyleft);
        assert_eq!(kind("CC-BY-NC-4.0"), Kind::Other);
        assert_eq!(kind("MIT AND Something-else"), Kind::Permissive);
        assert_eq!(kind("Something-else"), Kind::Other);
        for kind in Kind::ALL {
            assert_eq!(Kind::from_key(kind.key()), Some(kind));
        }
    }
}
