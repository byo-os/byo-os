//! Paintings of museums, of which only those are taken that belong to everyone: the Art Institute of Chicago
//! (<https://api.artic.edu/docs/>) and The Met (<https://metmuseum.github.io/>).

use byo_kit::tr_later;
use byo_kit::uri;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::source::{Entry, Part, Picture, Source, Trouble, link, plain};

const FREE: &str = tr_later!("Public domain");
const CC0: &str = "https://creativecommons.org/publicdomain/zero/1.0/";

/// How many there are in a part of a list. Both allow this many.
const COUNT: usize = 100;

fn read(data: &[u8]) -> Result<Value, Trouble> {
    let all: Value = serde_json::from_slice(data).map_err(|_| Trouble::Broken)?;
    all.is_object().then_some(all).ok_or(Trouble::Broken)
}

fn words(value: &Value, most: usize) -> String {
    plain(value.as_str().unwrap_or_default(), most)
}

fn or(text: String, default: &str) -> String {
    match text.is_empty() {
        true => default.to_owned(),
        false => text,
    }
}

// -- Chicago ------------------------------------------------------------------------------------

pub struct Chicago;

/// Files that are larger than this are only for its own website.
const WIDEST: u32 = 1686;
/// What pictures have in common there. 1 is for paintings.
const PAINTINGS: u32 = 1;
const PICTURES: &str = "https://www.artic.edu/iiif/2";

fn read_work(work: &Value, pictures: &str) -> Option<Picture> {
    if work["is_public_domain"].as_bool() != Some(true) {
        return None;
    }
    let (id, image) = (work["id"].as_u64()?, work["image_id"].as_str()?);
    if image.is_empty() || !image.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return None;
    }
    let side = |name: &str| work["thumbnail"][name].as_u64().filter(|n| *n > 0);
    let (width, height) = (side("width")?, side("height")?);
    // It doesn't make them larger than they are.
    if width < u64::from(WIDEST) {
        return None;
    }
    let height = height.saturating_mul(u64::from(WIDEST)) / width;
    Some(Picture {
        id: format!("artic-{id}"),
        // Translators: A work of art without a title
        title: or(words(&work["title"], 120), tr_later!("Untitled")),
        by: or(
            words(&work["artist_title"], 160),
            tr_later!("Unknown artist"),
        ),
        date: words(&work["date_display"], 60),
        license: FREE.into(),
        license_url: CC0.into(),
        page: format!("https://www.artic.edu/artworks/{id}"),
        url: format!("{pictures}/{image}/full/{WIDEST},/0/default.jpg"),
        width: WIDEST,
        height: height.try_into().ok()?,
        is_art: true,
    })
}

impl Source for Chicago {
    fn name(&self) -> &'static str {
        "artic"
    }

    fn label(&self) -> &'static str {
        "Art Institute of Chicago"
    }

    fn host(&self) -> &'static str {
        "api.artic.edu"
    }

    fn family(&self) -> &'static str {
        "artic.edu"
    }

    fn topics(&self) -> &'static [(&'static str, &'static str)] {
        &[
            // Translators: Paintings of nature
            ("landscape", tr_later!("Landscapes")),
            ("water", tr_later!("Water")),
            ("flowers", tr_later!("Flowers")),
            ("animals", tr_later!("Animals")),
            ("impressionism", tr_later!("Impressionism")),
        ]
    }

    /// It has its own one for this, and doesn't give pictures to programs without.
    fn header(&self) -> Option<String> {
        Some(format!("AIC-User-Agent: {}", crate::web::AGENT))
    }

    fn first(&self, _topic: &str, _today: Date) -> String {
        "1".into()
    }

    fn list(&self, topic: &str, from: &str, _size: (u32, u32)) -> String {
        let page: u32 = from.parse().unwrap_or(1);
        let query = json!({
            "query": { "bool": { "filter": [
                { "term": { "is_public_domain": true } },
                { "term": { "artwork_type_id": PAINTINGS } },
                { "range": { "thumbnail.width": { "gte": WIDEST } } },
                { "match_phrase": { "term_titles": topic } },
            ] } },
            "fields": [
                "id", "title", "artist_title", "date_display", "is_public_domain", "image_id",
                "thumbnail.width", "thumbnail.height",
            ],
            "limit": COUNT,
            "page": page,
        });
        let query = uri::encode(query.to_string().as_bytes());
        format!("https://api.artic.edu/api/v1/artworks/search?params={query}")
    }

    fn small(&self, picture: &Picture) -> String {
        picture.url.replace(&format!("/{WIDEST},/"), "/400,/")
    }

    fn read_list(&self, _topic: &str, from: &str, data: &[u8]) -> Result<Part, Trouble> {
        let all = read(data)?;
        let works = all["data"].as_array().ok_or(Trouble::Broken)?;
        // They want programs to use the address from here.
        let pictures = all["config"]["iiif_url"].as_str().unwrap_or(PICTURES);
        let entries = works.iter().filter_map(|work| {
            let picture = read_work(work, pictures.trim_end_matches('/'))?;
            Some(Entry {
                id: picture.id.clone(),
                picture: Some(picture),
            })
        });
        let page: u64 = from.parse().unwrap_or(1);
        let pages = all["pagination"]["total_pages"].as_u64().unwrap_or(0);
        // Nobody gets more than the first 1000 there.
        let next = (page < pages.min(10)).then(|| (page + 1).to_string());
        Ok(Part {
            entries: entries.collect(),
            next,
        })
    }
}

// -- The Met ------------------------------------------------------------------------------------

pub struct Met;

const COLLECTION: &str = "https://collectionapi.metmuseum.org/public/collection";

/// Whether the painting is wider than high, from how large it is itself. It doesn't say so for the file.
fn is_wide(work: &Value) -> bool {
    let all = work["measurements"].as_array().into_iter().flatten();
    let mut shapes = all.filter_map(|m| {
        let side = |name: &str| m["elementMeasurements"][name].as_f64();
        let is_all = matches!(
            m["elementName"].as_str(),
            Some("Overall" | "Image" | "Sheet")
        );
        is_all.then(|| Some(side("Width")? / side("Height")?))?
    });
    // If nobody has measured it, its file says it once it is here.
    shapes
        .next()
        .is_none_or(|ratio| (1.1..=2.6).contains(&ratio))
}

impl Source for Met {
    fn name(&self) -> &'static str {
        "met"
    }

    fn label(&self) -> &'static str {
        "The Met"
    }

    fn host(&self) -> &'static str {
        "collectionapi.metmuseum.org"
    }

    fn family(&self) -> &'static str {
        "metmuseum.org"
    }

    fn topics(&self) -> &'static [(&'static str, &'static str)] {
        &[
            // Translators: Paintings of nature
            ("landscapes", tr_later!("Landscapes")),
            ("cities", tr_later!("Cities")),
            ("flowers", tr_later!("Flowers")),
        ]
    }

    fn first(&self, _topic: &str, _today: Date) -> String {
        "0".into()
    }

    fn list(&self, topic: &str, from: &str, _size: (u32, u32)) -> String {
        // Tags are written like this.
        let tag = match topic {
            "cities" => "Cities",
            "flowers" => "Flowers",
            _ => "Landscapes",
        };
        let from: usize = from.parse().unwrap_or(0);
        format!(
            "{COLLECTION}/v1.1/search?q={tag}&tags=true&hasImages=true&medium=Paintings\
             &isPublicDomain=true&limit={COUNT}&offset={from}"
        )
    }

    /// `primaryImageSmall` is always called that.
    fn small(&self, picture: &Picture) -> String {
        picture.url.replace("/original/", "/web-large/")
    }

    fn read_list(&self, _topic: &str, from: &str, data: &[u8]) -> Result<Part, Trouble> {
        let all = read(data)?;
        let total = all["total"].as_u64().ok_or(Trouble::Broken)?;
        // Without any, there is no list, but `null`.
        let ids = all["objectIDs"].as_array().into_iter().flatten();
        let entries = ids.filter_map(|id| {
            Some(Entry {
                id: format!("met-{}", id.as_u64()?),
                picture: None,
            })
        });
        let entries: Vec<_> = entries.collect();
        let from: u64 = from.parse().unwrap_or(0);
        let next = from + COUNT as u64;
        let next = (next < total && !entries.is_empty()).then(|| next.to_string());
        Ok(Part { entries, next })
    }

    fn details(&self, id: &str) -> String {
        let number = id.strip_prefix("met-").unwrap_or(id);
        format!("{COLLECTION}/v1/objects/{number}")
    }

    fn read_details(&self, data: &[u8]) -> Result<Option<Picture>, Trouble> {
        let work = read(data)?;
        let id = work["objectID"].as_u64().ok_or(Trouble::Broken)?;
        let url = link(work["primaryImage"].as_str().unwrap_or_default());
        if work["isPublicDomain"].as_bool() != Some(true) || url.is_empty() || !is_wide(&work) {
            return Ok(None);
        }
        Ok(Some(Picture {
            id: format!("met-{id}"),
            title: or(words(&work["title"], 120), tr_later!("Untitled")),
            by: or(
                words(&work["artistDisplayName"], 160),
                tr_later!("Unknown artist"),
            ),
            date: words(&work["objectDate"], 60),
            license: FREE.into(),
            license_url: CC0.into(),
            page: format!("https://www.metmuseum.org/art/collection/search/{id}"),
            url,
            width: 0,
            height: 0,
            is_art: true,
        }))
    }
}

/// What both have answered, without most of it
#[cfg(test)]
pub mod examples {
    pub const CHICAGO: &str = r#"{"preference":null,
      "pagination":{"total":1697,"limit":100,"offset":0,"total_pages":17,"current_page":1},
      "data":[
        {"_score":44.7,"id":68792,"title":"A Marine","thumbnail":{"width":3000,"height":1949},
         "date_display":"c. 1874\u201375","is_public_domain":true,"artist_title":"George Inness",
         "image_id":"3d2d0842-312e-8d48-708b-d6adde0777bf"},
        {"_score":42.8,"id":1,"title":"Not for all","thumbnail":{"width":3000,"height":2204},
         "date_display":"1950","is_public_domain":false,"artist_title":"A",
         "image_id":"2b219d21-c128-ea2e-cb0b-69d2e9e98e5e"},
        {"_score":42.8,"id":2,"title":null,"thumbnail":null,"date_display":null,
         "is_public_domain":true,"artist_title":null,"image_id":null}],
      "config":{"iiif_url":"https:\/\/www.artic.edu\/iiif\/2","website_url":"https:\/\/www.artic.edu"}}"#;

    pub const MET_LIST: &str = r#"{"total":890,"objectIDs":[438638,438849,436535]}"#;

    pub const MET: &str = r#"{"objectID":436535,"isPublicDomain":true,
      "primaryImage":"https://images.metmuseum.org/CRDImages/ep/original/DP-42549-001.jpg",
      "department":"European Paintings","title":"Wheat Field with Cypresses",
      "artistDisplayName":"Vincent van Gogh","objectDate":"1889",
      "measurements":[
        {"elementName":"Glazing","elementMeasurements":{"Height":75.24765,"Width":94.93269}},
        {"elementName":"Overall","elementDescription":null,"elementMeasurements":{"Height":73.2,"Width":93.4}}],
      "objectURL":"https://www.metmuseum.org/art/collection/search/436535"}"#;
}

#[cfg(test)]
mod tests {
    use super::examples::*;
    use super::*;

    #[test]
    fn chicago() {
        let part = Chicago.read_list("water", "1", CHICAGO.as_bytes()).unwrap();
        assert_eq!((part.entries.len(), part.next.as_deref()), (1, Some("2")));
        let marine = part.entries[0].picture.clone().unwrap();
        assert_eq!((&*marine.id, &*marine.title), ("artic-68792", "A Marine"));
        assert_eq!(
            (&*marine.by, &*marine.date),
            ("George Inness", "c. 1874–75")
        );
        assert_eq!((marine.width, marine.height), (1686, 1095));
        assert_eq!(
            marine.url,
            "https://www.artic.edu/iiif/2/3d2d0842-312e-8d48-708b-d6adde0777bf/full/1686,/0/default.jpg"
        );
        assert!(marine.fits((3456, 2234)));
        let last = Chicago
            .read_list("water", "10", CHICAGO.as_bytes())
            .unwrap();
        assert_eq!(last.next, None);
        assert_eq!(
            Chicago.read_list("water", "1", b"<html>Just a moment"),
            Err(Trouble::Broken)
        );
        let url = Chicago.list("water", "3", (1920, 1080));
        assert!(url.contains("%22page%22%3A3") && url.contains("%22is_public_domain%22%3Atrue"));
    }

    #[test]
    fn met() {
        let part = Met.read_list("cities", "0", MET_LIST.as_bytes()).unwrap();
        assert_eq!((part.entries.len(), part.next.as_deref()), (3, Some("100")));
        assert_eq!(part.entries[2].id, "met-436535");
        assert!(Met.details("met-436535").ends_with("/v1/objects/436535"));
        let none = Met.read_list("cities", "0", br#"{"total":0,"objectIDs":null}"#);
        assert_eq!(none, Ok(Part::default()));
        // This is how it says that something has moved.
        let gone = Met.read_list("cities", "0", br#"{"message":"was retired"}"#);
        assert_eq!(gone, Err(Trouble::Broken));

        let field = Met.read_details(MET.as_bytes()).unwrap().unwrap();
        assert_eq!(field.title, "Wheat Field with Cypresses");
        assert_eq!((&*field.by, &*field.date), ("Vincent van Gogh", "1889"));
        assert!(field.is_art && field.page.ends_with("/436535"));
        for (from, to) in [
            ("\"isPublicDomain\":true", "\"isPublicDomain\":false"),
            (
                "https://images.metmuseum.org/CRDImages/ep/original/DP-42549-001.jpg",
                "",
            ),
            // Higher than wide
            ("\"Width\":93.4", "\"Width\":50.1"),
        ] {
            let other = MET.replace(from, to);
            assert_eq!(Met.read_details(other.as_bytes()), Ok(None), "{to}");
        }
        assert_eq!(Met.read_details(b"<html>"), Err(Trouble::Broken));
    }
}
