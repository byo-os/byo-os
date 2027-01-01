//! What is on the keys: the letters of each language, their variants, signs, and which layout someone needs. `byo-lock` has
//! this file, too, for its own keys, and `byo-preferences` for the names.

use std::sync::LazyLock;

/// What the keys of a layout are
#[derive(Debug, Clone, Copy)]
pub enum Script {
    /// They type exactly what is on them.
    Letters,
    /// They are those of an English keyboard, as an input method makes something else of them. This is what they are
    /// labeled with, for the key and the one with Shift.
    Places(fn(char) -> Option<char>),
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub id: &'static str,
    /// As its speakers call it, for the space bar
    pub name: &'static str,
    /// For the settings
    pub english: &'static str,
    /// What the keys type, or the keys of an English keyboard
    pub rows: &'static [&'static str],
    /// The same with Shift, if that isn't just the capital letters
    pub shifted: &'static [&'static str],
    pub script: Script,
    pub has_shift: bool,
    /// What comes first if a letter is held, before all the others that there are
    pub own: &'static [(char, &'static str)],
    pub currency: &'static str,
    /// For addresses
    pub domain: &'static str,
    /// The five signs next to each other that are used most
    pub marks: &'static str,
    /// What two spaces make of the first one
    pub stop: &'static str,
    pub digits: &'static str,
    /// The computer keyboard for it, in `tables.rs`
    pub table: &'static str,
}

const QWERTY: &[&str] = &["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const QWERTZ: &[&str] = &["qwertzuiop", "asdfghjkl", "yxcvbnm"];
const AZERTY: &[&str] = &["azertyuiop", "qsdfghjklm", "wxcvbn'"];
const NORDIC: &[(char, &str)] = &[('a', "åä"), ('o', "ö"), ('e', "é")];
const DANISH: &[(char, &str)] = &[('a', "åæ"), ('o', "ø"), ('e', "é")];

const USUAL: Layout = Layout {
    id: "",
    name: "",
    english: "",
    rows: QWERTY,
    shifted: &[],
    script: Script::Letters,
    has_shift: true,
    own: &[],
    currency: "€",
    domain: "",
    marks: ".,?!'",
    stop: ".",
    digits: "1234567890",
    table: "",
};

const fn letters(
    id: &'static str,
    name: &'static str,
    english: &'static str,
    rows: &'static [&'static str],
    own: &'static [(char, &'static str)],
    currency: &'static str,
    domain: &'static str,
) -> Layout {
    Layout {
        id,
        name,
        english,
        rows,
        own,
        currency,
        domain,
        table: id,
        ..USUAL
    }
}

/// Those that people can choose, sorted by what they call themselves, after English. The first is for everyone else.
#[rustfmt::skip]
static LANGUAGES: [Layout; 51] = [
    letters("en", "English", "English (US)", QWERTY,
        &[], "$", ""),
    letters("en-gb", "English (UK)", "English (UK)", QWERTY,
        &[], "£", ".co.uk"),
    letters("ca", "Català", "Catalan", &["qwertyuiop", "asdfghjklç", "zxcvbnm"],
        &[('a', "à"), ('c', "ç"), ('e', "èé"), ('i', "íï"), ('o', "òó"), ('u', "úü"), ('-', "·"), ('"', "«»")], "€", ".cat"),
    letters("cs", "Čeština", "Czech", QWERTZ,
        &[('a', "á"), ('c', "č"), ('d', "ď"), ('e', "ěé"), ('i', "í"), ('n', "ň"), ('o', "ó"), ('r', "ř"), ('s', "š"), ('t', "ť"), ('u', "ůú"), ('y', "ý"), ('z', "ž"), ('"', "„“")], "Kč", ".cz"),
    letters("da", "Dansk", "Danish", &["qwertyuiopå", "asdfghjklæø", "zxcvbnm"],
        DANISH, "kr", ".dk"),
    letters("de", "Deutsch", "German", &["qwertzuiopü", "asdfghjklöä", "yxcvbnm"],
        &[('a', "ä"), ('o', "ö"), ('u', "ü"), ('s', "ß"), ('"', "„“"), ('\'', "‚‘")], "€", ".de"),
    letters("de-ch", "Deutsch (Schweiz)", "German (Switzerland)", &["qwertzuiopü", "asdfghjklöä", "yxcvbnm"],
        &[('a', "äà"), ('o', "ö"), ('u', "ü"), ('e', "éè"), ('c', "ç"), ('"', "«»")], "Fr", ".ch"),
    letters("et", "Eesti", "Estonian", &["qwertyuiopü", "asdfghjklöä", "zxcvbnm"],
        &[('a', "ä"), ('o', "õö"), ('u', "ü"), ('s', "š"), ('z', "ž"), ('"', "„“")], "€", ".ee"),
    letters("es", "Español", "Spanish", &["qwertyuiop", "asdfghjklñ", "zxcvbnm"],
        &[('a', "á"), ('e', "é"), ('i', "í"), ('n', "ñ"), ('o', "ó"), ('u', "úü"), ('"', "«»")], "€", ".es"),
    letters("es-419", "Español (Latinoamérica)", "Spanish (Latin America)", &["qwertyuiop", "asdfghjklñ", "zxcvbnm"],
        &[('a', "á"), ('e', "é"), ('i', "í"), ('n', "ñ"), ('o', "ó"), ('u', "úü")], "$", ".com.mx"),
    letters("fr", "Français", "French", AZERTY,
        &[('a', "àâæ"), ('c', "ç"), ('e', "éèêë"), ('i', "îï"), ('o', "ôœ"), ('u', "ùûü"), ('y', "ÿ"), ('"', "«»")], "€", ".fr"),
    letters("fr-ca", "Français (Canada)", "French (Canada)", QWERTY,
        &[('a', "àâæ"), ('c', "ç"), ('e', "éèêë"), ('i', "îï"), ('o', "ôœ"), ('u', "ùûü"), ('y', "ÿ"), ('"', "«»")], "$", ".ca"),
    letters("fr-ch", "Français (Suisse)", "French (Switzerland)", QWERTZ,
        &[('a', "àâæ"), ('c', "ç"), ('e', "éèêë"), ('i', "îï"), ('o', "ôœ"), ('u', "ùûü"), ('y', "ÿ"), ('"', "«»")], "Fr", ".ch"),
    letters("hr", "Hrvatski", "Croatian", &["qwertzuiopšđ", "asdfghjklčćž", "yxcvbnm"],
        &[('c', "čć"), ('d', "đ"), ('s', "š"), ('z', "ž")], "€", ".hr"),
    Layout { table: "en", ..letters("id", "Indonesia", "Indonesian", QWERTY,
        &[], "Rp", ".id") },
    letters("is", "Íslenska", "Icelandic", &["qwertyuiopð", "asdfghjklæö", "zxcvbnmþ"],
        &[('a', "áæ"), ('d', "ð"), ('e', "é"), ('i', "í"), ('o', "óö"), ('t', "þ"), ('u', "ú"), ('y', "ý")], "kr", ".is"),
    letters("it", "Italiano", "Italian", QWERTY,
        &[('a', "à"), ('e', "èé"), ('i', "ì"), ('o', "ò"), ('u', "ù")], "€", ".it"),
    letters("lv", "Latviešu", "Latvian", QWERTY,
        &[('a', "ā"), ('c', "č"), ('e', "ē"), ('g', "ģ"), ('i', "ī"), ('k', "ķ"), ('l', "ļ"), ('n', "ņ"), ('s', "š"), ('u', "ū"), ('z', "ž")], "€", ".lv"),
    letters("lt", "Lietuvių", "Lithuanian", QWERTY,
        &[('a', "ą"), ('c', "č"), ('e', "ęė"), ('i', "į"), ('s', "š"), ('u', "ųū"), ('z', "ž"), ('"', "„“")], "€", ".lt"),
    letters("hu", "Magyar", "Hungarian", &["qwertzuiop", "asdfghjkléá", "yxcvbnm"],
        &[('a', "á"), ('e', "é"), ('i', "í"), ('o', "óöő"), ('u', "úüű"), ('"', "„”")], "Ft", ".hu"),
    letters("nl", "Nederlands", "Dutch", QWERTY,
        &[('e', "ëé"), ('i', "ïĳ"), ('a', "äá"), ('o', "öó"), ('u', "üú")], "€", ".nl"),
    letters("nl-be", "Nederlands (België)", "Dutch (Belgium)", AZERTY,
        &[('e', "ëéè"), ('i', "ïĳ"), ('a', "äà"), ('o', "öó"), ('u', "üù"), ('c', "ç")], "€", ".be"),
    letters("no", "Norsk", "Norwegian", &["qwertyuiopå", "asdfghjkløæ", "zxcvbnm"],
        DANISH, "kr", ".no"),
    letters("pl", "Polski", "Polish", QWERTY,
        &[('a', "ą"), ('c', "ć"), ('e', "ę"), ('l', "ł"), ('n', "ń"), ('o', "ó"), ('s', "ś"), ('z', "żź"), ('"', "„”")], "zł", ".pl"),
    letters("pt", "Português", "Portuguese", &["qwertyuiop", "asdfghjklç", "zxcvbnm"],
        &[('a', "ãáâà"), ('c', "ç"), ('e', "éê"), ('i', "í"), ('o', "õóô"), ('u', "ú"), ('"', "«»")], "€", ".pt"),
    letters("pt-br", "Português (Brasil)", "Portuguese (Brazil)", &["qwertyuiop", "asdfghjklç", "zxcvbnm"],
        &[('a', "ãáâà"), ('c', "ç"), ('e', "éê"), ('i', "í"), ('o', "õóô"), ('u', "ú")], "$", ".com.br"),
    letters("ro", "Română", "Romanian", QWERTY,
        &[('a', "ăâ"), ('i', "î"), ('s', "ș"), ('t', "ț"), ('"', "„”")], "lei", ".ro"),
    letters("sq", "Shqip", "Albanian", &["qwertzuiopç", "asdfghjklë", "yxcvbnm"],
        &[('c', "ç"), ('e', "ë")], "L", ".al"),
    letters("sl", "Slovenščina", "Slovenian", &["qwertzuiopš", "asdfghjklčž", "yxcvbnm"],
        &[('c', "čć"), ('s', "š"), ('z', "ž"), ('d', "đ")], "€", ".si"),
    letters("sk", "Slovenčina", "Slovak", QWERTZ,
        &[('a', "áä"), ('c', "č"), ('d', "ď"), ('e', "é"), ('i', "í"), ('l', "ľĺ"), ('n', "ň"), ('o', "óô"), ('r', "ŕ"), ('s', "š"), ('t', "ť"), ('u', "ú"), ('y', "ý"), ('z', "ž"), ('"', "„“")], "€", ".sk"),
    letters("sr-latn", "Srpski (latinica)", "Serbian (Latin)", &["qwertzuiopšđ", "asdfghjklčćž", "yxcvbnm"],
        &[('c', "čć"), ('d', "đ"), ('s', "š"), ('z', "ž")], "din", ".rs"),
    letters("fi", "Suomi", "Finnish", &["qwertyuiopå", "asdfghjklöä", "zxcvbnm"],
        NORDIC, "€", ".fi"),
    letters("sv", "Svenska", "Swedish", &["qwertyuiopå", "asdfghjklöä", "zxcvbnm"],
        NORDIC, "kr", ".se"),
    letters("tr", "Türkçe", "Turkish", &["qwertyuıopğü", "asdfghjklşi", "zxcvbnmöç"],
        &[('a', "â"), ('c', "ç"), ('g', "ğ"), ('i', "ıî"), ('ı', "iî"), ('o', "ö"), ('s', "ş"), ('u', "üû")], "₺", ".com.tr"),
    Layout { marks: ".,;!'", ..letters("el", "Ελληνικά", "Greek", &["ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"],
        &[('α', "ά"), ('ε', "έ"), ('η', "ή"), ('ι', "ίϊΐ"), ('ο', "ό"), ('υ', "ύϋΰ"), ('ω', "ώ"), ('"', "«»")], "€", ".gr") },
    letters("be", "Беларуская", "Belarusian", &["йцукенгшўзх", "фывапролджэ", "ячсмітьбю"],
        &[('е', "ё"), ('ь', "’'"), ('"', "«»")], "Br", ".by"),
    letters("bg", "Български", "Bulgarian", &["уеишщксдзц", "ьяаожгтнвмч", "юйъэфхпрлб"],
        &[('и', "ѝ"), ('"', "„“")], "лв", ".bg"),
    Layout { table: "bg-phonetic", ..letters("bg-phonetic", "Български (фонетична)", "Bulgarian (Phonetic)", &["явертъуиопч", "асдфгхйклшщ", "зьцжбнмю"],
        &[('и', "ѝ"), ('"', "„“")], "лв", ".bg") },
    letters("kk", "Қазақша", "Kazakh", &["әіңғүұқөһ", "йцукенгшщзх", "фывапролджэ", "ячсмитьбю"],
        &[('е', "ё"), ('ь', "ъ"), ('"', "«»")], "₸", ".kz"),
    letters("mk", "Македонски", "Macedonian", &["љњертѕуиопш", "асдфгхјклчќ", "зџцвбнмѓж"],
        &[('е', "ѐ"), ('и', "ѝ"), ('"', "„“")], "ден", ".mk"),
    letters("ru", "Русский", "Russian", &["йцукенгшщзх", "фывапролджэ", "ячсмитьбю"],
        &[('е', "ё"), ('ь', "ъ"), ('"', "«»")], "₽", ".ru"),
    letters("sr", "Српски", "Serbian", &["љњертзуиопш", "асдфгхјклчћ", "џцвбнмђж"],
        &[('"', "„“")], "дин", ".rs"),
    letters("uk", "Українська", "Ukrainian", &["йцукенгшщзхї", "фівапролджє", "ячсмитьбю"],
        &[('г', "ґ"), ('ь', "’'"), ('"', "«»")], "₴", ".ua"),
    Layout { shifted: &["ქჭეღთყუიოპ", "აშდფგჰჟკლ", "ძხჩვბნმ"], ..letters("ka", "ქართული", "Georgian", &["ქწერტყუიოპ", "ასდფგჰჯკლ", "ზხცვბნმ"],
        &[('"', "„“")], "₾", ".ge") },
    Layout { marks: "։,՞՜՛", stop: "։", ..letters("hy", "Հայերեն", "Armenian", &["էթփձջրչճժծ", "քոեռտըւիօպ", "ասդֆգհյկլխ", "զղցվբնմշ"],
        &[('ե', "և"), ('"', "«»")], "֏", ".am") },
    Layout { has_shift: false, ..letters("he", "עברית", "Hebrew", &["קראטוןםפ", "שדגכעיחלךף", "זסבהנמצתץ"],
        &[('\'', "׳"), ('"', "״"), ('-', "־")], "₪", ".co.il") },
    Layout { has_shift: false, marks: ".،؟!؛", digits: "١٢٣٤٥٦٧٨٩٠", ..letters("ar", "العربية", "Arabic", &["ضصثقفغعهخحج", "شسيبلاتنمك", "ءظطذدزروةى"],
        &[('ا', "أإآٱ"), ('و', "ؤ"), ('ي', "ئى"), ('ى', "ئ"), ('ه', "ة"), ('ك', "گ"), ('ف', "ڤ"), ('ج', "چ"), ('ب', "پ"), ('ز', "ژ"), ('ء', "أإؤئ"), ('.', "\u{64e}\u{64b}\u{64f}\u{64c}\u{650}\u{64d}\u{651}\u{652}"), ('"', "«»")], "$", ".com") },
    Layout { has_shift: false, marks: ".،؟!؛", digits: "۱۲۳۴۵۶۷۸۹۰", ..letters("fa", "فارسی", "Persian", &["ضصثقفغعهخحجچ", "شسیبلاتنمکگ", "ظطژزرذدپوئ\u{200c}"],
        &[('ا', "آأإ"), ('و', "ؤ"), ('ی', "ئي"), ('ک', "ك"), ('ه', "ةۀ"), ('ئ', "ءأؤ"), ('.', "\u{64e}\u{64b}\u{64f}\u{64c}\u{650}\u{64d}\u{651}\u{652}"), ('"', "«»")], "﷼", ".ir") },
    Layout { shifted: &["\u{652}ؤ\u{670}ڑٹ\u{64e}ئ\u{650}ۃ\u{64f}", "آصڈ\u{651}غھضخ\u{654}", "ذژثظۂںۓ"], marks: "۔،؟!؛", stop: "۔", ..letters("ur", "اردو", "Urdu", &["قوعرتےءیہپ", "اسدفگحجکل", "زشچطبنم"],
        &[('ا', "آأ"), ('ی', "ئي"), ('"', "“”")], "₨", ".pk") },
    Layout { shifted: &["औऐआईऊभङघधझढ", "ओएअइउफऱखथछठ", "ऑ\u{901}ण\u{903}ऴळशष\u{943}"], marks: "।,?!'", stop: "।", ..letters("hi", "हिन्दी", "Hindi", &["\u{94c}\u{948}\u{93e}\u{940}\u{942}बहगदजड", "\u{94b}\u{947}\u{94d}\u{93f}\u{941}परकतचट", "\u{949}\u{902}मनवलसयञ"],
        &[('क', "\u{958}"), ('ख', "\u{959}"), ('ग', "\u{95a}"), ('ज', "\u{95b}"), ('ड', "\u{95c}"), ('ढ', "\u{95d}"), ('फ', "\u{95e}"), ('र', "ऋ\u{943}")], "₹", ".in") },
    Layout { shifted: &["+๑๒๓๔\u{e39}฿๕๖๗๘๙", "๐\"ฎฑธ\u{e4d}\u{e4a}ณฯญฐ,", "ฤฆฏโฌ\u{e47}\u{e4b}ษศซ.ฅ", "()ฉฮ\u{e3a}\u{e4c}?ฒฬฦ"], stop: "", ..letters("th", "ไทย", "Thai", &["ๅ/-ภถ\u{e38}\u{e36}คตจขช", "ๆไำพะ\u{e31}\u{e35}รนยบล", "ฟหกดเ\u{e49}\u{e48}าสวงฃ", "ผปแอ\u{e34}\u{e37}ทมใฝ"],
        &[], "฿", ".co.th") },
];

/// Other places for the letters, which every language with Latin letters can have: `fr+dvorak`. What has no key then can be
/// had by holding one.
#[rustfmt::skip]
pub const ARRANGEMENTS: [(&str, &str, &[&str]); 7] = [
    ("qwerty", "QWERTY", QWERTY),
    ("qwertz", "QWERTZ", QWERTZ),
    ("azerty", "AZERTY", AZERTY),
    ("dvorak", "Dvorak", &["',.pyfgcrl", "aoeuidhtns", "qjkxbmwvz"]),
    ("colemak", "Colemak", &["qwfpgjluy'", "arstdhneio", "zxcvbkm"]),
    ("colemak-dh", "Colemak-DH", &["qwfpbjluy'", "arstgmneio", "zxcdvkh"]),
    ("bepo", "BÉPO", &["bépoèvdljzw", "auiectsrnm", "àyxkqghfç"]),
];

/// What the usual places of the letters of a language are called, where they have a name
#[allow(dead_code, reason = "only the settings show it")]
pub fn usual_name(id: &str) -> Option<&'static str> {
    let first = find(id)?.rows.first()?;
    Some(match id {
        "pt-br" => "ABNT2",
        "tr" => "Turkish Q",
        "bg" => "BDS",
        "bg-phonetic" => "Phonetic",
        "he" => "SI 1452",
        _ if first.starts_with("qwerty") => "QWERTY",
        _ if first.starts_with("qwertz") => "QWERTZ",
        _ if first.starts_with("azerty") => "AZERTY",
        _ if first.starts_with("йцукен") => "ЙЦУКЕН",
        _ => return None,
    })
}

/// The arrangements that differ from the usual one of a language, and what they are called next to that
#[allow(dead_code, reason = "only the settings show it")]
pub fn others(id: &str) -> Vec<(&'static str, String)> {
    let Some(usual) = find(id).filter(|l| l.has_latin()) else {
        return Vec::new();
    };
    let name_of = |(other, name, _): &(&'static str, &str, _)| {
        let layout = find(&format!("{id}+{other}"))?;
        if (layout.rows, layout.table) == (usual.rows, usual.table) {
            return None;
        }
        let whose = match *other {
            "qwerty" => "US".to_owned(),
            "qwertz" => byo_kit::language::shown("de"),
            "azerty" => byo_kit::language::shown("fr"),
            _ => String::new(),
        };
        let is_same = usual_name(id) == Some(*name) && !whose.is_empty();
        let name = match is_same {
            true => format!("{name} ({whose})"),
            false => (*name).to_owned(),
        };
        Some((*other, name))
    };
    ARRANGEMENTS.iter().filter_map(name_of).collect()
}

/// All of them, first those without another arrangement
pub static LAYOUTS: LazyLock<Vec<Layout>> = LazyLock::new(|| {
    let own = |text: String| &*Box::leak(text.into_boxed_str());
    let mut all = LANGUAGES.to_vec();
    for language in LANGUAGES.iter().filter(|l| l.has_latin()) {
        all.extend(ARRANGEMENTS.iter().map(|(id, name, rows)| Layout {
            id: own(format!("{}+{id}", language.id)),
            name: own(format!("{} ({name})", language.name)),
            english: own(format!("{}, {name}", language.english)),
            rows,
            table: match *id {
                "qwerty" => "en",
                "qwertz" => "de",
                "azerty" => "fr",
                _ => own(format!("+{id}")),
            },
            ..*language
        }));
    }
    all
});

/// Those without another arrangement, for a list of languages
pub fn languages() -> &'static [Layout] {
    &LANGUAGES
}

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
        currency,
        domain,
        table: "en",
        ..USUAL
    }
}

const FOUR_ROWS: &[&str] = &["1234567890", "qwertyuiop", "asdfghjkl;'", "zxcvbnm,./"];

/// Those of the sources of `byo-input`, by their names there
#[rustfmt::skip]
pub static SOURCES: [Layout; 6] = [
    Layout { table: "korean", ..places("korean", "한국어", QWERTY, two_sets, true, "₩", ".kr") },
    Layout { table: "korean", ..places("korean-3", "한국어 (세벌식)", FOUR_ROWS, three_sets, true, "₩", ".kr") },
    Layout { table: "japanese", ..places("japanese", "日本語", &["qwertyuiop", "asdfghjkl-", "zxcvbnm"], romaji, true, "¥", ".jp") },
    places("pinyin", "简体拼音", QWERTY, same, true, "¥", ".cn"),
    places("pinyin-traditional", "繁體拼音", QWERTY, same, true, "$", ".tw"),
    places("zhuyin", "注音", &["1234567890-", "qwertyuiop", "asdfghjkl;", "zxcvbnm,./"], zhuyin, false, "$", ".tw"),
];

pub fn find(id: &str) -> Option<&'static Layout> {
    // Most have none of the other arrangements, and need no list of those.
    let all = LANGUAGES.iter().find(|l| l.id == id);
    all.or_else(|| LAYOUTS.iter().find(|l| l.id == id))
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
const VARIANTS: [(char, &str); 40] = [
    ('a', "àáâäæãåāą"), ('c', "çćč"), ('d', "ďđð"), ('e', "éèêëēęě"), ('g', "ğģ"), ('i', "íìîïīįı"), ('k', "ķ"),
    ('l', "łľļ"), ('n', "ñńňņ"), ('o', "óòôöõøœōő"), ('r', "řŕ"), ('s', "ßśšșş"), ('t', "ťțþ"), ('ı', "i"), ('u', "úùûüūůű"), ('y', "ýÿ"),
    ('z', "žźż"),
    ('0', "°"), ('-', "–—·"), ('/', "\\"), ('$', "€£¥₩¢"), ('€', "$£¥₩¢"), ('£', "$€¥₩¢"), ('¥', "$€£₩¢"), ('₩', "$€£¥¢"),
    ('&', "§"), ('"', "“”„«»"), ('.', "…"), ('?', "¿"), ('!', "¡"), ('\'', "’‘‚‹›`"), ('%', "‰"), ('=', "≠≈"), ('+', "±"),
    ('<', "≤«‹"), ('>', "≥»›"), ('*', "×"), ('•', "·"), ('#', "№"), ('^', "↑"),
];

impl Layout {
    /// Those that the language itself uses
    pub fn own_variants(&self, of: char) -> Vec<char> {
        let small = of.to_lowercase().next().unwrap_or(of);
        let own = self.own.iter().find(|(c, _)| *c == small);
        let own = own.into_iter().flat_map(|(_, all)| all.chars());
        match of.is_uppercase() {
            true => own.filter_map(|c| self.large(c)).collect(),
            false => own.collect(),
        }
    }

    /// What holding a letter offers, those of the language first. The letter itself isn't among them.
    pub fn variants(&self, of: char) -> Vec<char> {
        let digit = self.digits.chars().position(|d| d == of);
        if let Some(digit) = digit.filter(|_| !of.is_ascii_digit()) {
            return "1234567890".chars().skip(digit).take(1).collect();
        }
        let is_large = of.is_uppercase();
        let small = match of {
            'I' if self.is_turkish() => 'ı',
            'İ' => 'i',
            _ => of.to_lowercase().next().unwrap_or(of),
        };
        let own = self.own.iter().find(|(c, _)| *c == small);
        let others = VARIANTS.iter().find(|(c, _)| *c == small);
        let mut all: Vec<char> = Vec::new();
        let found = [own, others].into_iter().flatten();
        for one in found.flat_map(|(_, all)| all.chars()) {
            // What has a key of its own doesn't have to be here, too.
            let has_key = self.is_plain() && self.rows.iter().any(|r| r.contains(one));
            if one != small
                && !all.contains(&one)
                && (!has_key || self.own.iter().any(|(_, o)| o.contains(one)))
            {
                all.push(one);
            }
        }
        if is_large {
            all = all.into_iter().filter_map(|c| self.large(c)).collect();
        }
        all
    }

    /// Whether its keys type what is on them, without an input method
    pub fn is_plain(&self) -> bool {
        matches!(self.script, Script::Letters)
    }

    /// Whether it has the letters for addresses and most passwords
    pub fn has_latin(&self) -> bool {
        self.is_plain() && self.rows.iter().any(|r| r.contains('a'))
    }

    /// Whether sentences begin with another letter
    pub fn has_capitals(&self) -> bool {
        self.is_plain() && self.has_shift && self.shifted.is_empty()
    }

    /// What separates whole numbers from the rest
    pub fn decimal(&self) -> char {
        let language = self.id.split('+').next().unwrap_or_default();
        match language {
            "en" | "en-gb" | "es-419" | "de-ch" | "fr-ch" | "he" | "ar" | "fa" | "ur" | "hi"
            | "th" => '.',
            _ if !self.is_plain() => '.',
            _ => ',',
        }
    }

    fn is_turkish(&self) -> bool {
        self.id.split('+').next() == Some("tr")
    }

    /// The capital letter, as this language has it
    pub fn large(&self, letter: char) -> Option<char> {
        match letter {
            'i' if self.is_turkish() => Some('İ'),
            'ı' if self.is_turkish() => Some('I'),
            _ => large(letter),
        }
    }

    /// What a key types with Shift
    pub fn with_shift(&self, key: char) -> char {
        for (row, shifted) in self.rows.iter().zip(self.shifted) {
            if let Some(at) = row.chars().position(|c| c == key) {
                return shifted.chars().nth(at).unwrap_or(key);
            }
        }
        self.large(key).unwrap_or(key)
    }
}

/// What is on a key for a character that one couldn't see otherwise
pub fn label(character: char) -> String {
    match character {
        '\u{200c}' => "⎸⎹".to_owned(),
        '\u{200d}' => "⁀".to_owned(),
        // They are written above, below or next to a letter.
        '\u{300}'..='\u{36f}'
        | '\u{64b}'..='\u{65f}'
        | '\u{670}'
        | '\u{591}'..='\u{5c7}'
        | '\u{900}'..='\u{903}'
        | '\u{93a}'..='\u{93c}'
        | '\u{93e}'..='\u{94f}'
        | '\u{962}'..='\u{963}'
        | '\u{e31}'
        | '\u{e34}'..='\u{e3a}'
        | '\u{e47}'..='\u{e4e}' => format!("◌{character}"),
        _ => character.to_string(),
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
        "at" => "de",
        "ch" => "de-ch",
        "be" => "nl-be",
        "latam" => "es-419",
        "br" => "pt-br",
        "ca" => "fr-ca",
        "cz" => "cs",
        "se" => "sv",
        "dk" => "da",
        "ee" => "et",
        "si" => "sl",
        "ba" => "hr",
        "al" => "sq",
        "rs" => "sr",
        "gr" => "el",
        "ua" => "uk",
        "by" => "be",
        "kz" => "kk",
        "il" => "he",
        "ara" => "ar",
        "ir" => "fa",
        "pk" => "ur",
        "in" => "hi",
        "ge" => "ka",
        "am" => "hy",
        "us(dvorak)" => "en+dvorak",
        "us(colemak)" => "en+colemak",
        "us(colemak_dh)" => "en+colemak-dh",
        "fr(bepo)" => "fr+bepo",
        // These are languages, or countries that are called like other languages.
        "de" | "fr" | "es" | "pt" | "it" | "nl" | "fi" | "no" | "is" | "pl" | "sk" | "hu"
        | "ro" | "hr" | "tr" | "lv" | "lt" | "ru" | "bg" | "mk" | "th" => find(name)?.id,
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
        ("de", "CH" | "LI") => "de-ch",
        ("fr", "CA") => "fr-ca",
        ("fr", "CH") => "fr-ch",
        ("nl", "BE") => "nl-be",
        ("es", country) if !matches!(country, "" | "ES") => "es-419",
        ("bs", _) => "hr",
        ("sr", _) if name.contains("Latn") || name.contains("latin") => "sr-latn",
        ("ko" | "ja" | "zh", _) => return None,
        _ => LANGUAGES.iter().find(|l| l.id == language)?.id,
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
        found.push(&LANGUAGES[0]);
    }
    found
}

/// With English at the end if none of them has the letters for addresses and most passwords
pub fn with_latin(mut layouts: Vec<&'static Layout>) -> Vec<&'static Layout> {
    if !layouts.iter().any(|l| l.has_latin()) {
        layouts.push(&LANGUAGES[0]);
    }
    layouts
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
        for layout in LAYOUTS.iter() {
            let all = layout.rows.concat();
            for letter in all.chars() {
                assert_eq!(all.matches(letter).count(), 1, "{} {letter}", layout.id);
            }
            if layout.has_latin() {
                assert!(('a'..='z').all(|c| all.contains(c)), "{}", layout.id);
            }
            assert!(matches!(layout.rows.len(), 3 | 4), "{}", layout.id);
            assert!(layout.rows.iter().all(|r| r.chars().count() <= 12));
            assert_eq!(layout.marks.chars().count(), 5, "{}", layout.id);
            assert_eq!(layout.digits.chars().count(), 10, "{}", layout.id);
            for (row, shifted) in layout.rows.iter().zip(layout.shifted) {
                assert_eq!(
                    row.chars().count(),
                    shifted.chars().count(),
                    "{}",
                    layout.id
                );
            }
        }
        // What a key of its own has in one arrangement can be held in the others.
        for language in LANGUAGES.iter().filter(|l| l.has_latin()) {
            let dvorak = find(&format!("{}+dvorak", language.id)).unwrap();
            for letter in language.rows.concat().chars().filter(|c| !c.is_ascii()) {
                let has = |c| dvorak.variants(c).contains(&letter);
                assert!(('a'..='z').any(has), "{} {letter}", language.id);
            }
        }
    }

    #[test]
    fn arrangements_have_names_of_their_own() {
        assert_eq!(usual_name("pt-br"), Some("ABNT2"));
        assert_eq!((usual_name("de"), usual_name("th")), (Some("QWERTZ"), None));
        assert!(!others("en").iter().any(|o| o.0 == "qwerty"));
        assert!(others("da").contains(&("qwerty", "QWERTY (US)".to_owned())));
        for language in languages().iter().filter(|l| l.has_latin()) {
            let mut names: Vec<_> = others(language.id).into_iter().map(|o| o.1).collect();
            names.push(usual_name(language.id).expect(language.id).to_owned());
            let count = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), count, "{} {names:?}", language.id);
        }
    }

    #[test]
    fn letters_with_shift() {
        let with_shift = |id, c| find(id).unwrap().with_shift(c);
        assert_eq!((with_shift("tr", 'i'), with_shift("tr", 'ı')), ('İ', 'I'));
        assert_eq!((with_shift("de", 'i'), with_shift("ru", 'ж')), ('I', 'Ж'));
        assert_eq!((with_shift("ka", 'წ'), with_shift("ka", 'რ')), ('ჭ', 'ღ'));
        assert_eq!((with_shift("th", 'ก'), with_shift("he", 'ק')), ('ฏ', 'ק'));
        assert_eq!(find("tr").unwrap().variants('I').first(), Some(&'İ'));
        assert_eq!(find("ar").unwrap().variants('٣'), ['3']);
        assert!(!find("hi").unwrap().has_capitals() && find("el").unwrap().has_capitals());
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
        for layout in LAYOUTS.iter() {
            for letter in layout.rows.concat().chars() {
                assert!(
                    layout.variants(letter).len() <= 11,
                    "{} {letter}",
                    layout.id
                );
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
        assert_eq!(of_language("es_AR.UTF-8"), Some("es-419"));
        assert_eq!(of_language("uk_UA.UTF-8"), Some("uk"));
        assert_eq!(ids(guess("us,ru", "")), ["en", "ru"]);
        // Belarusian and Belgium, and Ukrainian and the United Kingdom
        assert_eq!(
            ids(guess("by,be,ua,uk", "")),
            ["be", "nl-be", "uk", "en-gb"]
        );
        assert_eq!(ids(parse("fr+dvorak fr").unwrap()), ["fr+dvorak", "fr"]);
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
