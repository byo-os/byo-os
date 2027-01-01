//! Which language a text is in: by its letters, and for those that share an alphabet by words that nearly every sentence
//! has. It is small and needs nothing else, but can only be sure of a few words at once.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use crate::language::main_part;

/// The code of a language, letters that only some with the same alphabet have, and common words
type Known = (&'static str, &'static str, &'static str);

/// Those that count first if others are as good. Croatian stands for Bosnian and Serbian in Latin letters as well, and
/// Indonesian for Malay, as a few words are the same in them.
#[rustfmt::skip]
const LATIN: [Known; 31] = [
    ("en", "", "the of and to in is you that it he was for on are with as i his they be at one have this from or had by \
        but what were we when your can said there an which she do how their if will up about out them then these so \
        would him has my no not who its our been did me us am"),
    ("es", "áéíñóúü", "de la que el en y a los se del las un por con no una su para es al lo como más pero sus le ya o este sí \
        porque esta entre cuando muy sin sobre también me hasta hay donde quien desde todo nos ni ese eso ha está son fue \
        yo mi tu qué cómo"),
    ("fr", "àâæçèéêëîïôœùûü", "de la le et les des en un du une que est pour qui dans a par plus pas au sur ne se ce il sont avec \
        ils mais comme ou si leur y elle nous vous je tu mon cette ses aux c'est qu'il n'est j'ai être fait tout très bien \
        même où ça"),
    ("de", "äöüß", "der die und in den von zu das mit sich des auf für ist im dem nicht ein eine als auch es an werden aus er hat \
        dass sie nach wird bei einer um am sind noch wie einem über einen so zum war haben nur oder aber vor zur bis mehr \
        durch man wir ich du mir mich dir ja kann wenn"),
    ("pt", "àáâãçéêíóôõú", "de a o que e do da em um para é com não uma os no se na por mais as dos como mas foi ao ele das tem à \
        seu sua ou ser quando muito há nos já está eu também só pelo pela até isso ela entre era depois sem mesmo aos ter \
        seus são você"),
    ("it", "àèéìòù", "di e il la che in a per un è del non sono le una si con da i come al ha dei nel più anche lo della ma gli alla \
        se o io tu questo mi ci cosa delle quando perché suo essere c'è dal molto sua fatto stato"),
    ("nl", "ëï", "de en van ik te dat die in een hij het niet zijn is was op aan met als voor had er maar om hem dan zou of wat \
        mijn men dit zo door over ze zich bij ook tot je mij uit der daar haar naar heb hoe heeft hebben deze u nog wel \
        geen we moet"),
    ("pl", "ąćęłńóśźż", "w i z na do się że nie to jest o jak a po od za co tak dla jego przez są ale czy ma go tylko już być był \
        była może ich jej też które który która tym przy ten ta te bardzo mnie mi ja"),
    ("tr", "çğıöşü", "bir ve bu da de için ile ne çok gibi o daha en kadar mı mi değil ama olan var ben sen sonra her ya ki biz \
        olarak onu bana şey yok nasıl iyi evet hayır bunu olduğu"),
    ("sv", "åäö", "och i att det som en på är av för med den till inte har de ett om jag hade men var sig så vi från man när \
        kan nu eller än mycket skulle blev bara vad där efter upp dig mig du han hon"),
    ("da", "æøå", "og i at det er en til af på for der med den ikke som de har et jeg var fra men sig kan vi han om hun så du mig \
        efter blev meget hvad ud op skal være når også ville dig noget nogle eller mere"),
    ("no", "æøå", "og i det er en til av på for med den ikke som de har et jeg var fra men seg kan vi han om hun så du meg etter \
        ble mye hva ut opp skal være når også ville deg noe noen eller mer ei jeg at"),
    ("fi", "äö", "ja on ei se että oli hän mutta ovat en joka kun mitä niin minä kuin myös sen olen ole tai jos sinä mukaan vain \
        nyt hänen tämä siitä ollut sitä voi me he kanssa jo mikä sitten hyvin"),
    ("cs", "áčďéěíňóřšťúůýž", "a se v na je že to s z do o i ve jsem si by pro za jeho ale jak ne po jako byl jsou které který \
        která také už od při nebo když jen co tak mu být bylo jsme není mi"),
    ("sk", "áäčďéíĺľňóôŕšťúýž", "a sa v na je že to s z do o aj vo som si by pre za jeho ale ako nie po bol sú ktoré ktorý ktorá \
        tiež už od pri alebo keď len čo tak mu byť bolo sme mi"),
    ("hu", "áéíóöőúüű", "a az és hogy nem is egy ez de volt meg csak már még el ha mint van vagy azt ezt ki kell mert minden lehet \
        nagyon ami aki után amely fel én te itt ott nincs igen"),
    ("ro", "ăâîșțşţ", "de și în a la cu pe că nu este o un din pentru care mai se sunt ce au ca să ar fi am sau dar ei lui după \
        fost prin când eu tu foarte acest această şi fără"),
    ("hr", "čćđšž", "i je u se na da su za od s a koji to o ne kao iz bi što ili ali samo koja koje biti bio nije po sam si \
        smo te do ako kako još već ima nema gdje"),
    ("sl", "čšž", "in je v se na da so za ki z pa s o ne kot bi od ali tudi po še iz pri bil kar le če do ni sem si smo lahko \
        bilo ima kako zelo kaj ker"),
    ("vi", "ăâđêôơư", "và của là có không được trong một cho người với các những này đã khi để ở cũng như tôi anh em ra đến từ \
        về nhiều lại rất bạn"),
    ("id", "", "yang dan di dengan untuk tidak ini dari dalam itu adalah pada akan saya ke ada juga karena oleh mereka kita kami \
        bisa atau dia sudah seperti lebih anda telah apa bahwa sebagai orang"),
    ("ca", "àçèéíïòóúü", "de la i el que a en les els per un una amb és del no al es va com més són pel però seva seu aquest \
        aquesta o també ha dels molt si hi sense quan perquè tot jo"),
    ("gl", "áéíñóú", "de a o que e do da en un para é con non unha os no se na por máis as dos como pero foi ao el das ten seu \
        súa ou ser cando moito hai nos xa está eu tamén só polo pola ata iso"),
    ("lt", "ąčęėįšųūž", "ir kad į yra iš su tai o ne buvo kaip bet jis per apie nuo už ar tik dar po jo jos jau labai aš mes kai \
        taip nėra"),
    ("lv", "āčēģīķļņšūž", "un ir ka no uz ar par bija kas tas bet kā arī pie viņš es ja to nav vai lai tikai pēc ļoti tā mēs \
        savu vēl"),
    ("et", "äõöü", "ja on ei et see oli ta mis ka kui ning aga oma mida seda olid nii siis või ma sa välja veel nad kes ole väga \
        pärast"),
    ("is", "áæéíðóöúýþ", "og að í á er sem til var við það en um ekki með af hann fyrir ég hún því eru þú þetta frá eða upp svo \
        voru hafa mjög"),
    ("af", "êëô", "die van en het in is nie dat wat vir met hy op te sy was aan ek ons hulle om as maar kan sal moet ook word \
        deur na baie jy my daar"),
    ("cy", "âêîôûŵŷ", "yn y i a o ar mae yr gan am bod ei wedi fod oedd hi ac ond eu wrth ein roedd bydd hefyd chi dim iawn"),
    ("eu", "", "eta da ez bat du dira izan zen ere baina hau zuen den dute bere egin beste dut gure oso dago"),
    ("sw", "", "ya na wa kwa ni katika za la cha kuwa hii kama yake watu lakini huo hilo sana mimi hiyo pia baada"),
];

#[rustfmt::skip]
const CYRILLIC: [Known; 7] = [
    ("ru", "ёщъыэ", "и в не на я что он с как это по но они к у ты из мы за вы так же от сказал был о бы его она была мне еще \
        ещё до или если для только меня все всё когда уже нет есть очень"),
    ("uk", "ґєіїщ", "і в не на я що він з як це по але вони до у ти із ми за ви так ж від був б його вона була мені ще або якщо \
        для тільки мене все коли вже та й є які який дуже"),
    ("bg", "щъ", "и в не на аз че той с как това по но те към у ти от ние за вие така се да е са беше го тя си ще или ако ми \
        само когато вече има няма много който която"),
    ("sr", "ђјљњћџ", "и у не на ја да он са како то по али они ка је су се за од био би његов она мени још или ако само кад већ \
        има нема врло који која што"),
    ("mk", "ѓќѕјљњџ", "и во не на јас дека тој со како тоа по но тие од се да е ја ги го му ќе или ако само кога веќе има нема \
        многу кој која што беше"),
    ("mn", "өүъыэё", "ба нь юм энэ тэр би та бол байна байсан болон гэж ч бас л вэ уу үү нэг их олон хүн одоо надад таны миний \
        тийм үгүй гэсэн бүх шиг дээр гэхдээ хийх болно"),
    ("kk", "әғқңөұүһіщъыэ", "және бір бұл мен да де ол үшін бар деп еді емес сол болып осы туралы кейін жоқ өте сіз біз"),
];

/// In which languages of a list each word is common, with a bit for each of them
type Common = HashMap<&'static str, u32>;

static LATIN_WORDS: LazyLock<Common> = LazyLock::new(|| common(&LATIN));
static CYRILLIC_WORDS: LazyLock<Common> = LazyLock::new(|| common(&CYRILLIC));

fn common(all: &[Known]) -> Common {
    let mut words = Common::new();
    for (i, (_, _, list)) in all.iter().enumerate() {
        for word in list.split_whitespace() {
            *words.entry(word).or_default() |= 1 << i;
        }
    }
    words
}

/// How sure one has to be of something, in words that fit
const ENOUGH: f64 = 2.0;
/// The same for a paragraph that is in another language than the rest
const SURE: f64 = 3.0;

/// How many letters of each alphabet there are
#[derive(Default)]
struct Letters {
    latin: usize,
    cyrillic: usize,
    han: usize,
    kana: usize,
    arabic: usize,
    devanagari: usize,
    /// Those of which one language here has each
    own: Vec<(&'static str, usize)>,
}

fn own_letters(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => "el",
        '\u{530}'..='\u{58f}' => "hy",
        '\u{590}'..='\u{5ff}' => "he",
        '\u{980}'..='\u{9ff}' => "bn",
        '\u{b80}'..='\u{bff}' => "ta",
        '\u{e00}'..='\u{e7f}' => "th",
        '\u{10a0}'..='\u{10ff}' => "ka",
        '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}' => "ko",
        _ => return None,
    })
}

impl Letters {
    fn of(text: &str) -> Self {
        let mut all = Self::default();
        for c in text.chars().filter(|c| c.is_alphabetic()) {
            match c {
                '\0'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => all.latin += 1,
                '\u{400}'..='\u{52f}' => all.cyrillic += 1,
                '\u{3040}'..='\u{30ff}' => all.kana += 1,
                '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' => all.han += 1,
                '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' => all.arabic += 1,
                '\u{900}'..='\u{97f}' => all.devanagari += 1,
                c => {
                    let Some(code) = own_letters(c) else {
                        continue;
                    };
                    match all.own.iter_mut().find(|(own, _)| *own == code) {
                        Some((_, count)) => *count += 1,
                        None => all.own.push((code, 1)),
                    }
                }
            }
        }
        all
    }
}

/// The words in small letters, without what is around them
fn words(text: &str) -> impl Iterator<Item = String> {
    let is_other = |c: char| !c.is_alphabetic() && !matches!(c, '\'' | '’') && !is_mark(c);
    let words = text.split(is_other).map(|w| w.trim_matches(['\'', '’']));
    let words = words.filter(|w| !w.is_empty());
    words.map(|w| w.to_lowercase().replace('’', "'"))
}

/// Signs for vowels in Devanagari, which aren't letters of their own
fn is_mark(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{903}' | '\u{93a}'..='\u{94f}')
}

fn has(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// The best of some languages, and by how many words. The `usual` one is a bit ahead of others.
fn best(all: &[Known], common: &Common, text: &str, usual: &str) -> Option<(&'static str, f64)> {
    // Texts can be long, and nobody needs all of one for this.
    const MOST: usize = 400;
    let usual = main_part(usual);
    let mut scores = vec![0.0; all.len()];
    for word in words(text).take(MOST) {
        let is_special = |c: &char| {
            !c.is_ascii() && all.iter().any(|(_, letters, _)| letters.contains(*c))
                || matches!(c, '\u{1ea0}'..='\u{1ef9}')
        };
        let special: Vec<char> = word.chars().filter(is_special).collect();
        let known = common.get(word.as_str()).copied().unwrap_or(0);
        for (i, ((code, letters, _), score)) in all.iter().zip(&mut scores).enumerate() {
            if known & (1 << i) != 0 {
                *score += 1.0;
            }
            if !special.is_empty() {
                let fits = |c: &char| {
                    letters.contains(*c)
                        || (*code == "vi"
                            && matches!(c, '\u{e0}'..='\u{1b0}' | '\u{1ea0}'..='\u{1ef9}'))
                };
                *score += if special.iter().all(fits) { 0.5 } else { -1.0 };
            }
        }
    }
    let mut found: Option<(&'static str, f64)> = None;
    for ((code, ..), score) in all.iter().zip(scores) {
        let ahead = if *code == usual { 0.5 } else { 0.0 };
        if found.is_none_or(|(_, best)| score + ahead > best) {
            found = Some((code, score + ahead));
        }
    }
    found.filter(|(_, score)| *score >= ENOUGH)
}

/// The language and how sure that is. `usual` is the one that it is probably in, such as that of the system.
fn guess(text: &str, usual: &str) -> Option<(&'static str, f64)> {
    let letters = Letters::of(text);
    // Each of these is about a word, or a part of one.
    let asian = letters.han + letters.kana;
    let mut groups = vec![
        ("latin", letters.latin),
        ("cyrillic", letters.cyrillic),
        ("asian", asian * 3),
        ("arabic", letters.arabic),
        ("devanagari", letters.devanagari),
    ];
    groups.extend(letters.own.iter().copied());
    let (group, count) = groups.into_iter().rev().max_by_key(|(_, count)| *count)?;
    if count == 0 {
        return None;
    }
    let is = |code: &str| main_part(usual) == code;
    let has_any = |all: &str| text.contains(|c: char| all.contains(c));
    let code = match group {
        "latin" => return best(&LATIN, &LATIN_WORDS, text, usual),
        "cyrillic" => {
            // Hardly any other alphabet here has so few that use it.
            let fallback = CYRILLIC.iter().find(|(code, ..)| is(code));
            let fallback = fallback.unwrap_or(&CYRILLIC[0]).0;
            return Some(
                best(&CYRILLIC, &CYRILLIC_WORDS, text, usual).unwrap_or((fallback, ENOUGH)),
            );
        }
        // Japanese is never without its own letters for long.
        "asian" if letters.kana * 20 >= asian => "ja",
        "asian" if letters.kana == 0 && is("ja") => "ja",
        "asian" => "zh",
        "arabic" if has_any("ٹڈڑںےہھ") => "ur",
        "arabic" if has_any("پچژگکی") => "fa",
        "arabic" => "ar",
        "devanagari" => {
            let count = |list: &str| words(text).filter(|w| has(list, w)).count();
            let hindi = count("है हैं में की के और का से यह नहीं था");
            let nepali = count("छ छन् मा र भएको गर्न हो पनि यो थियो छैन");
            match nepali > hindi || nepali == hindi && is("ne") {
                true => "ne",
                false => "hi",
            }
        }
        own => own,
    };
    Some((code, SURE))
}

/// Which language a text is in, such as `de`. `None` if there is too little of it to say.
pub fn detect(text: &str, usual: &str) -> Option<&'static str> {
    guess(text, usual).map(|(code, _)| code)
}

/// The languages of the paragraphs of a text, with where these are in characters, one after the other. A short one is in
/// that of the whole text. It is `None` if nobody knows that.
pub fn paragraphs(text: &str, usual: &str) -> Vec<(Range<usize>, Option<&'static str>)> {
    let whole = detect(text, usual);
    let mut all: Vec<(Range<usize>, Option<&'static str>)> = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.chars().count();
        let own = guess(line, whole.unwrap_or(usual)).filter(|(_, score)| *score >= SURE);
        let language = own.map(|(code, _)| code).or(whole);
        match all.last_mut().filter(|(_, last)| *last == language) {
            Some((range, _)) => range.end = end,
            None => all.push((start..end, language)),
        }
        start = end;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::LANGUAGES;

    #[test]
    fn sentences() {
        for (code, text) in [
            ("en", "The weather will be fine, but take a coat with you."),
            ("de", "Das Wetter wird schön, aber nimm einen Mantel mit."),
            (
                "fr",
                "Il fait beau, mais n’oublie pas de prendre un manteau avec toi.",
            ),
            (
                "es",
                "Hace buen tiempo, pero no te olvides de llevar un abrigo.",
            ),
            (
                "pt",
                "O tempo está bom, mas não se esqueça de levar um casaco.",
            ),
            (
                "it",
                "Il tempo è bello, ma non dimenticare di prendere un cappotto.",
            ),
            (
                "nl",
                "Het is mooi weer, maar vergeet niet om een jas mee te nemen.",
            ),
            (
                "pl",
                "Pogoda jest ładna, ale nie zapomnij zabrać ze sobą płaszcza.",
            ),
            (
                "sv",
                "Vädret är fint, men glöm inte att ta med dig en jacka.",
            ),
            (
                "da",
                "Vejret er fint, men glem ikke at tage en jakke med dig.",
            ),
            ("no", "Været er fint, men ikke glem å ta med deg en jakke."),
            (
                "cs",
                "Počasí je hezké, ale nezapomeň si vzít kabát, když jdeš ven.",
            ),
            (
                "sk",
                "Počasie je pekné, ale nezabudni si vziať kabát, keď ideš von.",
            ),
            (
                "hu",
                "Szép az idő, de ne felejts el kabátot vinni, mert hideg lehet.",
            ),
            (
                "fi",
                "Sää on kaunis, mutta älä unohda takkia, kun lähdet ulos.",
            ),
            (
                "tr",
                "Hava güzel, ama yanına bir ceket almayı unutma, çok soğuk.",
            ),
            (
                "ro",
                "Vremea este frumoasă, dar nu uita să iei o haină cu tine.",
            ),
            (
                "vi",
                "Thời tiết rất đẹp, nhưng bạn đừng quên mang theo áo khoác.",
            ),
            (
                "id",
                "Cuaca hari ini bagus, tetapi jangan lupa untuk membawa jaket yang hangat.",
            ),
            ("ru", "Погода хорошая, но не забудь взять с собой пальто."),
            ("uk", "Погода гарна, але не забудь взяти із собою пальто."),
            (
                "mn",
                "Цаг агаар сайхан байна, гэхдээ дээлээ авч явахаа бүү мартаарай.",
            ),
            ("bg", "Времето е хубаво, но не забравяй да си вземеш палто."),
            ("sr", "Време је лепо, али не заборави да понесеш капут."),
            (
                "mk",
                "Времето е убаво, но не заборавај да го земеш палтото, ќе биде студено.",
            ),
            ("el", "Ο καιρός είναι καλός."),
            ("he", "מזג האוויר יפה היום."),
            ("ar", "الطقس جميل اليوم."),
            ("fa", "هوا امروز خوب است، چتر لازم نیست."),
            ("ur", "آج موسم اچھا ہے۔"),
            ("hi", "आज मौसम अच्छा है और धूप में गर्मी है।"),
            ("ne", "आज मौसम राम्रो छ र घाम पनि लागेको छ।"),
            ("ja", "今日は天気がいいです。"),
            ("zh", "今天天气很好。"),
            ("ko", "오늘은 날씨가 좋습니다."),
            ("th", "วันนี้อากาศดี"),
        ] {
            assert_eq!(detect(text, "en-US"), Some(code), "{text}");
        }
    }

    #[test]
    fn too_little() {
        for text in ["", "42", "…", "Hello", "a", "BYO/OS 1.0"] {
            assert_eq!(detect(text, "en"), None, "{text}");
        }
        // Then the usual one counts.
        assert_eq!(detect("jeg er her", "da"), Some("da"));
        assert_eq!(detect("jeg er her", "nb-NO"), Some("no"));
        assert_eq!(detect("東京", "ja"), Some("ja"));
        assert_eq!(detect("東京", "en"), Some("zh"));
        assert_eq!(detect("Київ", "uk"), Some("uk"));
    }

    #[test]
    fn a_word_of_another_language() {
        let text = "The café is on the corner, and they have crème brûlée.";
        assert_eq!(detect(text, "fr"), Some("en"));
        assert_eq!(
            detect("Das Wort 東京 ist der Name einer Stadt.", "en"),
            Some("de")
        );
        assert_eq!(detect("東京は Tokyo です。", "en"), Some("ja"));
    }

    #[test]
    fn several_paragraphs() {
        let english = "He said it to me, and I have not forgotten what it was.\n";
        let french = "C’est la vie, et il ne faut pas que tu sois triste pour ça.\n";
        let text = format!("{english}Paris\n{french}\nThat is all that there is to say about it.");
        let all = paragraphs(&text, "de");
        let codes: Vec<_> = all.iter().map(|(_, code)| code.unwrap()).collect();
        assert_eq!(codes, ["en", "fr", "en"]);
        // Where they are is in characters.
        let start = english.chars().count() + "Paris\n".len();
        assert_eq!(all[1].0, start..start + french.chars().count());
        assert_eq!(all[2].0.end, text.chars().count());
        assert_eq!(paragraphs("Hi\nyou", "en"), [(0..6, None)]);
        assert!(paragraphs("", "en").is_empty());
    }

    #[test]
    fn all_have_names() {
        let codes = LATIN.iter().chain(&CYRILLIC).map(|(code, ..)| *code);
        for code in codes {
            assert!(LANGUAGES.iter().any(|(c, _)| *c == code), "{code}");
        }
    }
}
