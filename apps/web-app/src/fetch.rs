//! Gets what is needed to make an app from a website: its page, its manifest and its icons.
//!
//! The engine doesn't tell anyone about manifests, so they are read here once more, with curl, and only when someone wants
//! to have an app. Nobody is logged in there, so a page that needs that may look different.

use std::io::Read;
use std::process::{Command, Stdio};

use byo_webview::url::Url;

use crate::icon;
use crate::manifest::{Display, Icon, Manifest, name, sort};
use crate::page::Head;

/// How much there can be of a page, a manifest and an icon
const LARGEST_PAGE: u64 = 8 << 20;
const LARGEST_MANIFEST: u64 = 1 << 20;
const LARGEST_ICON: u64 = 8 << 20;
/// How many icons are tried until there is one that can be read
const ICONS: usize = 4;

/// What an app would be like
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub manifest: Manifest,
    /// The website says itself that it is an app.
    pub is_app: bool,
    /// As a PNG file, in the shape that it is shown in
    pub icon: Option<Vec<u8>>,
}

/// What `--write-out` adds is after the last line break.
fn split(mut data: Vec<u8>) -> Option<(Url, Vec<u8>)> {
    let at = data.iter().rposition(|b| *b == b'\n')?;
    let url = Url::parse(std::str::from_utf8(&data[at + 1..]).ok()?)?;
    data.truncate(at);
    Some((url, data))
}

/// Returns where it was in the end, and what is there.
fn get(url: &Url, limit: u64) -> Result<(Url, Vec<u8>), String> {
    if !url.is_safe() {
        return Err("The connection to the website isn’t encrypted.".into());
    }
    // Everything has to be encrypted, except for what is on this computer.
    let schemes = match url.to_string().starts_with("https:") {
        true => "=https",
        false => "=http,https",
    };
    let mut curl = Command::new("curl")
        // First, so that nobody's settings count
        .arg("-q")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--globoff",
            "--location",
        ])
        .args([
            "--max-redirs",
            "5",
            "--connect-timeout",
            "8",
            "--max-time",
            "20",
        ])
        .args(["--proto", schemes, "--proto-redir", schemes])
        .args(["--max-filesize", &limit.to_string()])
        .args(["--user-agent", "Mozilla/5.0 (compatible; BYO/OS)"])
        .args([
            "--write-out",
            "\\n%{url_effective}",
            "--url",
            &url.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    let mut data = Vec::new();
    let read = curl.stdout.take().map(|out| {
        // With space for the address at the end
        out.take(limit + 4096).read_to_end(&mut data)
    });
    // If there is more, it can't write that any more, and ends.
    let status = curl.wait().map_err(|e| e.to_string())?;
    if !status.success() || !matches!(read, Some(Ok(_))) {
        return Err(match status.code() {
            Some(6 | 7) => "The website can’t be reached.".into(),
            Some(28) => "The website took too long to respond.".into(),
            _ => "The website didn’t send the requested data.".into(),
        });
    }
    let (at, data) = split(data).ok_or("The website sent an invalid response.")?;
    match at.is_safe() {
        true => Ok((at, data)),
        false => Err("The connection to the website isn’t encrypted.".into()),
    }
}

/// For a website that has no manifest, or none that can be used. Everything on it belongs to the app then.
pub fn plain(page: &Url, title: &str) -> Manifest {
    Manifest {
        name: name(title).unwrap_or_else(|| page.host().to_owned()),
        id: page.to_string(),
        start: page.clone(),
        scope: page.join("/").unwrap_or_else(|| page.beside()),
        display: Display::default(),
        theme: None,
        background: None,
        icons: Vec::new(),
        shortcuts: Vec::new(),
    }
}

/// Ask the website. `title` is what the page is called in the browser. This takes a while.
pub fn look(address: &str, title: &str) -> Result<Found, String> {
    let page = Url::parse(address).ok_or("Only websites can be installed as apps.")?;
    if !page.is_safe() {
        return Err("Only encrypted websites (https) can be installed as apps.".into());
    }
    // One that sends us elsewhere, such as to where one logs in, says nothing about this one.
    let got = get(&page, LARGEST_PAGE).ok();
    let got = got.filter(|(at, _)| at.has_same_origin(&page));
    let head = got.map(|(at, data)| Head::read(&String::from_utf8_lossy(&data), &at));
    let head = head.unwrap_or_default();
    let manifest = head.manifest.as_ref().and_then(|url| {
        let (at, data) = get(url, LARGEST_MANIFEST)
            .inspect_err(|e| tracing::info!("no manifest at {url}: {e}"))
            .ok()?;
        Manifest::parse(&data, &at, &page)
    });
    let is_app = manifest.is_some();
    let title = head.name.as_deref().unwrap_or(title);
    let mut manifest = manifest.unwrap_or_else(|| plain(&page, title));
    manifest.theme = manifest.theme.or(head.theme);
    if manifest.icons.is_empty() {
        manifest.icons = head.icons;
    }
    manifest
        .icons
        .extend(page.join("/favicon.ico").map(|url| Icon {
            url,
            size: 0,
            is_maskable: false,
        }));
    sort(&mut manifest.icons, icon::SIZE);
    let icon = manifest.icons.iter().take(ICONS).find_map(|one| {
        let (_, data) = get(&one.url, LARGEST_ICON).ok()?;
        icon::draw(&data, one.is_maskable, manifest.background)
    });
    Ok(Found {
        manifest,
        is_app,
        icon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_was_in_the_end() {
        let (url, data) = split(b"a\nb\nhttps://a.org/x".to_vec()).unwrap();
        assert_eq!(
            (url.to_string().as_str(), &*data),
            ("https://a.org/x", &b"a\nb"[..])
        );
        let (_, data) = split(b"\nhttps://a.org/".to_vec()).unwrap();
        assert!(data.is_empty());
        assert_eq!(split(b"no address".to_vec()), None);
    }

    #[test]
    fn what_isnt_encrypted_isnt_an_app() {
        assert!(look("http://a.org/", "A").is_err());
        assert!(look("about:blank", "A").is_err());
        let page = Url::parse("https://a.org/x/y?z").unwrap();
        let app = plain(&page, " ");
        assert_eq!(
            (app.name.as_str(), app.scope.to_string().as_str()),
            ("a.org", "https://a.org/")
        );
        assert!(app.start.is_within(&app.scope));
    }
}
