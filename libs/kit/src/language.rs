//! Names of languages, and which one the system has. Codes are such as `en-US`, whoever they are from.

/// Those that voices and dictation know, by what they are called
pub const LANGUAGES: [(&str, &str); 54] = [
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
    let main = main_part(code);
    let Some((_, name)) = LANGUAGES.iter().find(|(c, _)| *c == main) else {
        return code.to_owned();
    };
    match code.split_once(['-', '_']) {
        Some((_, rest)) => format!("{name} ({})", rest.replace(['_', '-'], ", ").to_uppercase()),
        None => (*name).to_owned(),
    }
}

/// `en-US` for `en_US.UTF-8`
pub fn plain(code: &str) -> String {
    let code = code.split(['.', '@']).next().unwrap_or(code);
    code.replace('_', "-")
}

/// Which one the system has, from its environment
pub fn system() -> String {
    let vars = ["LC_ALL", "LC_MESSAGES", "LANG"];
    of_environment(vars.iter().filter_map(|v| std::env::var(v).ok()))
}

fn of_environment(values: impl Iterator<Item = String>) -> String {
    let mut found = values.map(|v| plain(&v));
    let found = found.find(|v| !matches!(v.as_str(), "" | "C" | "POSIX"));
    found.unwrap_or_else(|| "en-US".to_owned())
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
        assert_eq!(of(&["", "C.UTF-8", "fr_CA.UTF-8"]), "fr-CA");
        assert_eq!(of(&[]), "en-US");
    }

    #[test]
    fn they_are_in_order() {
        assert!(LANGUAGES.is_sorted());
    }
}
