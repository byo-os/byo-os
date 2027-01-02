//! Names of languages, and which one the system has. Codes are such as `en-US`, whoever they are from.

pub(crate) mod chosen;

use crate::formats::capital;
use crate::localized::names;
use crate::tr;

/// Those that voices and dictation know, by what they are called
pub const LANGUAGES: [(&str, &str); 55] = [
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("gl", "Galician"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("hy", "Armenian"),
    ("id", "Indonesian"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ka", "Georgian"),
    ("kk", "Kazakh"),
    ("ko", "Korean"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("mk", "Macedonian"),
    ("mn", "Mongolian"),
    ("ms", "Malay"),
    ("ne", "Nepali"),
    ("nl", "Dutch"),
    ("no", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("sw", "Swahili"),
    ("ta", "Tamil"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese"),
];

/// `en` for `en-US`. Norwegian and Chinese have several codes for what is one language here.
pub fn main_part(code: &str) -> String {
    let part = code.split(['-', '_', '.', '@']).next().unwrap_or(code);
    match part.to_lowercase().as_str() {
        "nb" | "nn" => "no".to_owned(),
        "cmn" | "yue" => "zh".to_owned(),
        part => part.to_owned(),
    }
}

/// Such as `German (AT)`, or the code itself if nobody knows it
pub fn name(code: &str) -> String {
    if is_beta(code) {
        return "Mongolian (Traditional)".to_owned();
    }
    let main = main_part(code);
    let Some((_, name)) = LANGUAGES.iter().find(|(c, _)| *c == main) else {
        return code.to_owned();
    };
    match code.split_once(['-', '_']) {
        Some((_, rest)) => format!("{name} ({})", rest.replace(['_', '-'], ", ").to_uppercase()),
        None => (*name).to_owned(),
    }
}

/// The name of a language for a list, in the language of whoever reads it: `Alemão (Áustria)` for `de-AT`. What nobody
/// knows is its code. Those with several scripts are called by these, never by countries.
pub fn shown(code: &str) -> String {
    match plain(code).as_str() {
        "mn" => tr!("Mongolian (Cyrillic)").to_owned(),
        code if is_beta(code) => tr!("Mongolian (Traditional)").to_owned(),
        _ => usual_name(code),
    }
}

/// As CLDR has it
fn usual_name(code: &str) -> String {
    let code = plain(code);
    let of = |code: &str| names::of(names::Kind::Language, code);
    if let Some(name) = of(&code).or_else(|| of(&main_part(&code)).filter(|_| !code.contains('-')))
    {
        return capital(name);
    }
    let (main, rest) = code.split_once('-').unwrap_or((&code, ""));
    let Some(name) = of(main) else {
        return code.clone();
    };
    let part = |part: &str| country(&part.to_uppercase());
    let rest: Vec<_> = rest.split('-').map(part).collect();
    format!("{} ({})", capital(name), rest.join(", "))
}

/// What a language is called by those who speak it, such as `Português (Brasil)`
pub fn own_name(code: &str) -> String {
    if is_beta(code) {
        // CLDR has no names in it.
        return "ᠮᠣᠩᠭᠣᠯ".to_owned();
    }
    crate::localized::within(code, || usual_name(code))
}

/// The name of a country such as `BR`, in the language of whoever reads it
pub fn country(code: &str) -> String {
    let name = names::of(names::Kind::Country, code);
    name.map_or_else(|| code.to_owned(), str::to_owned)
}

/// The name of a currency such as `EUR`, in the same way
pub fn currency(code: &str) -> String {
    let name = names::of(names::Kind::Currency, code);
    name.map_or_else(|| code.to_owned(), capital)
}

/// `en-US` for `en_US.UTF-8`
pub fn plain(code: &str) -> String {
    let code = code.split(['.', '@']).next().unwrap_or(code);
    code.replace('_', "-")
}

/// Which one the system has
pub fn system() -> String {
    of_system().swap_remove(0)
}

/// What the environment says counts more than what people have chosen in the settings of the system, except for `LANG`, which
/// terminals there set by themselves, from the country. There is at least one.
fn of_system() -> Vec<String> {
    let var = |name: &str| of_environment(std::env::var(name).into_iter());
    if let Some(wanted) = var("LC_ALL").or_else(|| var("LC_MESSAGES")) {
        return vec![wanted];
    }
    let mut chosen = chosen::languages();
    if chosen.is_empty() {
        chosen.push(var("LANG").unwrap_or_else(|| "en-US".to_owned()));
    }
    chosen
}

/// The languages that someone wants, with the best first: what they have `chosen`, such as `pt-BR en`, or else those of
/// the system
pub fn wanted(chosen: &str) -> Vec<String> {
    let chosen = if chosen == "auto" { "" } else { chosen };
    let mut all: Vec<String> = Vec::new();
    for code in chosen.split([' ', ',']).map(plain) {
        let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
        if !code.is_empty() && code.chars().all(is_fine) && !all.contains(&code) {
            all.push(code);
        }
    }
    if !all.is_empty() {
        return all;
    }
    let several = std::env::var("LANGUAGE").unwrap_or_default();
    let several = several.split(':').filter(|l| !l.is_empty()).map(plain);
    let mut all = of_system();
    for code in several {
        if !all.contains(&code) {
            all.push(code);
        }
    }
    all
}

/// Whether it is written from right to left
pub fn is_rtl(code: &str) -> bool {
    let main = main_part(code);
    let of_language = [
        "ar", "he", "iw", "fa", "ur", "yi", "ps", "sd", "ug", "dv", "ckb", "syr",
    ];
    // Some have several scripts.
    let script = |names: &[&str]| code.split('-').any(|part| names.contains(&part));
    (of_language.contains(&&*main) && !script(&["Latn", "Deva"])) || script(&["Arab", "Hebr"])
}

/// Whether the first column is at the right if text in this language goes from top to bottom, as in books in Japanese and Chinese
pub fn is_from_right_in_columns(code: &str) -> bool {
    matches!(&*main_part(code), "ja" | "zh" | "ko")
}

/// Whether it is written from top to bottom, and then to the right, so that an interface for it is turned: Mongolian in
/// its own script, which has to be said as most of it is written in Cyrillic, and its relatives
pub fn is_vertical(code: &str) -> bool {
    code.split('-').any(|part| part == "Mong") || ["mnc", "sjo", "xwo"].contains(&&*main_part(code))
}

/// Our languages whose translations aren't complete yet, or weren't checked by people who read them
pub const BETA: [&str; 1] = ["mn-Mong"];

/// Whether it is one of [`BETA`], or a kind of one
pub fn is_beta(code: &str) -> bool {
    let is_kind = |rest: &str| rest.is_empty() || rest.starts_with('-');
    BETA.iter()
        .any(|b| code.strip_prefix(b).is_some_and(is_kind))
}

/// The language for texts that one of [`BETA`] doesn't have yet, if nobody has chosen one. Who reads the Mongolian script also reads Chinese in
/// some countries, and Cyrillic in others, so `country` decides if the code doesn't say one.
pub fn instead(code: &str, country: &str) -> Option<&'static str> {
    if !is_beta(code) {
        return None;
    }
    let own = code.split('-').skip(1).find(|p| p.len() == 2);
    match own.unwrap_or(country) {
        "MN" | "RU" => Some("mn"),
        _ => Some("zh-Hans"),
    }
}

/// The same languages, with what is missing in the first one said after it, if it is a [beta](is_beta) and nobody has chosen that
pub fn with_instead(mut all: Vec<String>, country: &str) -> Vec<String> {
    if let [only] = &all[..]
        && let Some(other) = instead(only, country)
    {
        all.push(other.to_owned());
    }
    all
}

fn of_environment(mut values: impl Iterator<Item = String>) -> Option<String> {
    values.find_map(|value| {
        let code = plain(&value);
        (!matches!(code.as_str(), "" | "C" | "POSIX")).then_some(code)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!(name("de_AT"), "German (AT)");
        assert_eq!(name("de"), "German");
        assert_eq!(name("nb-NO"), "Norwegian (NO)");
        assert_eq!(name("xx"), "xx");
        assert_eq!(main_part("en_US.UTF-8"), "en");
        let of = |all: &[&str]| of_environment(all.iter().map(|v| (*v).to_owned()));
        assert_eq!(
            of(&["", "C.UTF-8", "fr_CA.UTF-8"]).as_deref(),
            Some("fr-CA")
        );
        assert_eq!(of(&["C"]), None);
    }

    #[test]
    fn several() {
        assert_eq!(wanted("pt_BR.UTF-8 en pt-BR"), ["pt-BR", "en"]);
        assert_eq!(wanted("ja, \"x{"), ["ja"]);
        assert!(!wanted("auto").is_empty());
        assert!(is_rtl("he-IL") && is_rtl("ar") && is_rtl("pa-Arab"));
        assert!(!is_rtl("en") && !is_rtl("ar-Latn"));
    }

    #[test]
    fn names_by_script() {
        assert_eq!(shown("mn"), "Mongolian (Cyrillic)");
        assert_eq!(shown("mn-Mong"), "Mongolian (Traditional)");
        assert_eq!(own_name("mn-Mong"), "ᠮᠣᠩᠭᠣᠯ");
        assert_eq!(shown("ja"), "Japanese");
    }

    #[test]
    fn what_is_not_complete() {
        assert!(is_beta("mn-Mong") && is_beta("mn-Mong-CN"));
        assert!(!is_beta("mn") && !is_beta("mn-Mongx") && !is_beta("ja"));
        assert_eq!(instead("mn-Mong-MN", "CN"), Some("mn"));
        assert_eq!(instead("mn-Mong-CN", "MN"), Some("zh-Hans"));
        assert_eq!(instead("mn-Mong", "MN"), Some("mn"));
        assert_eq!(instead("mn-Mong", "US"), Some("zh-Hans"));
        assert_eq!(instead("mn", "MN"), None);
        let with = |all: &[&str]| {
            with_instead(all.iter().map(|l| (*l).to_owned()).collect(), "CN").join(" ")
        };
        assert_eq!(with(&["mn-Mong"]), "mn-Mong zh-Hans");
        assert_eq!(with(&["mn-Mong", "ja"]), "mn-Mong ja");
        assert_eq!(with(&["de"]), "de");
    }

    #[test]
    fn they_are_in_order() {
        assert!(LANGUAGES.is_sorted());
    }
}
