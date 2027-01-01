//! What `.po` files say about the forms of a language, for new ones. Our glossaries have it for the languages that we have.

const ONE: &str = "nplurals=1; plural=0;";
const TWO: &str = "nplurals=2; plural=(n != 1);";
const FRENCH: &str = "nplurals=2; plural=(n > 1);";
const SLAVIC: &str = "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);";
const CZECH: &str = "nplurals=3; plural=(n==1 ? 0 : n>=2 && n<=4 ? 1 : 2);";

const ALL: [(&str, &str); 72] = [
    ("af", TWO),
    ("am", FRENCH),
    (
        "ar",
        "nplurals=6; plural=(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5);",
    ),
    ("az", TWO),
    ("be", SLAVIC),
    ("bg", TWO),
    ("bn", FRENCH),
    ("bs", SLAVIC),
    ("ca", TWO),
    ("cs", CZECH),
    (
        "cy",
        "nplurals=6; plural=(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n==3 ? 3 : n==6 ? 4 : 5);",
    ),
    ("da", TWO),
    ("de", TWO),
    ("el", TWO),
    ("en", TWO),
    ("eo", TWO),
    ("es", TWO),
    ("et", TWO),
    ("eu", TWO),
    ("fa", FRENCH),
    ("fi", TWO),
    ("fil", FRENCH),
    ("fr", FRENCH),
    (
        "ga",
        "nplurals=5; plural=(n==1 ? 0 : n==2 ? 1 : n>=3 && n<=6 ? 2 : n>=7 && n<=10 ? 3 : 4);",
    ),
    ("gl", TWO),
    ("gu", FRENCH),
    ("he", "nplurals=3; plural=(n==1 ? 0 : n==2 ? 1 : 2);"),
    ("hi", FRENCH),
    ("hr", SLAVIC),
    ("hu", TWO),
    ("hy", FRENCH),
    ("id", ONE),
    ("is", "nplurals=2; plural=(n%10!=1 || n%100==11);"),
    ("it", TWO),
    ("ja", ONE),
    ("ka", TWO),
    ("kk", TWO),
    ("km", ONE),
    ("kn", FRENCH),
    ("ko", ONE),
    ("ky", TWO),
    ("lo", ONE),
    (
        "lt",
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && (n%100<10 || n%100>=20) ? 1 : 2);",
    ),
    (
        "lv",
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n != 0 ? 1 : 2);",
    ),
    ("mk", "nplurals=2; plural=(n%10!=1 || n%100==11);"),
    ("ml", TWO),
    ("mn", TWO),
    ("mr", TWO),
    ("ms", ONE),
    ("my", ONE),
    ("ne", TWO),
    ("nl", TWO),
    ("no", TWO),
    ("pa", TWO),
    (
        "pl",
        "nplurals=3; plural=(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);",
    ),
    ("pt", TWO),
    (
        "ro",
        "nplurals=3; plural=(n==1 ? 0 : n==0 || (n%100>0 && n%100<20) ? 1 : 2);",
    ),
    ("ru", SLAVIC),
    ("sk", CZECH),
    (
        "sl",
        "nplurals=4; plural=(n%100==1 ? 0 : n%100==2 ? 1 : n%100==3 || n%100==4 ? 2 : 3);",
    ),
    ("sq", TWO),
    ("sr", SLAVIC),
    ("sv", TWO),
    ("sw", TWO),
    ("ta", TWO),
    ("te", TWO),
    ("th", ONE),
    ("tr", TWO),
    ("uk", SLAVIC),
    ("ur", TWO),
    ("vi", ONE),
    ("zh", ONE),
];

/// The line for a language, such as `pt-BR`
pub fn usual(code: &str) -> Option<&'static str> {
    if code.eq_ignore_ascii_case("pt-BR") {
        return Some(FRENCH);
    }
    let main = byo_kit::language::main_part(code);
    ALL.iter().find(|(c, _)| *c == main).map(|(_, line)| *line)
}

pub fn is_known(main: &str) -> bool {
    ALL.iter().any(|(c, _)| *c == main)
}

/// The codes to choose from, with the kinds that are common
pub fn codes() -> Vec<String> {
    let more = ["en-GB", "es-419", "pt-BR", "pt-PT", "zh-Hans", "zh-Hant"];
    let plain = ALL.iter().map(|(c, _)| *c);
    let plain = plain.filter(|c| !matches!(*c, "pt" | "zh"));
    plain.chain(more).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use byo_kit::localized::plural::Forms;

    use super::*;

    #[test]
    fn all_can_be_read() {
        for (code, line) in ALL {
            let forms = Forms::read(line).unwrap_or_else(|| panic!("{code}"));
            let count = line[9..10].parse::<usize>().unwrap();
            let used: std::collections::BTreeSet<_> =
                (0..1000).map(|n| forms.of(f64::from(n))).collect();
            assert_eq!(used.len(), count, "{code}");
            assert_eq!(used.last(), Some(&(count - 1)), "{code}");
        }
        assert_eq!(usual("pt-BR"), Some(FRENCH));
        assert_eq!(usual("zh_TW"), Some(ONE));
        assert!(usual("tlh").is_none());
    }
}
