//! Languages, time zones, and what most people with a language have.

use std::sync::OnceLock;

use byo_kit::find::simplify;

/// A language as it calls itself, and the keyboard and the time zone that most of its people have
#[derive(Debug, PartialEq)]
pub struct Language {
    pub id: &'static str,
    pub name: &'static str,
    pub keyboard: &'static str,
    pub zone: &'static str,
}

const fn language(
    id: &'static str,
    name: &'static str,
    keyboard: &'static str,
    zone: &'static str,
) -> Language {
    Language {
        id,
        name,
        keyboard,
        zone,
    }
}

/// How dates, numbers and so on are written. Our apps speak English so far, but others have these languages.
pub const LANGUAGES: [Language; 42] = [
    language("en_US", "English (United States)", "us", "America/New_York"),
    language("en_GB", "English (United Kingdom)", "gb", "Europe/London"),
    language("en_AU", "English (Australia)", "us", "Australia/Sydney"),
    language("en_CA", "English (Canada)", "us", "America/Toronto"),
    language("en_IN", "English (India)", "us", "Asia/Kolkata"),
    language("id_ID", "Bahasa Indonesia", "us", "Asia/Jakarta"),
    language("ca_ES", "Català", "es", "Europe/Madrid"),
    language("cs_CZ", "Čeština", "cz", "Europe/Prague"),
    language("da_DK", "Dansk", "dk", "Europe/Copenhagen"),
    language("de_DE", "Deutsch (Deutschland)", "de", "Europe/Berlin"),
    language("de_AT", "Deutsch (Österreich)", "at", "Europe/Vienna"),
    language("de_CH", "Deutsch (Schweiz)", "ch", "Europe/Zurich"),
    language("et_EE", "Eesti", "ee", "Europe/Tallinn"),
    language("es_ES", "Español (España)", "es", "Europe/Madrid"),
    language("es_MX", "Español (México)", "latam", "America/Mexico_City"),
    language(
        "es_AR",
        "Español (Argentina)",
        "latam",
        "America/Argentina/Buenos_Aires",
    ),
    language("fr_FR", "Français (France)", "fr", "Europe/Paris"),
    language("fr_CA", "Français (Canada)", "ca", "America/Toronto"),
    language("hr_HR", "Hrvatski", "hr", "Europe/Zagreb"),
    language("it_IT", "Italiano", "it", "Europe/Rome"),
    language("lv_LV", "Latviešu", "lv", "Europe/Riga"),
    language("lt_LT", "Lietuvių", "lt", "Europe/Vilnius"),
    language("hu_HU", "Magyar", "hu", "Europe/Budapest"),
    language("nl_NL", "Nederlands", "us(intl)", "Europe/Amsterdam"),
    language("nb_NO", "Norsk bokmål", "no", "Europe/Oslo"),
    language("pl_PL", "Polski", "pl", "Europe/Warsaw"),
    language("pt_BR", "Português (Brasil)", "br", "America/Sao_Paulo"),
    language("pt_PT", "Português (Portugal)", "pt", "Europe/Lisbon"),
    language("ro_RO", "Română", "ro", "Europe/Bucharest"),
    language("sk_SK", "Slovenčina", "sk", "Europe/Bratislava"),
    language("sl_SI", "Slovenščina", "si", "Europe/Ljubljana"),
    language("fi_FI", "Suomi", "fi", "Europe/Helsinki"),
    language("sv_SE", "Svenska", "se", "Europe/Stockholm"),
    language("vi_VN", "Tiếng Việt", "us", "Asia/Ho_Chi_Minh"),
    language("tr_TR", "Türkçe", "tr", "Europe/Istanbul"),
    language("el_GR", "Ελληνικά", "gr", "Europe/Athens"),
    // With these keyboards, nobody could type the name of an account. They can be added later.
    language("uk_UA", "Українська", "us", "Europe/Kyiv"),
    language("he_IL", "עברית", "us", "Asia/Jerusalem"),
    language("ja_JP", "日本語", "jp", "Asia/Tokyo"),
    language("ko_KR", "한국어", "kr", "Asia/Seoul"),
    language("zh_CN", "简体中文", "us", "Asia/Shanghai"),
    language("zh_TW", "繁體中文", "us", "Asia/Taipei"),
];

pub fn language_of(id: &str) -> &'static Language {
    let found = LANGUAGES.iter().find(|l| l.id == id);
    found.unwrap_or(&LANGUAGES[0])
}

const ZONES: &str = "/usr/share/zoneinfo";

/// A time zone by its name, such as `Europe/Lisbon`, and what to call it
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub id: String,
    pub name: String,
}

pub fn zones() -> &'static [Zone] {
    static ALL: OnceLock<Vec<Zone>> = OnceLock::new();
    ALL.get_or_init(|| {
        let folder = std::env::var("TZDIR").unwrap_or_else(|_| ZONES.to_owned());
        let read = |name| std::fs::read_to_string(format!("{folder}/{name}")).unwrap_or_default();
        read_zones(&read("zone.tab"), &read("iso3166.tab"))
    })
}

fn read_zones(zones: &str, countries: &str) -> Vec<Zone> {
    let lines = |text: &'_ str| -> Vec<Vec<String>> {
        let lines = text.lines().filter(|l| !l.starts_with('#'));
        lines
            .map(|l| l.split('\t').map(str::to_owned).collect())
            .collect()
    };
    let countries = lines(countries);
    let country = |code: &str| {
        let found = countries.iter().find(|c| c[0] == code)?;
        found.get(1).cloned()
    };
    let mut all: Vec<Zone> = lines(zones)
        .into_iter()
        .filter_map(|line| {
            let id = line.get(2)?.clone();
            let city = id.rsplit('/').next()?.replace('_', " ");
            let name = match country(&line[0]) {
                Some(country) => format!("{city}, {country}"),
                None => city,
            };
            Some(Zone { id, name })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// The places of those that have all words in their names
pub fn find<T>(all: &[T], name: impl Fn(&T) -> &str, words: &str) -> Vec<usize> {
    let words = simplify(words);
    let words: Vec<&str> = words.split_whitespace().collect();
    let has_all = |item: &T| {
        let name = simplify(name(item));
        words.iter().all(|w| name.contains(w))
    };
    let all = all.iter().enumerate().filter(|(_, item)| has_all(item));
    all.map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_of_countries() {
        let zones = "#c\nPT\t+3843\tEurope/Lisbon\tPortugal\nBR\t-2332\tAmerica/Sao_Paulo\n";
        let all = read_zones(zones, "#\nBR\tBrazil\nPT\tPortugal\n");
        assert_eq!(all[0].name, "Lisbon, Portugal");
        assert_eq!(all[1].id, "America/Sao_Paulo");
        assert_eq!(find(&all, |z| &z.name, "SÃO bra"), [1]);
        assert_eq!(find(&all, |z| &z.name, ""), [0, 1]);
    }

    #[test]
    fn what_languages_have_is_there() {
        // Only where the lists are
        let (layouts, zones) = (crate::layouts::all(), zones());
        for language in &LANGUAGES {
            let has = |id: &str| layouts.iter().any(|l| l.id == id);
            assert!(layouts.is_empty() || has(language.keyboard), "{language:?}");
            let has = |id: &str| zones.iter().any(|z| z.id == id);
            assert!(zones.is_empty() || has(language.zone), "{language:?}");
        }
    }
}
