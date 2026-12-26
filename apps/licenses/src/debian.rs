//! What dpkg knows about packages, and their files `copyright`. Newer ones have a format that programs can read, which is
//! called DEP-5: <https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/>. Older ones are any text.

use crate::{holders, spdx, texts};

/// Where licenses are that many packages have
pub const COMMON: &str = "usr/share/common-licenses";

/// What is longer is no list of licenses.
const LONGEST: usize = 2000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installed {
    pub name: String,
    pub version: String,
    pub homepage: String,
    pub summary: String,
}

/// What a file `copyright` says
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Copyright {
    pub license: String,
    /// It doesn't say that itself, but its text looks like it.
    pub is_guess: bool,
    pub holders: Vec<String>,
    pub homepage: String,
}

/// The fields of a paragraph, each with its lines
type Fields<'a> = Vec<(&'a str, Vec<&'a str>)>;

/// The paragraphs of a file with fields such as `Package: bash`. Lines that begin with a space go on with the one before.
fn paragraphs(text: &str) -> impl Iterator<Item = Fields<'_>> {
    let mut lines = text.lines().peekable();
    std::iter::from_fn(move || {
        while lines.next_if(|l| l.trim().is_empty()).is_some() {}
        lines.peek()?;
        let mut fields: Fields = Vec::new();
        while let Some(line) = lines.next_if(|l| !l.trim().is_empty()) {
            if line.starts_with('#') {
                continue;
            }
            if line.starts_with([' ', '\t']) {
                if let Some((_, lines)) = fields.last_mut() {
                    lines.push(line.trim());
                }
            } else if let Some((name, value)) = line.split_once(':') {
                fields.push((name.trim(), vec![value.trim()]));
            }
        }
        Some(fields)
    })
}

fn field<'a, 'b>(fields: &'b Fields<'a>, name: &str) -> Option<&'b [&'a str]> {
    let found = fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    Some(&found.1)
}

fn first<'a>(fields: &Fields<'a>, name: &str) -> &'a str {
    field(fields, name)
        .and_then(|lines| lines.first().copied())
        .unwrap_or_default()
}

/// The packages in `/var/lib/dpkg/status` that are installed
pub fn status(text: &str) -> Vec<Installed> {
    let all = paragraphs(text).filter(|p| first(p, "Status").ends_with(" installed"));
    let all = all.map(|p| Installed {
        name: first(&p, "Package").to_owned(),
        version: first(&p, "Version").to_owned(),
        homepage: first(&p, "Homepage").to_owned(),
        summary: first(&p, "Description").to_owned(),
    });
    all.filter(|p| !p.name.is_empty()).collect()
}

/// Debian has names of its own for some licenses.
fn to_spdx(name: &str) -> String {
    let (name, is_later) = match name.strip_suffix('+') {
        Some(name) => (name, true),
        None => (name, false),
    };
    let lower = name.to_lowercase();
    let known = match &*lower {
        "expat" | "mit" | "mit/x11" | "x11/mit" | "mit-expat" => "MIT",
        "apache-2" | "apache-2.0" | "apache2" | "apache" => "Apache-2.0",
        "bsd-2-clause" | "bsd-2" | "bsd-2-clauses" => "BSD-2-Clause",
        "bsd-3-clause" | "bsd-3" | "bsd-3-clauses" | "bsd" | "bsd3" => "BSD-3-Clause",
        "bsd-4-clause" | "bsd-4" => "BSD-4-Clause",
        "isc" => "ISC",
        "zlib" | "zlib/libpng" => "Zlib",
        "cc0" | "cc0-1.0" => "CC0-1.0",
        "ofl-1.1" | "sil-1.1" | "sil-ofl-1.1" | "ofl" => "OFL-1.1",
        "mpl-2.0" | "mpl-2" => "MPL-2.0",
        "mpl-1.1" => "MPL-1.1",
        "bsl-1.0" | "bsl-1" | "boost-1.0" => "BSL-1.0",
        "public-domain" | "public domain" | "pd" => "public-domain",
        "artistic" | "artistic-1" => "Artistic-1.0-Perl",
        "artistic-2" | "artistic-2.0" => "Artistic-2.0",
        "perl" => "Artistic-1.0-Perl OR GPL-1.0-or-later",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let gnu = ["AGPL", "LGPL", "GFDL", "GPL"]
        .iter()
        .find(|n| lower.starts_with(&n.to_lowercase()));
    let Some(gnu) = gnu else {
        // What it says may be a name such as `HPND+`.
        let plus = if is_later { "+" } else { "" };
        return format!("{name}{plus}")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
    };
    let rest = &lower[gnu.len()..];
    let version: String = rest
        .trim_start_matches(['-', 'v'])
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let version = version.trim_end_matches('.');
    let has_more = rest.ends_with("only") || rest.ends_with("or-later") || rest.ends_with("later");
    let is_later = is_later || rest.ends_with("later");
    let is_known = matches!(
        version,
        "1" | "1.0" | "2" | "2.0" | "2.1" | "3" | "3.0" | "1.1" | "1.2" | "1.3"
    );
    let is_whole = has_more || rest.trim_start_matches(['-', 'v']) == version;
    if !is_known || !is_whole {
        // `GPL` alone, or one with something of its own
        let plus = if is_later && !has_more { "+" } else { "" };
        return format!("{name}{plus}")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
    }
    let zero = if version.contains('.') { "" } else { ".0" };
    let end = if is_later { "or-later" } else { "only" };
    format!("{gnu}-{version}{zero}-{end}")
}

/// `GPL-2+ with OpenSSL exception, and Expat` as an SPDX expression
fn expression(short: &str) -> String {
    if short.len() > LONGEST {
        return to_spdx(short);
    }
    let lower = short.to_ascii_lowercase();
    if let Some(at) = lower.find(" with ") {
        // The exception is all that follows, up to another license.
        let rest = &short[at + 6..];
        let next = [" and ", " or ", ", "]
            .iter()
            .filter_map(|w| Some((rest.to_ascii_lowercase().find(w)?, *w)))
            .min();
        let (exception, more) = match next {
            Some((at, word)) => (&rest[..at], Some((word, &rest[at + word.len()..]))),
            None => (rest, None),
        };
        let exception = exception.split_whitespace().collect::<Vec<_>>().join("-");
        let start = expression(&short[..at]);
        let start = format!("{start} WITH {exception}");
        return match more {
            Some((" or ", more)) => format!("{start} OR {}", expression(more)),
            Some((_, more)) => {
                let more = more.trim_start_matches("and ");
                format!("{start} AND {}", expression(more))
            }
            None => start,
        };
    }
    // `A or B, and C` is not `A or (B and C)`.
    if let Some(at) = lower.find(", and ") {
        let (a, b) = (expression(&short[..at]), expression(&short[at + 6..]));
        let group = |e: String| {
            if e.contains(" OR ") {
                format!("({e})")
            } else {
                e
            }
        };
        return format!("{} AND {}", group(a), group(b));
    }
    for (word, operator) in [
        (" and/or ", " OR "),
        (" or ", " OR "),
        (" and ", " AND "),
        (", ", " AND "),
    ] {
        if let Some(at) = lower.find(word) {
            let rest = short[at + word.len()..].trim_start_matches("or ");
            return format!("{}{operator}{}", expression(&short[..at]), expression(rest));
        }
    }
    to_spdx(short.trim().trim_end_matches([',', '.']))
}

/// Whether it is in the format that programs can read
fn is_dep5(text: &str) -> bool {
    let first = text.lines().find(|l| !l.trim().is_empty());
    let first = first.unwrap_or_default().to_ascii_lowercase();
    first.starts_with("format:") || first.starts_with("format-specification:")
}

fn dep5(text: &str) -> Copyright {
    let all: Vec<_> = paragraphs(text).collect();
    let files = |p: &&Fields| field(p, "Files").is_some();
    // How Debian packs it is no part of the program.
    let is_packing = |p: &&Fields| {
        let files = field(p, "Files").unwrap_or_default();
        files
            .join(" ")
            .split_whitespace()
            .all(|f| f.starts_with("debian/"))
    };
    let mut parts: Vec<_> = all.iter().filter(files).collect();
    if parts.iter().any(|p| !is_packing(p)) {
        parts.retain(|p| !is_packing(p));
    }
    if parts.is_empty() {
        // Some only have it at the top.
        parts = all.iter().take(1).collect();
    }
    let mut licenses: Vec<String> = Vec::new();
    let mut found = Copyright::default();
    let mut keys = std::collections::HashSet::new();
    for part in &parts {
        let short = first(part, "License");
        if !short.is_empty() {
            let license = expression(short);
            if !licenses.contains(&license) {
                licenses.push(license);
            }
        }
        for line in field(part, "Copyright").unwrap_or_default() {
            for name in holders::clean(line) {
                if keys.insert(holders::key(&name)) {
                    found.holders.push(name);
                }
            }
        }
    }
    let is_one = licenses.len() == 1;
    let licenses = licenses
        .iter()
        .map(|l| match l.contains(" OR ") && !is_one {
            true => format!("({l})"),
            false => l.clone(),
        });
    found.license = licenses.collect::<Vec<_>>().join(" AND ");
    let source = all.first().map_or("", |p| first(p, "Source"));
    if source.starts_with("https://") || source.starts_with("http://") {
        let link = source.split_whitespace().next().unwrap_or_default();
        link.clone_into(&mut found.homepage);
    }
    found
}

/// The files in [`COMMON`] that a text refers to, instead of having them in it
pub fn common(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for (at, start) in text.match_indices("/usr/share/common-licenses/") {
        let rest = &text[at + start.len()..];
        let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
        let end = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches(['.', '-']);
        if !name.is_empty() && !all.iter().any(|a| a == name) {
            all.push(name.to_owned());
        }
    }
    all
}

pub fn copyright(text: &str) -> Copyright {
    let mut found = match is_dep5(text) {
        true => dep5(text),
        false => Copyright {
            holders: holders::of_text(text),
            ..Copyright::default()
        },
    };
    if found.license.is_empty() || spdx::parse(&found.license).is_none() && !is_dep5(text) {
        let mut ids: Vec<String> = texts::guess(text).into_iter().map(str::to_owned).collect();
        // What it only refers to counts as well.
        for name in common(text) {
            let id = match &*name {
                "GPL-1" | "GPL-2" | "GPL-3" | "LGPL-2" | "LGPL-3" => format!("{name}.0"),
                "BSD" => "BSD-3-Clause".to_owned(),
                "Artistic" => "Artistic-1.0-Perl".to_owned(),
                // Whichever version is the newest
                "GPL" | "LGPL" | "GFDL" => format!("{name}-3.0").replace("GFDL-3.0", "GFDL-1.3"),
                _ => name,
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        found.is_guess = !ids.is_empty();
        found.license = ids.join(" AND ");
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "\
Package: acl
Status: install ok installed
Version: 2.3.2-1
Description: access control list - utilities
 This package has getfacl and setfacl.
 .
 Homepage: not this one
Homepage: https://example.org/acl/

Package: gone
Status: deinstall ok config-files
Version: 1

Package: libc6
Status: install ok installed
Version: 2.38
Description: C library
";

    #[test]
    fn what_is_installed() {
        let all = status(STATUS);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "acl");
        assert_eq!(all[0].version, "2.3.2-1");
        assert_eq!(all[0].homepage, "https://example.org/acl/");
        assert_eq!(all[0].summary, "access control list - utilities");
        assert_eq!(all[1].name, "libc6");
        assert!(status("").is_empty());
    }

    #[test]
    fn names_of_licenses() {
        for (debian, spdx) in [
            ("Expat", "MIT"),
            ("GPL-2+", "GPL-2.0-or-later"),
            ("GPL-3", "GPL-3.0-only"),
            ("LGPL-2.1+", "LGPL-2.1-or-later"),
            (
                "GPL-2+ or Artistic",
                "GPL-2.0-or-later OR Artistic-1.0-Perl",
            ),
            ("BSD-3-clause and Expat", "BSD-3-Clause AND MIT"),
            (
                "GPL-2+ with OpenSSL exception",
                "GPL-2.0-or-later WITH OpenSSL-exception",
            ),
            (
                "GPL-3+ with X exception or Expat",
                "GPL-3.0-or-later WITH X-exception OR MIT",
            ),
            (
                "GPL-2+ or Expat, and ISC",
                "(GPL-2.0-or-later OR MIT) AND ISC",
            ),
            ("MIT-style", "MIT-style"),
            ("GPL-2+-foo", "GPL-2+-foo"),
            ("GPL", "GPL"),
            ("GFDL-1.3-no-invariant", "GFDL-1.3-no-invariant"),
            ("GPL-3.0-or-later", "GPL-3.0-or-later"),
            ("Some own license", "Some-own-license"),
        ] {
            assert_eq!(expression(debian), spdx, "{debian}");
        }
    }

    const DEP5: &str = "\
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Tool
Source: https://example.org/tool

Files: *
Copyright: 1995-2020, The Tool Authors
           2004 Ana Lima <ana@example.org>
           2011 Google Inc.
License: Expat or Apache-2.0

Files: lib/*
Copyright: 2011, google inc
License: BSD-3-clause
 Redistribution and use in source and binary forms, with or without
 modification, are permitted.

Files: debian/*
Copyright: 2015 Someone Else
License: GPL-3+

License: Expat
 Permission is hereby granted.
";

    #[test]
    fn a_file_for_programs() {
        let found = copyright(DEP5);
        assert_eq!(found.license, "(MIT OR Apache-2.0) AND BSD-3-Clause");
        assert!(!found.is_guess);
        assert_eq!(
            found.holders,
            ["The Tool Authors", "Ana Lima", "Google Inc."]
        );
        assert_eq!(found.homepage, "https://example.org/tool");
        // Only what Debian has made
        let own = "Format: x\n\nFiles: debian/*\nCopyright: 2015 Someone Else\nLicense: GPL-3+\n";
        assert_eq!(copyright(own).license, "GPL-3.0-or-later");
        assert_eq!(copyright("Format: x\nLicense: ISC\n").license, "ISC");
    }

    #[test]
    fn a_file_for_people() {
        let text = "This package was made by hand.\n\nCopyright:\n\n    Copyright (C) 1999 Ana Lima\n\n\
                    It is under the GNU General Public License, see `/usr/share/common-licenses/GPL-2'.\n\
                    The manual is under /usr/share/common-licenses/GFDL-1.3.\n";
        let found = copyright(text);
        assert_eq!(found.holders, ["Ana Lima"]);
        assert_eq!(found.license, "GPL-2.0 AND GFDL-1.3");
        assert!(found.is_guess);
        assert_eq!(common(text), ["GPL-2", "GFDL-1.3"]);
        let nothing = copyright("Ask the authors.");
        assert!(nothing.license.is_empty() && !nothing.is_guess);
    }
}
