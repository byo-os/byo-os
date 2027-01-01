//! Wikimedia Commons: the picture of the day, and “featured pictures”, which people there have chosen as the best ones.
//!
//! It is asked with `api.php`, see <https://www.mediawiki.org/wiki/API:Imageinfo> and `WALLPAPERS.md`.

use byo_kit::tr_later;
use byo_kit::uri;
use jiff::civil::Date;
use serde_json::Value;

use crate::source::{Entry, Part, Picture, Source, Trouble, link, plain};

pub struct Commons;

const API: &str = "https://commons.wikimedia.org/w/api.php";

/// The picture of the day, whose lists have one for each
const TODAY: &str = "today";

/// Topics, and the category that each is about, with all that are in it
const CATEGORIES: [(&str, &str); 8] = [
    ("landscapes", "Featured pictures of landscapes"),
    ("water", "Featured pictures of bodies of water"),
    ("sky", "Featured pictures of astronomy"),
    ("mammals", "Featured pictures of mammals"),
    ("birds", "Featured pictures of birds"),
    ("cities", "Featured pictures of cityscapes"),
    ("buildings", "Featured pictures of buildings"),
    ("night", "Featured night photography"),
];

/// How many there are in a part of a list. For more, there would be no addresses of smaller files.
const COUNT: &str = "50";

/// What we need to know about each
const FACTS: &str = "ObjectName|Artist|Attribution|LicenseShortName|LicenseUrl|NonFree";

/// How wide files can be there. All others are made for whoever asks, or refused.
const WIDTHS: [u32; 2] = [1920, 3840];

/// The width of the file for a screen, so that a photo of 3 to 2 or 16 to 9 fills it
fn width_for((width, height): (u32, u32)) -> u32 {
    let needed = width.max(height * 16 / 9);
    let found = WIDTHS.iter().find(|w| **w >= needed);
    *found.unwrap_or(&WIDTHS[1])
}

fn day(from: &str) -> Option<Date> {
    from.parse().ok()
}

/// Licenses that let everyone use a picture, if they say who made it
fn is_free(license: &str) -> bool {
    let license = license.to_ascii_lowercase();
    let is = |start: &str| {
        // “CC BY-NC” begins like “CC BY”, so there has to be a version.
        let rest = license.strip_prefix(start);
        rest.is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
    };
    license == "public domain" || license.starts_with("cc0") || is("cc by ") || is("cc by-sa ")
}

fn number(value: &Value) -> u32 {
    value.as_u64().and_then(|n| n.try_into().ok()).unwrap_or(0)
}

fn read_page(page: &Value) -> Option<Picture> {
    let info = page["imageinfo"].get(0)?;
    if !matches!(info["mime"].as_str()?, "image/jpeg" | "image/png") {
        return None;
    }
    let about = &info["extmetadata"];
    // Values can be numbers, too.
    let fact = |name: &str| about[name]["value"].as_str().unwrap_or_default();
    let license = plain(fact("LicenseShortName"), 60);
    if !is_free(&license) || !about["NonFree"].is_null() {
        return None;
    }
    let file = page["title"].as_str()?;
    let file = file.split_once(':').map_or(file, |(_, name)| name);
    let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
    let title = Some(plain(fact("ObjectName"), 120)).filter(|t| !t.is_empty());
    // Some say how they want to be named.
    let by = ["Attribution", "Artist"].map(|name| plain(fact(name), 160));
    let by = by.into_iter().find(|b| !b.is_empty());
    let url = info["thumburl"].as_str().or(info["url"].as_str())?;
    Some(Picture {
        id: format!("commons-{}", page["pageid"].as_u64()?),
        title: title.unwrap_or_else(|| plain(name, 120)),
        by: by.unwrap_or_else(|| tr_later!("Unknown author").into()),
        date: String::new(),
        license,
        license_url: link(fact("LicenseUrl")),
        page: link(info["descriptionurl"].as_str()?),
        url: link(url),
        width: number(&info["width"]),
        height: number(&info["height"]),
        is_art: false,
    })
}

/// The address for some pictures, with all that has to be known about them
pub fn query(what: Vec<(&str, String)>, size: (u32, u32)) -> String {
    let mut all = vec![
        ("action", "query".to_owned()),
        ("format", "json".to_owned()),
        ("formatversion", "2".to_owned()),
        // It says so if it has too much to do.
        ("maxlag", "5".to_owned()),
    ];
    all.extend(what);
    all.extend([
        ("prop", "imageinfo".to_owned()),
        ("iiprop", "url|size|mime|extmetadata".to_owned()),
        ("iiurlwidth", width_for(size).to_string()),
        ("iiextmetadatafilter", FACTS.to_owned()),
    ]);
    let all = all.iter();
    let all: Vec<_> = all
        .map(|(name, value)| format!("{name}={}", uri::encode(value.as_bytes())))
        .collect();
    format!("{API}?{}", all.join("&"))
}

/// All of an answer, and the pictures in it that can be used
pub fn read_entries(data: &[u8]) -> Result<(Value, Vec<Entry>), Trouble> {
    let all: Value = serde_json::from_slice(data).map_err(|_| Trouble::Broken)?;
    match all["error"]["code"].as_str() {
        None => {}
        Some("maxlag" | "ratelimited" | "readonly") => return Err(Trouble::Busy(None)),
        // The search has too much to do.
        Some("cirrussearch-too-busy-error") => return Err(Trouble::Busy(Some(60))),
        Some(code) => {
            tracing::warn!("Wikimedia Commons says {code}");
            return Err(Trouble::Broken);
        }
    }
    if !all.is_object() {
        return Err(Trouble::Broken);
    }
    let pages = all["query"]["pages"].as_array();
    let pictures = pages.into_iter().flatten().filter_map(read_page);
    let entries = pictures.map(|p| Entry {
        id: p.id.clone(),
        picture: Some(p),
    });
    let entries = entries.collect();
    Ok((all, entries))
}

/// How wide small pictures are. It is one of the sizes that are there already.
const SMALL: &str = "/500px-";

pub fn small(picture: &Picture) -> String {
    let widths = WIDTHS.map(|w| format!("/{w}px-"));
    let found = widths.iter().find(|w| picture.url.contains(w.as_str()));
    found.map_or_else(
        || picture.url.clone(),
        |width| picture.url.replace(width.as_str(), SMALL),
    )
}

impl Source for Commons {
    fn name(&self) -> &'static str {
        "commons"
    }

    fn label(&self) -> &'static str {
        "Wikimedia Commons"
    }

    fn host(&self) -> &'static str {
        "commons.wikimedia.org"
    }

    fn family(&self) -> &'static str {
        "wikimedia.org"
    }

    fn topics(&self) -> &'static [(&'static str, &'static str)] {
        &[
            (TODAY, tr_later!("Picture of the day")),
            // Translators: Pictures of nature
            ("landscapes", tr_later!("Landscapes")),
            ("water", tr_later!("Water")),
            ("sky", tr_later!("Sky and space")),
            ("mammals", tr_later!("Mammals")),
            ("birds", tr_later!("Birds")),
            ("cities", tr_later!("Cities")),
            ("buildings", tr_later!("buildings", "Architecture")),
            ("night", tr_later!("Night")),
        ]
    }

    fn first(&self, topic: &str, today: Date) -> String {
        match topic {
            TODAY => today.to_string(),
            _ => "0".into(),
        }
    }

    fn list(&self, topic: &str, from: &str, size: (u32, u32)) -> String {
        let category = CATEGORIES.iter().find(|c| c.0 == topic);
        let what = match category {
            // The page about a day has the picture on it.
            None => vec![
                ("generator", "images".to_owned()),
                ("titles", format!("Template:Potd/{from}")),
                ("gimlimit", "10".to_owned()),
            ],
            Some((_, category)) => {
                let (width, height) = (size.0.saturating_sub(1), size.1.saturating_sub(1));
                let search = format!(
                    "deepcategory:\"{category}\" filew:>{width} fileh:>{height} filemime:image/jpeg"
                );
                vec![
                    ("generator", "search".to_owned()),
                    ("gsrsearch", search),
                    ("gsrnamespace", "6".to_owned()),
                    ("gsrlimit", COUNT.to_owned()),
                    ("gsroffset", from.to_owned()),
                ]
            }
        };
        query(what, size)
    }

    fn small(&self, picture: &Picture) -> String {
        small(picture)
    }

    fn read_list(&self, topic: &str, from: &str, data: &[u8]) -> Result<Part, Trouble> {
        let (all, entries) = read_entries(data)?;
        let next = match topic {
            // Before that, there were none.
            TODAY => (day(from).filter(|d| d.year() >= 2010))
                .and_then(|d| d.yesterday().ok())
                .map(|d| d.to_string()),
            _ => {
                let next = &all["continue"]["gsroffset"];
                next.as_u64().map(|n| n.to_string())
            }
        };
        Ok(Part { entries, next })
    }
}

/// In the shape that the documentation shows, with invented pictures
#[cfg(test)]
pub const EXAMPLE: &str = r#"{
 "continue": {"gsroffset": 50, "continue": "gsroffset||"},
 "query": {"pages": [
  {"pageid": 101, "ns": 6, "title": "File:Some lake 01.jpg", "index": 1, "imagerepository": "local", "imageinfo": [{
    "size": 9000000, "width": 6000, "height": 4000,
    "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Some_lake_01.jpg/3840px-Some_lake_01.jpg",
    "thumbwidth": 3840, "thumbheight": 2560,
    "url": "https://upload.wikimedia.org/wikipedia/commons/a/ab/Some_lake_01.jpg",
    "descriptionurl": "https://commons.wikimedia.org/wiki/File:Some_lake_01.jpg",
    "descriptionshorturl": "https://commons.wikimedia.org/w/index.php?curid=101",
    "mime": "image/jpeg",
    "extmetadata": {
      "ObjectName": {"value": "Some lake 01", "source": "mediawiki-metadata", "hidden": ""},
      "Artist": {"value": "<a href=\"//commons.wikimedia.org/wiki/User:Ana\" title=\"User:Ana\">Ana</a>", "source": "commons-desc-page"},
      "LicenseShortName": {"value": "CC BY-SA 4.0", "source": "commons-desc-page", "hidden": ""},
      "LicenseUrl": {"value": "https://creativecommons.org/licenses/by-sa/4.0", "source": "commons-desc-page", "hidden": ""}
    }}]},
  {"pageid": 102, "ns": 6, "title": "File:Not for all.jpg", "index": 2, "imageinfo": [{
    "width": 6000, "height": 4000, "url": "https://upload.wikimedia.org/x.jpg", "mime": "image/jpeg",
    "descriptionurl": "https://commons.wikimedia.org/wiki/File:Not_for_all.jpg",
    "extmetadata": {"LicenseShortName": {"value": "CC BY-NC-SA 4.0"}}}]},
  {"pageid": 103, "ns": 6, "title": "File:Cup.svg", "index": 3, "imageinfo": [{
    "width": 600, "height": 400, "url": "https://upload.wikimedia.org/c.svg", "mime": "image/svg+xml",
    "descriptionurl": "https://commons.wikimedia.org/wiki/File:Cup.svg",
    "extmetadata": {"LicenseShortName": {"value": "CC0"}}}]},
  {"pageid": 104, "ns": 6, "title": "File:Without anything.jpg", "index": 4}
 ]}
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list() {
        let part = Commons.read_list("landscapes", "0", EXAMPLE.as_bytes());
        let part = part.unwrap();
        assert_eq!(part.next.as_deref(), Some("50"));
        // The others aren't free, no photo, or nobody says what they are.
        assert_eq!(part.entries.len(), 1);
        let lake = part.entries[0].picture.clone().unwrap();
        assert_eq!((&*lake.id, &*lake.title), ("commons-101", "Some lake 01"));
        assert_eq!((&*lake.by, &*lake.license), ("Ana", "CC BY-SA 4.0"));
        assert!(lake.url.contains("/3840px-"), "{}", lake.url);
        assert!(lake.page.ends_with("File:Some_lake_01.jpg"));
        assert!(lake.fits((3456, 2234)));
        // The last part has no `continue`, and an empty one no `query`.
        let end = Commons.read_list("landscapes", "50", br#"{"batchcomplete":true}"#);
        assert_eq!(end, Ok(Part::default()));
    }

    #[test]
    fn too_much_to_do() {
        let lag =
            br#"{"error":{"code":"maxlag","info":"Waiting for x: 9 seconds lagged","lag":9}}"#;
        let read = |data| Commons.read_list("landscapes", "0", data);
        assert_eq!(read(lag), Err(Trouble::Busy(None)));
        assert_eq!(
            read(br#"{"error":{"code":"badvalue"}}"#),
            Err(Trouble::Broken)
        );
        assert_eq!(read(b"<html>"), Err(Trouble::Broken));
        assert_eq!(read(b"[]"), Err(Trouble::Broken));
    }

    #[test]
    fn addresses() {
        let url = Commons.list("landscapes", "50", (1920, 1080));
        assert!(
            url.starts_with("https://commons.wikimedia.org/w/api.php?action=query&format=json")
        );
        for part in [
            "&maxlag=5&",
            "&gsrsearch=deepcategory%3A%22Featured%20pictures%20of%20landscapes%22%20filew%3A%3E1919",
            "&gsroffset=50&",
            "&iiprop=url%7Csize%7Cmime%7Cextmetadata&iiurlwidth=1920&",
        ] {
            assert!(url.contains(part), "no {part} in {url}");
        }
        let url = Commons.list(TODAY, "2026-12-27", (3456, 2234));
        assert!(url.contains("&titles=Template%3APotd/2026-12-27&"), "{url}");
        assert!(url.contains("&iiurlwidth=3840&"), "{url}");
        for (topic, _) in Commons.topics() {
            assert!(*topic == TODAY || CATEGORIES.iter().any(|c| c.0 == *topic));
        }
    }

    #[test]
    fn days() {
        let today = jiff::civil::date(2027, 1, 1);
        let from = Commons.first(TODAY, today);
        let part = Commons.read_list(TODAY, &from, EXAMPLE.as_bytes()).unwrap();
        assert_eq!(part.next.as_deref(), Some("2026-12-31"));
        let part = Commons.read_list(TODAY, "nonsense", EXAMPLE.as_bytes());
        assert_eq!(part.unwrap().next, None);
    }

    #[test]
    fn licenses() {
        for good in [
            "CC BY 4.0",
            "CC BY-SA 3.0 de",
            "CC0",
            "Public domain",
            "CC BY 2.0",
        ] {
            assert!(is_free(good), "{good}");
        }
        for bad in [
            "CC BY-NC 2.0",
            "CC BY-NC-ND 4.0",
            "CC BY-ND 4.0",
            "GFDL",
            "FAL",
            "",
            "CC BY",
        ] {
            assert!(!is_free(bad), "{bad}");
        }
    }

    #[test]
    fn widths() {
        assert_eq!(width_for((1920, 1080)), 1920);
        assert_eq!(width_for((1920, 1200)), 3840);
        assert_eq!(width_for((5120, 2880)), 3840);
        assert_eq!(width_for((1280, 720)), 1920);
    }
}
