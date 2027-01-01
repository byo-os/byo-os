//! Gets what is needed to make an app from a website: its page, its manifest and its icons.
//!
//! The engine doesn't tell anyone about manifests, so they are read here once more, with curl, and only when someone wants
//! to have an app. Nobody is logged in there, so a page that needs that may look different.

use std::time::Duration;

use byo_kit::tr;
use byo_kit::web::{Curl, Fetch, Hosts, Request, Trouble};
use byo_webview::url::Url;

use crate::handlers::Handlers;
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

/// Returns where it was in the end, and what is there.
fn get(web: &dyn Fetch, url: &Url, limit: u64) -> Result<(Url, Vec<u8>), String> {
    if !url.is_safe() {
        return Err(tr!("The connection to the website isn’t encrypted.").into());
    }
    let request = Request {
        hosts: Hosts::Any,
        moves: 5,
        largest: limit,
        connect: Duration::from_secs(8),
        time: Duration::from_secs(20),
        ..Request::new(url.to_string(), "Mozilla/5.0 (compatible; BYO/OS)")
    };
    let reply = web.get(&request).map_err(|trouble| match trouble {
        Trouble::Offline => tr!("The website can’t be reached."),
        Trouble::Slow => tr!("The website took too long to respond."),
        _ => tr!("The website didn’t send the requested data."),
    })?;
    if !(200..300).contains(&reply.status) {
        return Err(tr!("The website didn’t send the requested data.").into());
    }
    let at = Url::parse(&reply.url).ok_or(tr!("The website sent an invalid response."))?;
    Ok((at, reply.body))
}

/// For a website that has no manifest, or none that can be used. Everything on it belongs to the app then.
pub fn plain(page: &Url, title: &str) -> Manifest {
    Manifest {
        name: name(title).unwrap_or_else(|| page.host().to_owned()),
        id: page.to_string(),
        start: page.clone(),
        scope: page.join("/").unwrap_or_else(|| page.beside()),
        display: Display::default(),
        is_overlay: false,
        theme: None,
        theme_dark: None,
        background: None,
        icons: Vec::new(),
        shortcuts: Vec::new(),
        handlers: Handlers::default(),
    }
}

/// Ask the website. `title` is what the page is called in the browser. This takes a while.
pub fn look(address: &str, title: &str) -> Result<Found, String> {
    look_with(&Curl, address, title)
}

fn look_with(web: &dyn Fetch, address: &str, title: &str) -> Result<Found, String> {
    let page = Url::parse(address).ok_or(tr!("Only websites can be installed as apps."))?;
    if !page.is_safe() {
        return Err(tr!("Only encrypted websites (https) can be installed as apps.").into());
    }
    // One that sends us elsewhere, such as to where one logs in, says nothing about this one.
    let got = get(web, &page, LARGEST_PAGE).ok();
    let got = got.filter(|(at, _)| at.has_same_origin(&page));
    let head = got.map(|(at, data)| Head::read(&String::from_utf8_lossy(&data), &at));
    let head = head.unwrap_or_default();
    let manifest = head.manifest.as_ref().and_then(|url| {
        let (at, data) = get(web, url, LARGEST_MANIFEST)
            .inspect_err(|e| tracing::info!("no manifest at {url}: {e}"))
            .ok()?;
        Manifest::parse(&data, &at, &page)
    });
    let is_app = manifest.is_some();
    let title = head.name.as_deref().unwrap_or(title);
    let mut manifest = manifest.unwrap_or_else(|| plain(&page, title));
    manifest.theme = manifest.theme.or(head.theme);
    manifest.theme_dark = head.theme_dark;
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
        let (_, data) = get(web, &one.url, LARGEST_ICON).ok()?;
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
    use byo_kit::web::Reply;

    use super::*;

    /// A website with one page and a manifest
    struct Site;

    impl Fetch for Site {
        fn get(&self, request: &Request) -> Result<Reply, Trouble> {
            let body: &[u8] = match request.url.as_str() {
                "https://a.org/" => {
                    b"<html><head><title>Page</title><link rel=manifest href=/app/m.json>\
                    <meta name=theme-color media='(prefers-color-scheme: dark)' content=#123></head></html>"
                }
                "https://a.org/app/m.json" => br#"{"name": "The App", "start_url": "/app/"}"#,
                "https://slow.org/" => return Err(Trouble::Slow),
                _ => return Ok(Reply::of(404, &[], b"")),
            };
            let mut reply = Reply::of(200, &[], body);
            reply.url.clone_from(&request.url);
            Ok(reply)
        }
    }

    #[test]
    fn what_a_website_says() {
        let found = look_with(&Site, "https://a.org/", "Something").unwrap();
        assert!(found.is_app && found.icon.is_none());
        assert_eq!(found.manifest.name, "The App");
        assert_eq!(found.manifest.theme_dark, Some(0x11_2233));
        assert_eq!(found.manifest.start.to_string(), "https://a.org/app/");
        // One that says nothing can still be an app.
        let found = look_with(&Site, "https://slow.org/", "Slow").unwrap();
        assert!(!found.is_app);
        assert_eq!(found.manifest.name, "Slow");
        let get = |url: &str| get(&Site, &Url::parse(url).unwrap(), 1000).map(|_| ());
        assert_eq!(get("https://a.org/"), Ok(()));
        let slow = "The website took too long to respond.".to_owned();
        assert_eq!(get("https://slow.org/"), Err(slow));
        let nothing = "The website didn’t send the requested data.".to_owned();
        assert_eq!(get("https://a.org/x"), Err(nothing));
        assert!(get("http://a.org/").is_err());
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
