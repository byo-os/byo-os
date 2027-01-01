//! What is shown in a font: letters, alphabets and pangrams.

use super::fonts::{Details, Family, SCRIPTS};
use byo_kit::tr_later;

/// Pangrams: what they are called in the menu, the script, and the text.
///
/// "Without" says which letters of the alphabet aren't in it.
// Not translated
static PANGRAMS: [(&str, &str, &str); 33] = [
    (
        tr_later!("English: fox"),
        "Latn",
        "The quick brown fox jumps over the lazy dog",
    ),
    (
        tr_later!("English: sphinx"),
        "Latn",
        "Sphinx of black quartz, judge my vow",
    ),
    (
        tr_later!("English: jugs"),
        "Latn",
        "Pack my box with five dozen liquor jugs",
    ),
    (
        tr_later!("German: boxers"),
        "Latn",
        "Victor jagt zwölf Boxkämpfer quer über den großen Sylter Deich",
    ),
    (
        tr_later!("German: dwarf"),
        "Latn",
        "Falsches Üben von Xylophonmusik quält jeden größeren Zwerg",
    ),
    // Without letters with accents
    (
        tr_later!("French: whisky"),
        "Latn",
        "Portez ce vieux whisky au juge blond qui fume",
    ),
    // Without some of the letters with accents
    (
        tr_later!("French: kiwis"),
        "Latn",
        "Voix ambiguë d’un cœur qui au zéphyr préfère les jattes de kiwis",
    ),
    (
        tr_later!("Spanish"),
        "Latn",
        "El veloz murciélago hindú comía feliz cardillo y kiwi. La cigüeña tocaba el saxofón \
         detrás del palenque de paja.",
    ),
    // Without K, W and Y, which only foreign words have
    (
        tr_later!("Portuguese"),
        "Latn",
        "Luís argüia à Júlia que «brações, fé, chá, óxido, pôr, zângão» eram palavras do português",
    ),
    // Without J, K, W, X and Y, which only foreign words have, and letters with accents
    (
        tr_later!("Italian"),
        "Latn",
        "Ma la volpe, col suo balzo, ha raggiunto il quieto Fido",
    ),
    (
        tr_later!("Dutch"),
        "Latn",
        "Pa’s wijze lynx bezag vroom het fikse aquaduct",
    ),
    (
        tr_later!("Danish"),
        "Latn",
        "Quizdeltagerne spiste jordbær med fløde, mens cirkusklovnen Walther spillede på xylofon",
    ),
    // Without Q, X and Z
    (
        tr_later!("Swedish"),
        "Latn",
        "Flygande bäckasiner söka hwila på mjuka tuvor",
    ),
    // Without some letters that only foreign words have
    (
        tr_later!("Finnish"),
        "Latn",
        "Albert osti fagotin ja töräytti puhkuvan melodian",
    ),
    (
        tr_later!("Icelandic"),
        "Latn",
        "Kæmi ný öxi hér, ykist þjófum nú bæði víl og ádrepa",
    ),
    (
        // Translators: The language of Poland
        tr_later!("Polish"),
        "Latn",
        "Pchnąć w tę łódź jeża lub ośm skrzyń fig",
    ),
    // All letters with accents, but not all others
    (
        tr_later!("Czech"),
        "Latn",
        "Příliš žluťoučký kůň úpěl ďábelské ódy",
    ),
    // Without a few ordinary letters, such as F and G
    (
        tr_later!("Slovak"),
        "Latn",
        "Kŕdeľ šťastných ďatľov učí pri ústí Váhu mĺkveho koňa obhrýzať kôru a žrať čerstvé mäso",
    ),
    // All letters with accents, but not all others
    (tr_later!("Hungarian"), "Latn", "Árvíztűrő tükörfúrógép"),
    (
        tr_later!("Croatian"),
        "Latn",
        "Gojazni đačić s biciklom drži hmelj i finu vatu u džepu nošnje",
    ),
    (
        tr_later!("Turkish"),
        "Latn",
        "Pijamalı hasta yağız şoföre çabucak güvendi",
    ),
    (
        tr_later!("Lithuanian"),
        "Latn",
        "Įlinkdama fechtuotojo špaga sublykčiojusi pragręžė apvalų arbūzą",
    ),
    // All letters with accents, but not all others
    (tr_later!("Esperanto"), "Latn", "Eĥoŝanĝo ĉiuĵaŭde"),
    (
        tr_later!("Russian"),
        "Cyrl",
        "Съешь же ещё этих мягких французских булок, да выпей чаю",
    ),
    (
        tr_later!("Ukrainian"),
        "Cyrl",
        "Жебракують філософи при ґанку церкви в Гадячі, ще й шатро їхнє п’яне знаємо",
    ),
    (
        tr_later!("Bulgarian"),
        "Cyrl",
        "Ах, чудна българска земьо, полюшвай цъфтящи жита",
    ),
    // Without ς, and ι only has an accent
    (
        tr_later!("Greek"),
        "Grek",
        "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία",
    ),
    // נ is only there as it is at the end of a word.
    (
        tr_later!("Hebrew"),
        "Hebr",
        "דג סקרן שט בים מאוכזב ולפתע מצא חברה",
    ),
    (
        tr_later!("Arabic"),
        "Arab",
        "نص حكيم له سر قاطع وذو شأن عظيم مكتوب على ثوب أخضر ومغلف بجلد أزرق",
    ),
    // Many letters, but not all
    (
        tr_later!("Hindi"),
        "Deva",
        "ऋषियों को सताने वाले दुष्ट राक्षसों के राजा रावण का सर्वनाश करने वाले विष्णुवतार भगवान \
         श्रीराम, अयोध्या के महाराज दशरथ के बड़े सपुत्र थे।",
    ),
    // Without ฃ and ฅ, which nobody uses any more
    (
        tr_later!("Thai"),
        "Thai",
        "เป็นมนุษย์สุดประเสริฐเลิศคุณค่า กว่าบรรดาฝูงสัตว์เดรัจฉาน จงฝ่าฟันพัฒนาวิชาการ อย่าล้างผลาญฤๅเข่นฆ่าบีฑาใคร \
         ไม่ถือโทษโกรธแช่งซัดฮึดฮัดด่า หัดอภัยเหมือนกีฬาอัชฌาสัย ปฏิบัติประพฤติกฎกำหนดใจ พูดจาให้จ๊ะๆ จ๋าๆ น่าฟังเอย",
    ),
    // The Iroha, with each sound of its time once, so without ん and marks for voiced sounds
    (
        tr_later!("Japanese"),
        "Jpan",
        "いろはにほへと ちりぬるを わかよたれそ つねならむ うゐのおくやま けふこえて あさきゆめみし ゑひもせす",
    ),
    // All 14 simple consonants, but not all vowels
    (tr_later!("Korean"), "Kore", "다람쥐 헌 쳇바퀴에 타고파"),
];

/// Chinese can't have pangrams. This is how the Thousand Character Classic begins, in which no
/// character is there twice.
static CHINESE: [(&str, &str, &str); 2] = [
    (
        tr_later!("Chinese, simplified"),
        "Hans",
        "天地玄黄，宇宙洪荒。日月盈昃，辰宿列张。",
    ),
    (
        tr_later!("Chinese, traditional"),
        "Hant",
        "天地玄黃，宇宙洪荒。日月盈昃，辰宿列張。",
    ),
];

/// All that can be in the menu
pub fn pangrams() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    PANGRAMS.iter().chain(&CHINESE)
}

/// Two typical letters of each script
static LETTERS: [(&str, &str); 32] = [
    ("Latn", "Aa"),
    ("Grek", "Ωω"),
    ("Cyrl", "Жж"),
    ("Armn", "Աա"),
    ("Hebr", "אב"),
    ("Arab", "أب"),
    ("Syrc", "ܐܒ"),
    ("Thaa", "ހށ"),
    ("Deva", "अआ"),
    ("Beng", "অআ"),
    ("Guru", "ਅਆ"),
    ("Gujr", "અઆ"),
    ("Orya", "ଅଆ"),
    ("Taml", "அஆ"),
    ("Telu", "అఆ"),
    ("Knda", "ಅಆ"),
    ("Mlym", "അആ"),
    ("Sinh", "අආ"),
    ("Thai", "กข"),
    ("Laoo", "ກຂ"),
    ("Tibt", "ཀཁ"),
    ("Mymr", "ကခ"),
    ("Geor", "აბ"),
    ("Ethi", "ሀለ"),
    ("Cher", "ᎠᎡ"),
    ("Khmr", "កខ"),
    ("Mong", "ᠠᠡ"),
    ("Jpan", "あア"),
    ("Kore", "한글"),
    ("Hans", "汉字"),
    ("Hant", "漢字"),
    ("Yiii", "ꀀꀁ"),
];

/// Alphabets, with capital letters first if there are any. The spaces are where lines can end.
static ALPHABETS: [(&str, &[&str]); 11] = [
    (
        "Latn",
        &["ABCDEFGHIJKLM NOPQRSTUVWXYZ", "abcdefghijklm nopqrstuvwxyz"],
    ),
    (
        "Grek",
        &["ΑΒΓΔΕΖΗΘΙΚΛΜ ΝΞΟΠΡΣΤΥΦΧΨΩ", "αβγδεζηθικλμ νξοπρσςτυφχψω"],
    ),
    (
        "Cyrl",
        &[
            "АБВГДЕЁЖЗИЙКЛМНОП РСТУФХЦЧШЩЪЫЬЭЮЯ",
            "абвгдеёжзийклмноп рстуфхцчшщъыьэюя",
        ],
    ),
    ("Hebr", &["אבגדהוזחטיכך למםנןסעפףצץקרשת"]),
    (
        "Arab",
        &["ا ب ت ث ج ح خ د ذ ر ز س ش ص ض ط ظ ع غ ف ق ك ل م ن ه و ي"],
    ),
    (
        "Deva",
        &[
            "अ आ इ ई उ ऊ ऋ ए ऐ ओ औ",
            "क ख ग घ ङ च छ ज झ ञ ट ठ ड ढ ण त थ द ध न प फ ब भ म य र ल व श ष स ह",
        ],
    ),
    ("Thai", &["กขฃคฅฆงจฉชซ ฌญฎฏฐฑฒณดตถ ทธนบปผฝพฟภม ยรลวศษสหฬอฮ"]),
    ("Geor", &["აბგდევზთიკლმნოპჟრ სტუფქღყშჩცძწჭხჯჰ"]),
    (
        "Jpan",
        &[
            "あいうえお かきくけこ さしすせそ たちつてと なにぬねの はひふへほ まみむめも やゆよ らりるれろ わをん",
            "アイウエオ カキクケコ サシスセソ タチツテト ナニヌネノ ハヒフヘホ マミムメモ ヤユヨ ラリルレロ ワヲン",
        ],
    ),
    ("Kore", &["가나다라마바사 아자차카타파하"]),
    ("Cher", &["ᎠᎡᎢᎣᎤᎥ ᎦᎧᎨᎩᎪᎫᎬ ᎭᎮᎯᎰᎱᎲ"]),
];

pub const DIGITS: &str = "0123456789";
pub const PUNCTUATION: &str = "! ? & @ # % $ € £ ( ) [ ] { } * + − = / . , : ; “ ” ‘ ’ « » … – —";

/// What is chosen to be read in all styles
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// Whatever fits the font best
    Best,
    /// What the font itself has for that
    Usual,
    /// What someone has typed
    Own,
    /// One of `pangrams`
    Pangram(usize),
}

fn is_picture(category: &str) -> bool {
    matches!(category, "symbols" | "emoji")
}

/// The script that a font was made for, as far as one can say.
pub fn main_script(scripts: &[String]) -> &str {
    // Most have Latin letters as well, but those for one other script are made for that.
    let codes = scripts.iter().map(String::as_str);
    let own: Vec<_> = codes
        .filter(|c| !["Latn", "Grek", "Cyrl"].contains(c))
        .collect();
    let is_eastern = |c: &&&str| ["Jpan", "Kore", "Hans", "Hant"].contains(*c);
    // Those that have all of Europe's letters are for everything.
    let has = |code: &str| scripts.iter().any(|s| s == code);
    let is_general = ["Latn", "Grek", "Cyrl"].into_iter().all(has);
    match (own.iter().find(is_eastern), own.as_slice()) {
        (Some(code), _) => code,
        (None, [code]) if !is_general => code,
        _ if scripts.iter().any(|s| s == "Latn") => "Latn",
        _ => scripts.first().map_or("Latn", String::as_str),
    }
}

/// What symbols are shown with, or a sentence in a script
fn sentence(category: &str, scripts: &[String]) -> &'static str {
    let code = main_script(scripts);
    match category {
        "emoji" => "😀 🐈 🌻 🍎 🚲 ⚽ 💡 ❤️",
        "symbols" => "← ↑ → ↓ ★ ☀ ☂ ✓ ✗ ♥",
        _ => {
            let known = pangrams().find(|p| p.1 == code).map(|p| p.2);
            let other = || SCRIPTS.iter().find(|s| s.0 == code).map(|s| s.2);
            known.or_else(other).unwrap_or_default()
        }
    }
}

/// A text for a font that nobody has chosen one for
pub fn sample(details: &Details) -> &str {
    match details.sample.as_str() {
        "" => sentence(&details.category, &details.scripts),
        sample => sample,
    }
}

/// Two large letters
pub fn letters(category: &str, scripts: &[String]) -> &'static str {
    let code = main_script(scripts);
    match category {
        "emoji" => "😀",
        "symbols" => "★→",
        _ => LETTERS.iter().find(|l| l.0 == code).map_or("Aa", |l| l.1),
    }
}

/// The alphabets for a specimen: that of the main script, and those that most fonts have as well
pub fn alphabets(details: &Details) -> Vec<(&'static str, &'static [&'static str])> {
    if is_picture(&details.category) {
        return Vec::new();
    }
    let main = main_script(&details.scripts);
    let has = |code: &str| details.scripts.iter().any(|s| s == code);
    let is_shown =
        |code: &str| code == main || (["Latn", "Grek", "Cyrl"].contains(&code) && has(code));
    let mut all: Vec<_> = ALPHABETS
        .iter()
        .filter(|a| is_shown(a.0))
        .copied()
        .collect();
    all.sort_by_key(|a| a.0 != main);
    all
}

/// Whether a font has digits and punctuation that say something about it
pub fn has_digits(details: &Details) -> bool {
    !is_picture(&details.category)
}

/// What a family is shown with in the list or the grid. `own` is what someone has typed.
pub fn of_family(family: &Family, shows: &str, own: &str) -> String {
    let (category, scripts) = (family.category.as_str(), family.scripts.as_slice());
    let code = main_script(scripts);
    match shows {
        "letters" => letters(category, scripts).to_owned(),
        "own" if !own.trim().is_empty() => own.trim().to_owned(),
        "alphabet" if !is_picture(category) => {
            let alphabet = ALPHABETS.iter().find(|a| a.0 == code);
            alphabet.map_or_else(|| sentence(category, scripts).to_owned(), |a| a.1.join(" "))
        }
        "name" => family.name.clone(),
        _ => sentence(category, scripts).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether all these letters are in a pangram, in whatever case.
    fn has_all(name: &str, letters: &str) {
        let text = pangrams().find(|p| p.0 == name).unwrap().2.to_lowercase();
        let missing: String = letters.chars().filter(|c| !text.contains(*c)).collect();
        assert_eq!(missing, "", "{name}");
    }

    #[test]
    fn pangrams_have_all_letters() {
        let latin = "abcdefghijklmnopqrstuvwxyz";
        for name in [
            "English: fox",
            "English: sphinx",
            "English: jugs",
            "French: whisky",
            "Spanish",
            "Dutch",
            "Danish",
        ] {
            has_all(name, latin);
        }
        has_all("German: boxers", &format!("{latin}äöüß"));
        has_all("German: dwarf", &format!("{latin}äöüß"));
        has_all("Danish", "æøå");
        has_all("Spanish", "áéíóúüñ");
        has_all("Polish", "aąbcćdeęfghijklłmnńoóprsśtuwyzźż");
        has_all("Turkish", "abcçdefgğhıijklmnoöprsştuüvyz");
        has_all("Czech", "áčďéěíňóřšťúůýž");
        has_all("Russian", "абвгдеёжзийклмнопрстуфхцчшщъыьэюя");
        has_all("Ukrainian", "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя");
        has_all("Bulgarian", "абвгдежзийклмнопрстуфхцчшщъьюя");
        has_all("Greek", "αβγδεζηθίκλμνξοπρστυφχψω");
        has_all("Hebrew", "אבגדהוזחטיכלמןסעפצקרשת");
        has_all(
            "Japanese",
            "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす",
        );
    }

    #[test]
    fn letters_fit_the_font() {
        let scripts = |list: &str| list.split(' ').map(str::to_owned).collect::<Vec<_>>();
        for (list, text) in [
            ("Latn Grek Cyrl", "Aa"),
            ("Latn Hebr", "אב"),
            ("Latn Grek Cyrl Hebr", "Aa"),
            ("Latn Cyrl Jpan Hans", "あア"),
            ("Cyrl", "Жж"),
            ("Latn Hebr Arab", "Aa"),
        ] {
            assert_eq!(letters("serif", &scripts(list)), text, "{list}");
        }
        assert_eq!(letters("symbols", &scripts("Latn")), "★→");
        for (code, _) in &ALPHABETS {
            assert!(SCRIPTS.iter().any(|s| s.0 == *code), "{code}");
        }
        assert!(pangrams().all(|p| SCRIPTS.iter().any(|s| s.0 == p.1)));
    }
}
