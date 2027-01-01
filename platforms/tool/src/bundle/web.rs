//! Files for a web server. The page is that of the platform. It reads `app.json`, which says what there is, as a page can't look into a
//! folder.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use super::Place;
use crate::Result;
use crate::apps::{App, folders, name_of};
use crate::build::Look;
use crate::data::LINKS;

#[derive(Serialize)]
struct Start<'a> {
    id: &'a str,
    name: &'a str,
    program: String,
    look: &'a str,
    /// All in `share`
    files: Vec<String>,
    /// Other names for some of them
    links: BTreeMap<String, String>,
}

pub fn place(folder: &Path) -> Place {
    Place {
        bundle: folder.to_owned(),
        programs: folder.join("bin"),
        share: folder.join("share"),
        config: folder.to_owned(),
        source: None,
    }
}

/// The file that something in a folder stands for, such as `../pictures/a.png`
fn resolved(folder: &str, to: &str) -> String {
    let mut parts: Vec<&str> = folder.split('/').collect();
    for part in to.split('/') {
        match part {
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn list(
    folder: &Path,
    path: &str,
    found: &mut Vec<String>,
    links: &mut BTreeMap<String, String>,
) -> Result<()> {
    for file in folders(folder)? {
        if name_of(&file) == LINKS {
            let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let all = text.lines().filter_map(|l| l.split_once('\t'));
            links.extend(all.map(|(n, to)| (format!("{path}/{n}"), resolved(path, to))));
            continue;
        }
        let path = format!("{path}/{}", name_of(&file));
        if file.is_dir() {
            list(&file, &path, found, links)?;
        } else {
            found.push(path);
        }
    }
    Ok(())
}

pub fn finish(place: &Place, app: &App, look: Look) -> Result<String> {
    if !place.bundle.join("index.html").is_file() {
        return Err("The platform doesn’t have a page yet that shows what the app draws.".into());
    }
    let mut files = Vec::new();
    let mut links = BTreeMap::new();
    list(&place.share, "share", &mut files, &mut links)?;
    let start = Start {
        id: &app.id,
        name: &app.name,
        program: format!("bin/{}.wasm", app.program),
        look: look.name(),
        files,
        links,
    };
    let text = serde_json::to_string_pretty(&start).map_err(|e| e.to_string())?;
    crate::write(&place.bundle.join("app.json"), text)?;
    Ok("index.html".into())
}
