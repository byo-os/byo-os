//! The page about this computer.

use byo_about::Facts;
use byo_kit::page::Page;
use byo_kit::tr;

use crate::parts::{button, card, row};

pub fn draw(facts: &Facts, page: &mut Page) {
    card("computer", tr!("This computer"), page, |page| {
        let version = [("BYO/OS", byo_about::version())];
        for (i, (name, fact)) in facts.iter().chain(&version).enumerate() {
            let id = format!("about-fact-{}", i + 1);
            row(&id, name, "", page, |page| {
                page.text(&format!("{id}-v"), fact, "text-sm text-fg-muted");
            });
        }
    });
    let links = [
        ("device", tr!("Hardware details"), tr!("Device Info")),
        ("licenses", tr!("Software licenses"), tr!("Licenses")),
        ("config", tr!("Advanced settings"), tr!("Config Editor")),
    ];
    card("more", tr!("More"), page, |page| {
        for (id, label, app) in links {
            row(&format!("more-{id}"), label, "", page, |page| {
                button(&format!("launch-{id}"), app, "default", page);
            });
        }
    });
}
