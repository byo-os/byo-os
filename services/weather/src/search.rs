//! Finding places by their names, with Nominatim, as in Maps. Its rules are the same here: only what
//! someone wants to know at that moment, at most one request per second, and nothing while they type.

use byo_kit::uri::encode;
use serde_json::Value;

use crate::place::At;

/// How many are asked for
const MOST: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub label: String,
    pub detail: String,
    pub at: At,
    /// Two letters, or nothing
    pub country: String,
}

/// Only the text and the languages. It doesn't say where someone is or what they look at.
pub fn url(server: &str, text: &str, languages: &str) -> String {
    let server = server.trim_end_matches('/');
    let text = encode(text.as_bytes());
    let languages = encode(languages.as_bytes());
    format!(
        "{server}/search?format=jsonv2&addressdetails=1&limit={MOST}&q={text}&accept-language={languages}"
    )
}

/// What people want names to be in, such as `pt-PT,pt,en`
pub fn languages() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].map(std::env::var);
    let set = set.into_iter().flatten().find(|l| !l.is_empty());
    languages_of(&set.unwrap_or_default())
}

fn languages_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.len() < 2 || name == "POSIX" || !name.chars().all(is_plain) {
        return "en".to_owned();
    }
    let short = name.split('_').next().unwrap_or(name);
    let mut all = vec![name.replace('_', "-"), short.to_owned(), "en".to_owned()];
    all.dedup();
    all.join(",")
}

fn text(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default();
    byo_kit::out::clean(text, 200)
        .replace('\n', " ")
        .trim()
        .to_owned()
}

fn read_one(value: &Value) -> Option<Found> {
    // They are texts.
    let number = |name: &str| value[name].as_str()?.parse::<f64>().ok();
    let at = At::new(number("lat")?, number("lon")?)?;
    let all = text(&value["display_name"]);
    let first = all.split(',').next().unwrap_or_default().trim();
    let label = match text(&value["name"]) {
        name if name.is_empty() => first.to_owned(),
        name => name,
    };
    // The whole address is long. The region and the country tell apart those with the same name.
    let address = &value["address"];
    let region = text(&address["state"]);
    let country = text(&address["country"]);
    let mut parts = vec![region, country];
    parts.retain(|p| !p.is_empty() && *p != label);
    let code = text(&address["country_code"]);
    let is_code = code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic());
    (!label.is_empty()).then(|| Found {
        label,
        detail: parts.join(", "),
        at,
        country: if is_code { code } else { String::new() },
    })
}

pub fn read(data: &[u8]) -> Option<Vec<Found>> {
    let all: Value = serde_json::from_slice(data).ok()?;
    let all = all.as_array()?.iter().filter_map(read_one);
    let mut found: Vec<Found> = Vec::new();
    for one in all {
        // A town and what it is the seat of are the same here, and nobody could tell apart those that look the same.
        let is_same =
            |f: &Found| f.at == one.at || (&f.label, &f.detail) == (&one.label, &one.detail);
        if !found.iter().any(is_same) {
            found.push(one);
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking() {
        assert_eq!(
            url("https://n.example.org/", "Vila & Rio", "pt,en"),
            "https://n.example.org/search?format=jsonv2&addressdetails=1&limit=8&q=Vila%20%26%20Rio\
             &accept-language=pt%2Cen"
        );
        assert_eq!(languages_of("pt_PT.UTF-8"), "pt-PT,pt,en");
        assert_eq!(languages_of("en_GB"), "en-GB,en");
        assert_eq!(languages_of("C"), "en");
    }

    #[test]
    fn reading() {
        let data = r#"[
            {"lat":"38.7077507","lon":"-9.1365919","name":"Lisboa","display_name":"Lisboa, Portugal",
             "address":{"city":"Lisboa","country":"Portugal","country_code":"pt"}},
            {"lat":"38.7077","lon":"-9.1366","name":"Lisboa","display_name":"Lisboa, Portugal"},
            {"lat":"38.9","lon":"-9.1","name":"Lisboa","address":{"county":"Lisboa","country":"Portugal"}},
            {"lat":"44.77","lon":"-117.17","name":"","display_name":"Halfway, Baker County, United States",
             "address":{"state":"Oregon","country":"United States","country_code":"us"}},
            {"lat":"100","lon":"2","name":"x"}, {"lat":1,"lon":2,"name":"y"}, 5
        ]"#;
        let all = read(data.as_bytes()).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((&*all[0].label, &*all[0].detail), ("Lisboa", "Portugal"));
        assert_eq!(all[0].at.text().0, "38.70");
        assert_eq!(all[1].label, "Halfway");
        assert_eq!(all[1].detail, "Oregon, United States");
        assert_eq!(all[1].country, "us");
        assert_eq!(read(b"[]"), Some(Vec::new()));
        assert_eq!(read(b"<html>"), None);
    }
}
