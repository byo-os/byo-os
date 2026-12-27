//! The page about this computer.

use byo_about::{Facts, VERSION};
use byo_kit::page::Page;

use crate::parts::{button, card, row};

pub fn draw(facts: &Facts, page: &mut Page) {
    card("computer", "This computer", page, |page| {
        let version = [("BYO/OS", VERSION.to_owned())];
        for (i, (name, fact)) in facts.iter().chain(&version).enumerate() {
            let id = format!("about-fact-{}", i + 1);
            row(&id, name, "", page, |page| {
                page.text(&format!("{id}-v"), fact, "text-sm text-fg-muted");
            });
        }
    });
    let links = [
        ("device", "Everything that is in it", "Device Info"),
        ("licenses", "Who made what is in BYO/OS", "Licenses"),
        (
            "config",
            "All settings, also those without a page",
            "Config Editor",
        ),
    ];
    card("more", "More", page, |page| {
        for (id, label, app) in links {
            row(&format!("more-{id}"), label, "", page, |page| {
                button(&format!("launch-{id}"), app, "default", page);
            });
        }
    });
}
