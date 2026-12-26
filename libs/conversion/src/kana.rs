//! Kana: from latin letters while they are typed, and to the other forms they can have.

#[rustfmt::skip]
const TABLE: &[(&str, &str)] = &[
    ("a", "あ"), ("i", "い"), ("u", "う"), ("e", "え"), ("o", "お"),
    ("ka", "か"), ("ki", "き"), ("ku", "く"), ("ke", "け"), ("ko", "こ"),
    ("ca", "か"), ("ci", "し"), ("cu", "く"), ("ce", "せ"), ("co", "こ"),
    ("qu", "く"), ("qa", "くぁ"), ("qi", "くぃ"), ("qe", "くぇ"), ("qo", "くぉ"),
    ("ga", "が"), ("gi", "ぎ"), ("gu", "ぐ"), ("ge", "げ"), ("go", "ご"),
    ("sa", "さ"), ("si", "し"), ("shi", "し"), ("su", "す"), ("se", "せ"), ("so", "そ"),
    ("za", "ざ"), ("zi", "じ"), ("ji", "じ"), ("zu", "ず"), ("ze", "ぜ"), ("zo", "ぞ"),
    ("ta", "た"), ("ti", "ち"), ("chi", "ち"), ("tu", "つ"), ("tsu", "つ"), ("te", "て"), ("to", "と"),
    ("da", "だ"), ("di", "ぢ"), ("du", "づ"), ("de", "で"), ("do", "ど"),
    ("na", "な"), ("ni", "に"), ("nu", "ぬ"), ("ne", "ね"), ("no", "の"),
    ("n", "ん"), ("nn", "ん"), ("n'", "ん"), ("xn", "ん"),
    ("ha", "は"), ("hi", "ひ"), ("hu", "ふ"), ("fu", "ふ"), ("he", "へ"), ("ho", "ほ"),
    ("ba", "ば"), ("bi", "び"), ("bu", "ぶ"), ("be", "べ"), ("bo", "ぼ"),
    ("pa", "ぱ"), ("pi", "ぴ"), ("pu", "ぷ"), ("pe", "ぺ"), ("po", "ぽ"),
    ("ma", "ま"), ("mi", "み"), ("mu", "む"), ("me", "め"), ("mo", "も"),
    ("ya", "や"), ("yu", "ゆ"), ("yo", "よ"), ("ye", "いぇ"),
    ("ra", "ら"), ("ri", "り"), ("ru", "る"), ("re", "れ"), ("ro", "ろ"),
    ("wa", "わ"), ("wo", "を"), ("wi", "うぃ"), ("we", "うぇ"), ("wu", "う"),
    ("wyi", "ゐ"), ("wye", "ゑ"), ("wha", "うぁ"), ("whi", "うぃ"), ("whe", "うぇ"), ("who", "うぉ"),
    ("va", "ゔぁ"), ("vi", "ゔぃ"), ("vu", "ゔ"), ("ve", "ゔぇ"), ("vo", "ゔぉ"), ("vyu", "ゔゅ"),
    ("fa", "ふぁ"), ("fi", "ふぃ"), ("fe", "ふぇ"), ("fo", "ふぉ"), ("fyu", "ふゅ"),
    ("kya", "きゃ"), ("kyi", "きぃ"), ("kyu", "きゅ"), ("kye", "きぇ"), ("kyo", "きょ"),
    ("kwa", "くぁ"), ("gwa", "ぐぁ"),
    ("gya", "ぎゃ"), ("gyi", "ぎぃ"), ("gyu", "ぎゅ"), ("gye", "ぎぇ"), ("gyo", "ぎょ"),
    ("sya", "しゃ"), ("syi", "しぃ"), ("syu", "しゅ"), ("sye", "しぇ"), ("syo", "しょ"),
    ("sha", "しゃ"), ("shu", "しゅ"), ("she", "しぇ"), ("sho", "しょ"),
    ("zya", "じゃ"), ("zyi", "じぃ"), ("zyu", "じゅ"), ("zye", "じぇ"), ("zyo", "じょ"),
    ("jya", "じゃ"), ("jyi", "じぃ"), ("jyu", "じゅ"), ("jye", "じぇ"), ("jyo", "じょ"),
    ("ja", "じゃ"), ("ju", "じゅ"), ("je", "じぇ"), ("jo", "じょ"),
    ("tya", "ちゃ"), ("tyi", "ちぃ"), ("tyu", "ちゅ"), ("tye", "ちぇ"), ("tyo", "ちょ"),
    ("cya", "ちゃ"), ("cyi", "ちぃ"), ("cyu", "ちゅ"), ("cye", "ちぇ"), ("cyo", "ちょ"),
    ("cha", "ちゃ"), ("chu", "ちゅ"), ("che", "ちぇ"), ("cho", "ちょ"),
    ("tsa", "つぁ"), ("tsi", "つぃ"), ("tse", "つぇ"), ("tso", "つぉ"),
    ("tha", "てゃ"), ("thi", "てぃ"), ("thu", "てゅ"), ("the", "てぇ"), ("tho", "てょ"), ("twu", "とぅ"),
    ("dya", "ぢゃ"), ("dyi", "ぢぃ"), ("dyu", "ぢゅ"), ("dye", "ぢぇ"), ("dyo", "ぢょ"),
    ("dha", "でゃ"), ("dhi", "でぃ"), ("dhu", "でゅ"), ("dhe", "でぇ"), ("dho", "でょ"), ("dwu", "どぅ"),
    ("nya", "にゃ"), ("nyi", "にぃ"), ("nyu", "にゅ"), ("nye", "にぇ"), ("nyo", "にょ"),
    ("hya", "ひゃ"), ("hyi", "ひぃ"), ("hyu", "ひゅ"), ("hye", "ひぇ"), ("hyo", "ひょ"),
    ("bya", "びゃ"), ("byi", "びぃ"), ("byu", "びゅ"), ("bye", "びぇ"), ("byo", "びょ"),
    ("pya", "ぴゃ"), ("pyi", "ぴぃ"), ("pyu", "ぴゅ"), ("pye", "ぴぇ"), ("pyo", "ぴょ"),
    ("mya", "みゃ"), ("myi", "みぃ"), ("myu", "みゅ"), ("mye", "みぇ"), ("myo", "みょ"),
    ("rya", "りゃ"), ("ryi", "りぃ"), ("ryu", "りゅ"), ("rye", "りぇ"), ("ryo", "りょ"),
    ("xa", "ぁ"), ("xi", "ぃ"), ("xu", "ぅ"), ("xe", "ぇ"), ("xo", "ぉ"),
    ("la", "ぁ"), ("li", "ぃ"), ("lu", "ぅ"), ("le", "ぇ"), ("lo", "ぉ"),
    ("xya", "ゃ"), ("xyu", "ゅ"), ("xyo", "ょ"), ("lya", "ゃ"), ("lyu", "ゅ"), ("lyo", "ょ"),
    ("xtu", "っ"), ("xtsu", "っ"), ("ltu", "っ"), ("ltsu", "っ"),
    ("xwa", "ゎ"), ("lwa", "ゎ"), ("xka", "ゕ"), ("lka", "ゕ"), ("xke", "ゖ"), ("lke", "ゖ"),
    ("zh", "←"), ("zj", "↓"), ("zk", "↑"), ("zl", "→"), ("z.", "…"), ("z,", "‥"), ("z/", "・"), ("z-", "〜"),
    (".", "。"), (",", "、"), ("-", "ー"), ("[", "「"), ("]", "」"), ("/", "・"), ("~", "〜"),
    ("!", "！"), ("?", "？"),
];

/// Hiragana from latin letters while they are typed. As usual, `nn` is ん, also before a vowel, so `rennai` is れんあい.
/// Letters after a capital one stay as they are, up to the next that isn't one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Romaji {
    kana: String,
    pending: String,
    latin: bool,
}

impl Romaji {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, typed: char) {
        if typed.is_ascii_uppercase() || self.latin && typed.is_ascii_alphabetic() {
            self.settle();
            self.latin = true;
            self.kana.push(typed);
            return;
        }
        self.latin = false;
        if !typed.is_ascii() || typed == ' ' {
            self.settle();
            self.kana.push(typed);
            return;
        }
        self.pending.push(typed);
        while !self.pending.is_empty() && self.step() {}
    }

    /// Turns the beginning of what is pending into kana, if what it will be is known.
    fn step(&mut self) -> bool {
        let pending = self.pending.as_str();
        if TABLE
            .iter()
            .any(|(from, _)| from.len() > pending.len() && from.starts_with(pending))
        {
            return false;
        }
        if let Some(kana) = find(pending) {
            self.kana.push_str(kana);
            self.pending.clear();
            return true;
        }
        let mut letters = pending.chars();
        let (Some(first), second) = (letters.next(), letters.next()) else {
            return false;
        };
        match first {
            'n' => self.kana.push('ん'),
            _ if Some(first) == second && first.is_ascii_alphabetic() => self.kana.push('っ'),
            't' if second == Some('c') => self.kana.push('っ'),
            _ => self.kana.push(first),
        }
        self.pending.remove(0);
        true
    }

    /// Makes what it can of what is pending, as nothing follows it.
    fn settle(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        self.kana.push_str(find(&pending).unwrap_or(&pending));
    }

    /// Removes a letter that isn't kana yet, or else the last kana.
    pub fn backspace(&mut self) {
        if self.pending.pop().is_none() {
            self.kana.pop();
        }
        self.latin &= self.kana.ends_with(|last: char| last.is_ascii_alphabetic());
    }

    pub fn kana(&self) -> &str {
        &self.kana
    }

    /// The letters that aren't kana yet, which come after `kana`
    pub fn pending(&self) -> &str {
        &self.pending
    }

    pub fn is_empty(&self) -> bool {
        self.kana.is_empty() && self.pending.is_empty()
    }

    /// All that was typed as it is if nothing follows: an `n` at the end is ん. Nothing is left afterwards.
    pub fn finish(&mut self) -> String {
        self.settle();
        self.latin = false;
        std::mem::take(&mut self.kana)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn find(letters: &str) -> Option<&'static str> {
    TABLE
        .iter()
        .find(|(from, _)| *from == letters)
        .map(|(_, kana)| *kana)
}

fn katakana(char: char) -> char {
    match char {
        'ぁ'..='ゖ' | 'ゝ' | 'ゞ' => shifted(char, 0x60),
        _ => char,
    }
}

/// Never fails for the characters it is used with.
fn shifted(char: char, by: u32) -> char {
    char::from_u32(char as u32 + by).unwrap_or(char)
}

pub fn to_katakana(text: &str) -> String {
    text.chars().map(katakana).collect()
}

/// Katakana to hiragana, and wide latin letters and digits to ordinary ones. The number of characters stays the same.
pub fn to_hiragana(text: &str) -> String {
    text.chars().map(hiragana).collect()
}

pub(crate) fn hiragana(char: char) -> char {
    match char {
        'ァ'..='ヶ' | 'ヽ' | 'ヾ' => char::from_u32(char as u32 - 0x60).unwrap_or(char),
        '！'..='～' => char::from_u32(char as u32 - 0xfee0).unwrap_or(char),
        _ => char,
    }
}

/// Those of ァ to ロ. Voiced ones have a mark of their own after them.
const HALF: &str = "ｧ ｱ ｨ ｲ ｩ ｳ ｪ ｴ ｫ ｵ ｶ ｶﾞ ｷ ｷﾞ ｸ ｸﾞ ｹ ｹﾞ ｺ ｺﾞ ｻ ｻﾞ ｼ ｼﾞ ｽ ｽﾞ ｾ ｾﾞ ｿ ｿﾞ ﾀ ﾀﾞ ﾁ ﾁﾞ ｯ ﾂ ﾂﾞ ﾃ ﾃﾞ ﾄ ﾄﾞ ﾅ ﾆ ﾇ ﾈ ﾉ ﾊ ﾊﾞ ﾊﾟ ﾋ ﾋﾞ ﾋﾟ ﾌ ﾌﾞ ﾌﾟ ﾍ ﾍﾞ ﾍﾟ ﾎ ﾎﾞ ﾎﾟ ﾏ ﾐ ﾑ ﾒ ﾓ ｬ ﾔ ｭ ﾕ ｮ ﾖ ﾗ ﾘ ﾙ ﾚ ﾛ";

/// Katakana of half the width, and ordinary letters and digits instead of wide ones.
pub fn to_half_width(text: &str) -> String {
    let mut out = String::new();
    for char in text.chars() {
        match katakana(char) {
            kana @ 'ァ'..='ロ' => {
                let index = kana as usize - 'ァ' as usize;
                out.push_str(HALF.split(' ').nth(index).unwrap_or_default());
            }
            'ワ' | 'ヮ' => out.push('ﾜ'),
            'ヲ' => out.push('ｦ'),
            'ン' => out.push('ﾝ'),
            'ヴ' => out.push_str("ｳﾞ"),
            'ヵ' => out.push('ｶ'),
            'ヶ' => out.push('ｹ'),
            'ー' => out.push('ｰ'),
            '。' => out.push('｡'),
            '、' => out.push('､'),
            '「' => out.push('｢'),
            '」' => out.push('｣'),
            '・' => out.push('･'),
            '　' => out.push(' '),
            other => out.push(hiragana(other)),
        }
    }
    out
}

/// Letters, digits and signs as wide as kana.
pub fn to_wide_latin(text: &str) -> String {
    text.chars()
        .map(|char| match char {
            '!'..='~' => shifted(char, 0xfee0),
            ' ' => '　',
            _ => char,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(letters: &str) -> (String, String) {
        let mut romaji = Romaji::new();
        letters.chars().for_each(|letter| romaji.feed(letter));
        (romaji.kana().into(), romaji.pending().into())
    }

    fn finished(letters: &str) -> String {
        let mut romaji = Romaji::new();
        letters.chars().for_each(|letter| romaji.feed(letter));
        let text = romaji.finish();
        assert!(romaji.is_empty());
        text
    }

    #[test]
    fn unfinished() {
        assert_eq!(typed("kyouh"), ("きょう".into(), "h".into()));
        assert_eq!(typed("kyouhan"), ("きょうは".into(), "n".into()));
        assert_eq!(typed("kyouhann"), ("きょうはん".into(), String::new()));
        assert_eq!(typed("kitt"), ("きっ".into(), "t".into()));
        assert_eq!(typed("sh"), (String::new(), "sh".into()));
    }

    #[test]
    fn whole_words() {
        for (letters, kana) in [
            ("watashi", "わたし"),
            ("konnnichiha", "こんにちは"),
            ("rennai", "れんあい"),
            ("kinyuu", "きにゅう"),
            ("kin'yuu", "きんゆう"),
            ("sannbo", "さんぼ"),
            ("sanbo", "さんぼ"),
            ("nippon", "にっぽん"),
            ("zasshi", "ざっし"),
            ("matcha", "まっちゃ"),
            ("maccha", "まっちゃ"),
            ("pa-thi-", "ぱーてぃー"),
            ("jyagaimo", "じゃがいも"),
            ("yattaxtu!", "やったっ！"),
            ("[hai].", "「はい」。"),
            ("3ji", "3じ"),
            ("Google de", "Google で"),
            ("zl", "→"),
            ("qk", "qk"),
        ] {
            assert_eq!(finished(letters), kana, "{letters}");
        }
    }

    #[test]
    fn removing() {
        let mut romaji = Romaji::new();
        "kyok".chars().for_each(|letter| romaji.feed(letter));
        romaji.backspace();
        assert_eq!((romaji.kana(), romaji.pending()), ("きょ", ""));
        romaji.backspace();
        romaji.feed('i');
        assert_eq!(romaji.kana(), "きい");
        for _ in 0..5 {
            romaji.backspace();
        }
        assert!(romaji.is_empty());
        romaji.feed('A');
        romaji.backspace();
        romaji.feed('a');
        assert_eq!(romaji.kana(), "あ");
    }

    #[test]
    fn forms() {
        assert_eq!(to_katakana("ゔぁいおりんをきく"), "ヴァイオリンヲキク");
        assert_eq!(to_hiragana("ヴァＡー１"), "ゔぁAー1");
        assert_eq!(to_half_width("がっぱろ「わをん」ー。Ａ"), "ｶﾞｯﾊﾟﾛ｢ﾜｦﾝ｣ｰ｡A");
        assert_eq!(to_half_width("ふぉーヴ"), "ﾌｫｰｳﾞ");
        assert_eq!(to_wide_latin("Ab 1あ"), "Ａｂ　１あ");
    }
}
