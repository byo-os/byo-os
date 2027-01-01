//! Cities and their time zones, from the files that every Unix has.

use std::sync::OnceLock;

use byo_kit::find::simplify;

const FOLDER: &str = "/usr/share/zoneinfo";

#[derive(Debug, PartialEq)]
pub struct Zone {
    /// Such as `America/Sao_Paulo`
    pub name: String,
    pub city: String,
    /// Such as `BR`, or nothing
    code: String,
    /// In English, as in the file
    country: String,
}

impl Zone {
    /// The name of the country in the language of whoever reads it
    pub fn shown_country(&self) -> String {
        match &*self.code {
            "" => String::new(),
            code => byo_kit::language::country(code),
        }
    }
}

/// Codes and names of countries in the language of whoever reads them, in alphabetical order
pub fn shown_countries() -> Vec<(&'static str, String)> {
    let all = countries().iter();
    let mut all: Vec<_> = all
        .map(|(code, _)| (&**code, byo_kit::language::country(code)))
        .collect();
    all.sort_by(|(_, a), (_, b)| byo_kit::find::compare_names(a, b));
    all
}

/// Codes and English names of countries, by their names
fn countries() -> &'static [(String, String)] {
    static ALL: OnceLock<Vec<(String, String)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let file = std::fs::read_to_string(format!("{FOLDER}/iso3166.tab"));
        read_countries(&file.unwrap_or_default())
    })
}

fn all() -> &'static [Zone] {
    static ALL: OnceLock<Vec<Zone>> = OnceLock::new();
    ALL.get_or_init(|| {
        let file = std::fs::read_to_string(format!("{FOLDER}/zone.tab"));
        read_zones(&file.unwrap_or_default(), countries())
    })
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn read_countries(text: &str) -> Vec<(String, String)> {
    let one = |line: &str| {
        let (code, name) = line.split_once('\t')?;
        Some((code.to_owned(), name.to_owned()))
    };
    let mut all: Vec<_> = lines(text).filter_map(one).collect();
    all.sort_by(|a, b| a.1.cmp(&b.1));
    all
}

fn city_of(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// Lines such as `PT	+3843-00908	Europe/Lisbon	Portugal (mainland)`
fn read_zones(text: &str, countries: &[(String, String)]) -> Vec<Zone> {
    let one = |line: &str| {
        let mut parts = line.split('\t');
        let (code, _, name) = (parts.next()?, parts.next()?, parts.next()?);
        let country = countries.iter().find(|(c, _)| c == code);
        Some(Zone {
            name: name.to_owned(),
            city: city_of(name),
            code: code.to_owned(),
            country: country.map_or(code, |(_, name)| name.as_str()).to_owned(),
        })
    };
    let mut all: Vec<Zone> = lines(text).filter_map(one).collect();
    all.sort_by(|a, b| a.city.cmp(&b.city));
    all.push(Zone {
        name: "UTC".into(),
        city: "UTC".into(),
        code: String::new(),
        country: String::new(),
    });
    all
}

pub fn get(i: usize) -> Option<&'static Zone> {
    all().get(i)
}

/// What to call a zone, such as `Lisbon, Portugal`
pub fn describe(zone: &str) -> String {
    match all().iter().find(|z| z.name == zone) {
        Some(z) if !z.code.is_empty() => format!("{}, {}", z.city, z.shown_country()),
        _ => city_of(zone),
    }
}

/// Those with all words in their city or country, with their numbers. Cities that start with it are first.
pub fn search(query: &str, most: usize) -> Vec<(usize, &'static Zone)> {
    find(all(), query, most)
}

fn find<'a>(all: &'a [Zone], query: &str, most: usize) -> Vec<(usize, &'a Zone)> {
    let query = simplify(query.trim());
    let fits = |zone: &Zone| {
        let (shown, english) = (zone.shown_country(), &zone.country);
        let text = simplify(&format!("{} {shown} {english} {}", zone.city, zone.name));
        query.split_whitespace().all(|word| text.contains(word))
    };
    let mut found: Vec<_> = all.iter().enumerate().filter(|(_, z)| fits(z)).collect();
    found.sort_by_key(|(_, z)| !simplify(&z.city).starts_with(&query));
    found.truncate(most);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cities() {
        let countries = read_countries("# x\nUS\tUnited States\nPT\tPortugal\n");
        assert_eq!(countries[0].1, "Portugal");
        let zones = read_zones(
            "# x\nUS\t+404251-0740023\tAmerica/New_York\tEastern\nPT\t+3843-00908\tEurope/Lisbon\n\
             US\t+4133\tAmerica/Port_Lisbon\n",
            &countries,
        );
        let names = |query: &str| -> Vec<&str> {
            find(&zones, query, 5)
                .iter()
                .map(|(_, z)| z.city.as_str())
                .collect()
        };
        assert_eq!(names("lisbon"), ["Lisbon", "Port Lisbon"]);
        assert_eq!(names("new york"), ["New York"]);
        assert_eq!(names("united"), ["New York", "Port Lisbon"]);
        assert_eq!(names("utc"), ["UTC"]);
        assert!(names("xyz").is_empty());
        assert_eq!(find(&zones, "", 2).len(), 2);
    }
}
