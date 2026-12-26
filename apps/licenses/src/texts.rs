//! Texts of licenses: which files have them, which license they are, and the usual text for those that come without one.

/// The usual texts. They were copied from files that others ship, never written by hand, without the line that says whose
/// copyright it is. See `LICENSES.md`.
const STANDARD: &[(&str, &str)] = &[
    ("0BSD", include_str!("../texts/0BSD.txt")),
    ("Apache-2.0", include_str!("../texts/Apache-2.0.txt")),
    ("BSD-2-Clause", include_str!("../texts/BSD-2-Clause.txt")),
    ("BSD-3-Clause", include_str!("../texts/BSD-3-Clause.txt")),
    ("BSL-1.0", include_str!("../texts/BSL-1.0.txt")),
    ("CC0-1.0", include_str!("../texts/CC0-1.0.txt")),
    ("GFDL-1.3", include_str!("../texts/GFDL-1.3.txt")),
    ("GPL-2.0", include_str!("../texts/GPL-2.0.txt")),
    ("GPL-3.0", include_str!("../texts/GPL-3.0.txt")),
    ("ISC", include_str!("../texts/ISC.txt")),
    ("LGPL-2.0", include_str!("../texts/LGPL-2.0.txt")),
    ("LGPL-2.1", include_str!("../texts/LGPL-2.1.txt")),
    ("LGPL-3.0", include_str!("../texts/LGPL-3.0.txt")),
    (
        "LLVM-exception",
        include_str!("../texts/LLVM-exception.txt"),
    ),
    ("MIT", include_str!("../texts/MIT.txt")),
    ("MIT-0", include_str!("../texts/MIT-0.txt")),
    ("MPL-2.0", include_str!("../texts/MPL-2.0.txt")),
    ("OFL-1.1", include_str!("../texts/OFL-1.1.txt")),
    ("Unicode-3.0", include_str!("../texts/Unicode-3.0.txt")),
    ("Unlicense", include_str!("../texts/Unlicense.txt")),
    ("Zlib", include_str!("../texts/Zlib.txt")),
];

/// The usual text of a license
pub fn standard(name: &str) -> Option<&'static str> {
    let found = STANDARD.iter().find(|(n, _)| *n == name)?;
    Some(found.1)
}

/// The names of the usual texts that belong to an SPDX ID: two if it has an exception.
pub fn standard_names(id: &str) -> Vec<&'static str> {
    let parts = id.split(" WITH ").map(|part| {
        let part = part.strip_suffix("-only").unwrap_or(part);
        part.strip_suffix("-or-later").unwrap_or(part)
    });
    let known = parts.filter_map(|part| STANDARD.iter().find(|(name, _)| *name == part));
    known.map(|(name, _)| *name).collect()
}

/// With the same line breaks everywhere, and nothing at the ends
pub fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n");
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<_> = text.lines().map(str::trim_end).collect();
    let mut text = lines.join("\n").trim_matches('\n').to_owned();
    text.push('\n');
    text
}

/// The same for texts that only differ in spaces and line breaks
pub fn hash(text: &str) -> u64 {
    // FNV-1a, which stays the same in every version.
    let bytes = text.bytes().filter(|b| !b.is_ascii_whitespace());
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Whether a file has the text of a license, or who made something, by its name
pub fn is_license_file(name: &str) -> bool {
    const STARTS: [&str; 8] = [
        "license",
        "licence",
        "copying",
        "copyright",
        "notice",
        "unlicense",
        "ofl",
        "copyleft",
    ];
    // Programs and data that happen to be called that
    const NO_TEXTS: [&str; 14] = [
        "rs", "py", "sh", "c", "h", "js", "json", "toml", "yml", "yaml", "png", "svg", "xml", "rb",
    ];
    let name = name.to_lowercase();
    let end = name.rsplit_once('.').map(|(_, end)| end);
    STARTS.iter().any(|s| name.starts_with(s)) && !end.is_some_and(|e| NO_TEXTS.contains(&e))
}

/// Which licenses a text looks like. It is right for the usual texts, and a guess for others.
pub fn guess(text: &str) -> Vec<&'static str> {
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || c == '*')
        .collect();
    let words = words.into_iter().filter(|w| !w.is_empty() && *w != "#");
    let text = words.collect::<Vec<_>>().join(" ").to_lowercase();
    let has = |part: &str| text.contains(part);
    let mut all = Vec::new();
    let mut add = |name, is_it: bool| {
        if is_it {
            all.push(name);
        }
    };
    let is_mit =
        has("permission is hereby granted, free of charge, to any person obtaining a copy of this");
    let keeps = has("copyright notice and this permission notice");
    add("MIT", is_mit && keeps && !has("data files"));
    add("MIT-0", is_mit && !keeps);
    let is_unicode = has("unicode") && has("data files") && has("free of charge");
    add("Unicode-3.0", is_unicode && has("license v3"));
    add("Unicode-DFS-2016", is_unicode && !has("license v3"));
    add(
        "Apache-2.0",
        has("apache license, version 2.0") || has("apache license version 2.0"),
    );
    let is_bsd = has("redistribution and use in source and binary forms");
    let has_names = has("endorse or promote products");
    add("BSD-3-Clause", is_bsd && has_names);
    add("BSD-2-Clause", is_bsd && !has_names);
    let is_isc =
        has("distribute this software for any purpose with or without fee is hereby granted");
    let keeps = has("provided that the above copyright notice");
    add("ISC", is_isc && keeps);
    add("0BSD", is_isc && !keeps);
    let is_zlib = has("this software is provided 'as-is', without any express or implied warranty")
        || has("this software is provided `as-is', without any express or implied warranty");
    add("Zlib", is_zlib);
    add("BSL-1.0", has("boost software license"));
    add(
        "Unlicense",
        has("free and unencumbered software released into the public domain"),
    );
    add("CC0-1.0", has("cc0 1.0 universal"));
    add("OFL-1.1", has("sil open font license"));
    add(
        "MPL-2.0",
        has("mozilla public license") && has("version 2.0") || has("mpl 2.0"),
    );
    // Others name these as well, such as to say what fits to them.
    let is_other = !all.is_empty();
    let mut gnu = |name: &str, versions: &[(&str, &'static str)]| {
        for (version, id) in versions {
            let forms = [
                format!("{name} version {version}"),
                format!(
                    "{name} as published by the free software foundation; either version {version}"
                ),
                format!(
                    "{name} as published by the free software foundation, either version {version}"
                ),
                format!("{name} as published by the free software foundation; version {version}"),
            ];
            if forms.iter().any(|f| has(f)) && !is_other && !all.contains(id) {
                all.push(*id);
            }
        }
    };
    gnu(
        "gnu general public license",
        &[("2", "GPL-2.0"), ("3", "GPL-3.0")],
    );
    let lesser = [("2.1", "LGPL-2.1"), ("3", "LGPL-3.0")];
    gnu("gnu lesser general public license", &lesser);
    gnu("gnu library general public license", &[("2", "LGPL-2.0")]);
    gnu("gnu affero general public license", &[("3", "AGPL-3.0")]);
    gnu(
        "gnu free documentation license",
        &[("1.3", "GFDL-1.3"), ("1.2", "GFDL-1.2")],
    );
    all
}

/// What to call one of several texts of something: the license, if it is one, or its file
pub fn label(file: &str, text: &str) -> String {
    let lower = file.to_lowercase();
    let is_note = ["notice", "copyright", "authors"]
        .iter()
        .any(|s| lower.starts_with(s));
    match &guess(text)[..] {
        [only] if !is_note => {
            let has_exception = text.contains("LLVM Exceptions");
            let end = if has_exception {
                " WITH LLVM-exception"
            } else {
                ""
            };
            format!("{only}{end}")
        }
        _ => file.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_texts_are_what_they_are_called() {
        for (name, text) in STANDARD.iter().filter(|(n, _)| *n != "LLVM-exception") {
            assert_eq!(guess(text), [*name], "{name}");
            assert_eq!(tidy(text), *text, "{name}");
            assert_eq!(crate::holders::of_text(text), [""; 0], "{name}");
        }
    }

    #[test]
    fn those_for_an_id() {
        assert_eq!(standard_names("MIT"), ["MIT"]);
        assert_eq!(standard_names("GPL-2.0-or-later"), ["GPL-2.0"]);
        assert_eq!(
            standard_names("Apache-2.0 WITH LLVM-exception"),
            ["Apache-2.0", "LLVM-exception"]
        );
        assert!(standard_names("Something").is_empty());
        assert!(standard("ISC").is_some());
    }

    #[test]
    fn files() {
        for name in [
            "LICENSE",
            "license-mit",
            "COPYING.LIB",
            "NOTICE.md",
            "UNLICENSE",
            "LICENCE.txt",
        ] {
            assert!(is_license_file(name), "{name}");
        }
        for name in ["license.rs", "README.md", "licenseplate.png", "lib.rs"] {
            assert!(!is_license_file(name), "{name}");
        }
    }

    #[test]
    fn the_same_text() {
        assert_eq!(hash("a b\n  c"), hash("a\r\nb c"));
        assert_ne!(hash("a b"), hash("a c"));
        assert_eq!(tidy("\u{feff}\r\n\r\na  \r\n b\r\n\r\n"), "a\n b\n");
    }

    #[test]
    fn labels() {
        let mit = standard("MIT").unwrap();
        assert_eq!(label("LICENSE", mit), "MIT");
        assert_eq!(label("NOTICE", mit), "NOTICE");
        assert_eq!(label("LICENSE", "All of it is ours."), "LICENSE");
    }
}
