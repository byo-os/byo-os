//! What is on the keys: the letters of each language, their variants, signs, and which layout someone needs. `byo-lock` has
//! this file, too, for its own keys.

/// What the keys of a layout are
#[derive(Debug, Clone, Copy)]
pub enum Script {
    /// They have exactly these letters on them, and Shift makes them large.
    Latin,
    /// They are those of an English keyboard, as an input method makes something else of them. This is what they are
    /// labeled with, for the key and the one with Shift.
    Places(fn(char) -> Option<char>),
}

pub struct Layout {
    pub id: &'static str,
    /// As its speakers call it, for the space bar
    pub name: &'static str,
    /// What the keys type, or the keys of an English keyboard
    pub rows: &'static [&'static str],
    pub script: Script,
    pub has_shift: bool,
    /// What comes first if a letter is held, before all the others that there are
    pub own: &'static [(char, &'static str)],
    pub currency: &'static str,
    /// For addresses
    pub domain: &'static str,
}

const QWERTY: &[&str] = &["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const NORDIC: &[(char, &str)] = &[('a', "åä"), ('o', "ö"), ('e', "é")];

const fn latin(
    id: &'static str,
    name: &'static str,
    rows: &'static [&'static str],
    own: &'static [(char, &'static str)],
    currency: &'static str,
    domain: &'static str,
) -> Layout {
    Layout {
        id,
        name,
        rows,
        script: Script::Latin,
        has_shift: true,
        own,
        currency,
        domain,
    }
}

/// Those that people can choose
#[rustfmt::skip]
pub static LAYOUTS: [Layout; 12] = [
    latin("en", "English", QWERTY, &[], "$", ""),
    latin("en-gb", "English (UK)", QWERTY, &[], "£", ".co.uk"),
    latin("de", "Deutsch", &["qwertzuiopü", "asdfghjklöä", "yxcvbnm"],
        &[('a', "ä"), ('o', "ö"), ('u', "ü"), ('s', "ß")], "€", ".de"),
    latin("fr", "Français", &["azertyuiop", "qsdfghjklm", "wxcvbn'"],
        &[('a', "àâæ"), ('c', "ç"), ('e', "éèêë"), ('i', "îï"), ('o', "ôœ"), ('u', "ùûü"), ('y', "ÿ")], "€", ".fr"),
    latin("es", "Español", &["qwertyuiop", "asdfghjklñ", "zxcvbnm"],
        &[('a', "á"), ('e', "é"), ('i', "í"), ('n', "ñ"), ('o', "ó"), ('u', "úü")], "€", ".es"),
    latin("pt", "Português", &["qwertyuiop", "asdfghjklç", "zxcvbnm"],
        &[('a', "ãáâà"), ('c', "ç"), ('e', "éê"), ('i', "í"), ('o', "õóô"), ('u', "ú")], "€", ".pt"),
    latin("pt-br", "Português (Brasil)", &["qwertyuiop", "asdfghjklç", "zxcvbnm"],
        &[('a', "ãáâà"), ('c', "ç"), ('e', "éê"), ('i', "í"), ('o', "õóô"), ('u', "ú")], "$", ".com.br"),
    latin("it", "Italiano", QWERTY,
        &[('a', "à"), ('e', "èé"), ('i', "ì"), ('o', "ò"), ('u', "ù")], "€", ".it"),
    latin("sv", "Svenska", &["qwertyuiopå", "asdfghjklöä", "zxcvbnm"], NORDIC, "kr", ".se"),
    latin("fi", "Suomi", &["qwertyuiopå", "asdfghjklöä", "zxcvbnm"], NORDIC, "€", ".fi"),
    latin("da", "Dansk", &["qwertyuiopå", "asdfghjklæø", "zxcvbnm"],
        &[('a', "åæ"), ('o', "ø"), ('e', "é")], "kr", ".dk"),
    latin("no", "Norsk", &["qwertyuiopå", "asdfghjkløæ", "zxcvbnm"],
        &[('a', "åæ"), ('o', "ø"), ('e', "é")], "kr", ".no"),
];

const fn places(
    id: &'static str,
    name: &'static str,
    rows: &'static [&'static str],
    label: fn(char) -> Option<char>,
    has_shift: bool,
    currency: &'static str,
    domain: &'static str,
) -> Layout {
    Layout {
        id,
        name,
        rows,
        script: Script::Places(label),
        has_shift,
        own: &[],
        currency,
        domain,
    }
}

const FOUR_ROWS: &[&str] = &["1234567890", "qwertyuiop", "asdfghjkl;'", "zxcvbnm,./"];

/// Those of the sources of `byo-input`, by their names there
#[rustfmt::skip]
static SOURCES: [Layout; 6] = [
    places("korean", "한국어", QWERTY, two_sets, true, "₩", ".kr"),
    places("korean-3", "한국어 (세벌식)", FOUR_ROWS, three_sets, true, "₩", ".kr"),
    places("japanese", "日本語", &["qwertyuiop", "asdfghjkl-", "zxcvbnm"], romaji, true, "¥", ".jp"),
    places("pinyin", "简体拼音", QWERTY, same, true, "¥", ".cn"),
    places("pinyin-traditional", "繁體拼音", QWERTY, same, true, "$", ".tw"),
    places("zhuyin", "注音", &["1234567890-", "qwertyuiop", "asdfghjkl;", "zxcvbnm,./"], zhuyin, false, "$", ".tw"),
];

pub fn find(id: &str) -> Option<&'static Layout> {
    LAYOUTS.iter().find(|l| l.id == id)
}

/// What a source of `byo-input` needs. `abc` has none, as it is any of [`LAYOUTS`].
pub fn of_source(source: &str) -> Option<&'static Layout> {
    SOURCES.iter().find(|l| l.id == source)
}

/// Whether there are candidates for it, which have a place above the keys
pub fn has_candidates(source: &str) -> bool {
    matches!(
        source,
        "japanese" | "pinyin" | "pinyin-traditional" | "zhuyin"
    )
}

/// The second of each pair, for the first one
fn paired(pairs: &str, key: char) -> Option<char> {
    let mut chars = pairs.chars();
    while let (Some(one), Some(other)) = (chars.next(), chars.next()) {
        if one == key {
            return Some(other);
        }
    }
    None
}

fn same(key: char) -> Option<char> {
    Some(key)
}

fn romaji(key: char) -> Option<char> {
    Some(match key {
        '-' | '_' => 'ー',
        _ => key,
    })
}

fn two_sets(key: char) -> Option<char> {
    const KEYS: &str =
        "qㅂwㅈeㄷrㄱtㅅyㅛuㅕiㅑoㅐpㅔaㅁsㄴdㅇfㄹgㅎhㅗjㅓkㅏlㅣzㅋxㅌcㅊvㅍbㅠnㅜmㅡ";
    // Only these are something else with Shift.
    const SHIFTED: &str = "QㅃWㅉEㄸRㄲTㅆOㅒPㅖ";
    paired(SHIFTED, key).or_else(|| paired(KEYS, key.to_ascii_lowercase()))
}

fn three_sets(key: char) -> Option<char> {
    const LETTERS: &str = "kㄱhㄴuㄷyㄹiㅁ;ㅂnㅅjㅇlㅈoㅊ0ㅋ'ㅌpㅍmㅎfㅏrㅐ6ㅑGㅒtㅓcㅔeㅕ7ㅖvㅗ/ㅗ4ㅛbㅜ9ㅜ5ㅠgㅡ8ㅢdㅣ\
                           xㄱ!ㄲVㄳsㄴEㄵSㄶAㄷwㄹ@ㄺFㄻDㄼTㄽ%ㄾ$ㄿRㅀzㅁ3ㅂXㅄqㅅ2ㅆaㅇ#ㅈZㅊCㅋWㅌQㅍ1ㅎ";
    const SIGNS: &str = "\"·&“('*”)~,,..:4<,>.?!B?H0I7J1K2L3M\"N-O8P9U6Y5^=";
    paired(LETTERS, key).or_else(|| paired(SIGNS, key))
}

fn zhuyin(key: char) -> Option<char> {
    const KEYS: &str = "1ㄅqㄆaㄇzㄈ2ㄉwㄊsㄋxㄌeㄍdㄎcㄏrㄐfㄑvㄒ5ㄓtㄔgㄕbㄖyㄗhㄘnㄙuㄧjㄨmㄩ8ㄚiㄛkㄜ,ㄝ9ㄞoㄟlㄠ.ㄡ\
                        0ㄢpㄣ;ㄤ/ㄥ-ㄦ6ˊ3ˇ4ˋ7˙";
    paired(KEYS, key)
}

/// What is similar to a letter or a sign, for when it is held
#[rustfmt::skip]
const VARIANTS: [(char, &str); 38] = [
    ('a', "àáâäæãåāą"), ('c', "çćč"), ('d', "ďđð"), ('e', "éèêëēęě"), ('g', "ğ"), ('i', "íìîïīįı"), ('l', "łľ"),
    ('n', "ñńň"), ('o', "óòôöõøœōő"), ('r', "ř"), ('s', "ßśšş"), ('t', "ťþ"), ('u', "úùûüūůű"), ('y', "ýÿ"),
    ('z', "žźż"),
    ('0', "°"), ('-', "–—·"), ('/', "\\"), ('$', "€£¥₩¢"), ('€', "$£¥₩¢"), ('£', "$€¥₩¢"), ('¥', "$€£₩¢"), ('₩', "$€£¥¢"),
    ('&', "§"), ('"', "“”„«»"), ('.', "…"), ('?', "¿"), ('!', "¡"), ('\'', "’‘‚‹›`"), ('%', "‰"), ('=', "≠≈"), ('+', "±"),
    ('<', "≤«‹"), ('>', "≥»›"), ('*', "×"), ('•', "·"), ('#', "№"), ('^', "↑"),
];

impl Layout {
    /// What holding a letter offers, those of the language first. The letter itself isn't among them.
    pub fn variants(&self, of: char) -> Vec<char> {
        let is_large = of.is_uppercase();
        let small = of.to_lowercase().next().unwrap_or(of);
        let own = self.own.iter().find(|(c, _)| *c == small);
        let others = VARIANTS.iter().find(|(c, _)| *c == small);
        let mut all: Vec<char> = Vec::new();
        let found = [own, others].into_iter().flatten();
        for one in found.flat_map(|(_, all)| all.chars()) {
            // What has a key of its own doesn't have to be here, too.
            let has_key = self.is_plain() && self.rows.iter().any(|r| r.contains(one));
            if !all.contains(&one) && (!has_key || self.own.iter().any(|(_, o)| o.contains(one))) {
                all.push(one);
            }
        }
        if is_large {
            all = all.into_iter().filter_map(large).collect();
        }
        all
    }

    /// Whether its keys type what is on them, without an input method
    pub fn is_plain(&self) -> bool {
        matches!(self.script, Script::Latin)
    }
}

/// The capital letter, if there is one that is a single character
pub fn large(letter: char) -> Option<char> {
    match letter {
        'ß' => Some('ẞ'),
        // It would become an ordinary one.
        'ı' => None,
        _ => {
            let mut all = letter.to_uppercase();
            all.next().filter(|_| all.next().is_none())
        }
    }
}

/// The key of an English keyboard that types a character, and whether that is with Shift. Input methods look at these.
pub fn place_of(character: char) -> Option<(String, bool)> {
    const SIGNS: [(&str, char, char); 21] = [
        ("Backquote", '`', '~'),
        ("Digit1", '1', '!'),
        ("Digit2", '2', '@'),
        ("Digit3", '3', '#'),
        ("Digit4", '4', '$'),
        ("Digit5", '5', '%'),
        ("Digit6", '6', '^'),
        ("Digit7", '7', '&'),
        ("Digit8", '8', '*'),
        ("Digit9", '9', '('),
        ("Digit0", '0', ')'),
        ("Minus", '-', '_'),
        ("Equal", '=', '+'),
        ("BracketLeft", '[', '{'),
        ("BracketRight", ']', '}'),
        ("Backslash", '\\', '|'),
        ("Semicolon", ';', ':'),
        ("Quote", '\'', '"'),
        ("Comma", ',', '<'),
        ("Period", '.', '>'),
        ("Slash", '/', '?'),
    ];
    if character.is_ascii_alphabetic() {
        let code = format!("Key{}", character.to_ascii_uppercase());
        return Some((code, character.is_ascii_uppercase()));
    }
    let mut signs = SIGNS.iter();
    let (code, plain, _) = signs.find(|(_, a, b)| *a == character || *b == character)?;
    Some(((*code).to_owned(), *plain != character))
}

/// What a sign is with Shift, on an English keyboard
pub fn shifted(key: char) -> char {
    const SIGNS: &str = "`~1!2@3#4$5%6^7&8*9(0)-_=+[{]}\\|;:'\",<.>/?";
    paired(SIGNS, key).unwrap_or(key.to_ascii_uppercase())
}

/// The layout of a keyboard as X11 calls it
fn of_xkb(name: &str) -> Option<&'static str> {
    Some(match name {
        "us" => "en",
        "gb" | "uk" | "ie" => "en-gb",
        "de" | "at" | "ch" => "de",
        "fr" | "be" => "fr",
        "es" | "latam" => "es",
        "pt" => "pt",
        "br" => "pt-br",
        "it" => "it",
        "se" => "sv",
        "fi" => "fi",
        "dk" => "da",
        "no" => "no",
        _ => return None,
    })
}

/// The layout for a language such as `de_DE.UTF-8`
pub fn of_language(name: &str) -> Option<&'static str> {
    let name = name.split(['.', '@']).next().unwrap_or_default();
    let (language, country) = name.split_once(['_', '-']).unwrap_or((name, ""));
    Some(match (language, country) {
        ("en", "GB" | "IE") => "en-gb",
        ("en" | "C" | "POSIX", _) => "en",
        ("pt", "BR") => "pt-br",
        ("nb" | "nn" | "no", _) => "no",
        ("de" | "fr" | "es" | "pt" | "it" | "sv" | "fi" | "da", _) => find(language)?.id,
        _ => return None,
    })
}

/// The layouts in a file that says which one the keyboards of the computer have: that of Debian, with
/// `XKBLAYOUT="de,us"`, or one for X11, with `Option "XkbLayout" "de,us"`
pub fn in_file(text: &str) -> Option<&str> {
    let mut lines = text.lines().map(str::trim);
    lines.find_map(|line| {
        let rest = match line.strip_prefix("XKBLAYOUT=") {
            Some(rest) => rest,
            None => {
                let rest = line.strip_prefix("Option")?.trim_start();
                rest.strip_prefix("\"XkbLayout\"")?
            }
        };
        let value = rest.trim().trim_matches(['"', '\'']);
        (!value.is_empty()).then_some(value)
    })
}

/// Which layouts the keyboards of this computer have, such as `de,us`
pub fn of_keyboards() -> String {
    if let Ok(names) = std::env::var("XKB_DEFAULT_LAYOUT")
        && !names.is_empty()
    {
        return names;
    }
    let files = [
        "/etc/default/keyboard",
        "/etc/X11/xorg.conf.d/00-keyboard.conf",
    ];
    let texts = files.iter().filter_map(|f| std::fs::read_to_string(f).ok());
    let mut names = texts.filter_map(|text| in_file(&text).map(str::to_owned));
    names.next().unwrap_or_default()
}

/// The language of this computer, such as `de_DE.UTF-8`
pub fn language() -> String {
    let names = ["LC_ALL", "LC_MESSAGES", "LANG"].iter();
    let mut values = names.filter_map(|name| std::env::var(name).ok());
    values.find(|value| !value.is_empty()).unwrap_or_default()
}

/// What someone probably types with, if they haven't chosen it. `xkb` is what their keyboards have, such as `de,us`.
pub fn guess(xkb: &str, language: &str) -> Vec<&'static Layout> {
    let mut found: Vec<&'static Layout> = Vec::new();
    // Many leave it at `us`, whatever they speak, so the language counts then.
    let of_keys = xkb.split(',').filter_map(|name| of_xkb(name.trim()));
    let of_keys: Vec<&str> = of_keys.collect();
    let of_language = of_language(language);
    let is_usual = of_keys.is_empty() || of_keys == ["en"];
    let ids = match of_language {
        Some(id) if is_usual => vec![id],
        _ => of_keys,
    };
    for layout in ids.into_iter().filter_map(find) {
        if !found.iter().any(|l| l.id == layout.id) {
            found.push(layout);
        }
    }
    if found.is_empty() {
        found.push(&LAYOUTS[0]);
    }
    found
}

/// Those of the setting, one per line, or `None` if it is `auto` or nothing that there is
pub fn parse(setting: &str) -> Option<Vec<&'static Layout>> {
    let mut found: Vec<&'static Layout> = Vec::new();
    for layout in setting.split_whitespace().filter_map(find) {
        if !found.iter().any(|l| l.id == layout.id) {
            found.push(layout);
        }
    }
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(layouts: Vec<&'static Layout>) -> Vec<&'static str> {
        layouts.iter().map(|l| l.id).collect()
    }

    #[test]
    fn rows_have_all_letters() {
        for layout in &LAYOUTS {
            let all = layout.rows.concat();
            for letter in 'a'..='z' {
                assert_eq!(all.matches(letter).count(), 1, "{} {letter}", layout.id);
            }
            assert_eq!(layout.rows.len(), 3);
            assert!(layout.rows.iter().all(|r| r.chars().count() <= 11));
        }
    }

    #[test]
    fn places_have_labels() {
        for layout in &SOURCES {
            let Script::Places(label) = layout.script else {
                panic!("{} has no places", layout.id);
            };
            for key in layout.rows.concat().chars() {
                assert!(label(key).is_some(), "{} {key}", layout.id);
                assert!(place_of(key).is_some(), "{} {key}", layout.id);
                if layout.has_shift {
                    let key = shifted(key);
                    assert!(label(key).is_some(), "{} {key}", layout.id);
                }
            }
        }
        assert_eq!((two_sets('q'), two_sets('Q')), (Some('ㅂ'), Some('ㅃ')));
        assert_eq!(two_sets('A'), Some('ㅁ'));
        assert_eq!((zhuyin('1'), zhuyin('-')), (Some('ㄅ'), Some('ㄦ')));
        assert_eq!(three_sets('k'), Some('ㄱ'));
    }

    #[test]
    fn variants_of_the_language_come_first() {
        let first = |id, of| find(id).unwrap().variants(of).first().copied();
        assert_eq!(first("de", 'a'), Some('ä'));
        assert_eq!(first("de", 'S'), Some('ẞ'));
        assert_eq!(first("fr", 'e'), Some('é'));
        assert_eq!(first("it", 'e'), Some('è'));
        assert_eq!(first("pt", 'a'), Some('ã'));
        assert_eq!(first("en", 'x'), None);
        let all = find("fr").unwrap().variants('e');
        assert_eq!(all.iter().filter(|c| **c == 'é').count(), 1);
        for layout in &LAYOUTS {
            for letter in 'a'..='z' {
                assert!(layout.variants(letter).len() <= 9, "{} {letter}", layout.id);
            }
        }
    }

    #[test]
    fn places_of_signs() {
        assert_eq!(place_of('a'), Some(("KeyA".into(), false)));
        assert_eq!(place_of('Q'), Some(("KeyQ".into(), true)));
        assert_eq!(place_of('?'), Some(("Slash".into(), true)));
        assert_eq!(place_of('-'), Some(("Minus".into(), false)));
        assert_eq!(place_of('é'), None);
        assert_eq!((shifted('1'), shifted('q'), shifted('/')), ('!', 'Q', '?'));
    }

    #[test]
    fn which_one_people_need() {
        assert_eq!(ids(guess("de,us", "en_US.UTF-8")), ["de", "en"]);
        assert_eq!(ids(guess("us", "fr_FR.UTF-8")), ["fr"]);
        assert_eq!(ids(guess("us", "ja_JP.UTF-8")), ["en"]);
        assert_eq!(ids(guess("", "pt_BR")), ["pt-br"]);
        assert_eq!(ids(guess("", "")), ["en"]);
        assert_eq!(of_language("en_GB.UTF-8"), Some("en-gb"));
        assert_eq!(of_language("nb_NO"), Some("no"));
        assert_eq!(ids(parse("fr\nde\nxx\nfr").unwrap()), ["fr", "de"]);
        assert!(parse("auto").is_none() && parse("").is_none());
    }

    #[test]
    fn files_of_the_system() {
        let debian = "# KEYBOARD CONFIGURATION FILE\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"de,us\"\n";
        assert_eq!(in_file(debian), Some("de,us"));
        let x11 = "Section \"InputClass\"\n        Option \"XkbLayout\" \"fr\"\n        Option \"XkbModel\" \"pc105\"\n";
        assert_eq!(in_file(x11), Some("fr"));
        assert_eq!(in_file("XKBLAYOUT=\"\"\n"), None);
    }
}
