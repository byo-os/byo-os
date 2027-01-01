//! What only a phone has: the home screen. What a display is used as is in `screens.rs`.
//! See `services/PHONES.md`.

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::tr;

use crate::parts::{card, row, select};
use crate::settings::Settings;

pub const NAME: &str = "home";

/// The page “Home Screen”
pub fn draw(settings: &Settings, page: &mut Page) {
    card("home", "", page, |page| {
        let note = tr!("The first apps kept in the dock are shown");
        row("home-dock-r", tr!("Apps in the dock"), note, page, |page| {
            let options = &options(&[
                ("0", tr!("None")),
                ("1", "1"),
                ("2", "2"),
                ("3", "3"),
                ("4", "4"),
            ]);
            select(
                "opt-home-dock-size",
                options,
                settings.get("home-dock-size"),
                page,
            );
        });
        let note = tr!("Moves all apps back and removes folders");
        row("home-reset-r", tr!("Default layout"), note, page, |page| {
            let mut props = vec![val("label", tr!("Reset Home Screen")), val("size", "sm")];
            flag_if(&mut props, "disabled", !is_arranged(settings));
            page.put("button", "home-reset", &props);
        });
    });
}

/// Whether someone has moved apps on the home screen
fn is_arranged(settings: &Settings) -> bool {
    !settings.get("home-pages").is_empty()
}

/// Returns whether it was about this.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    match (kind, id) {
        ("press", "home-reset") => {
            let mut page = Page::new(());
            Alert::new(tr!("Reset the home screen?"))
                .text(tr!("All apps go back to where they were at first, and folders are removed. The apps stay installed."))
                .danger("reset", tr!("Reset"))
                .cancel()
                .parent("settings")
                .put("home-ask", &mut page);
            page.send(out);
        }
        ("press", "home-ask") => {
            if Answer::of(props).button == "reset" {
                settings.unset("home-pages", out);
            }
            out.batch(|em| em.destroy("alert", id));
        }
        _ => return false,
    }
    true
}
