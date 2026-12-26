//! Pages with a few settings of one or two programs each

use byo_kit::page::Page;

use crate::parts::{Rows, card, row, select, switch, with_own};
use crate::settings::Settings;

/// “Files and search”: `byo-files` and `byo-search`
pub fn draw_files(settings: &Settings, page: &mut Page) {
    card("archives", "Archives", page, |page| {
        row("archives-r", "Opening an archive", "", page, |page| {
            let options = "extract=Extracts it\nbrowse=Shows what is in it";
            let value = settings.get("files-open-archives");
            select("opt-files-open-archives", options, value, page);
        });
    });
    card("finding", "Search", page, |page| {
        let note = "Otherwise only their names count";
        row("content-r", "Look into files", note, page, |page| {
            switch("opt-search-content", settings.is("search-content"), page);
        });
    });
}

/// “Screenshots”: `byo-capture`. What one chooses each time, such as the timer, is in its own bar.
pub fn draw_capture(settings: &Settings, page: &mut Page) {
    card("capture", "Pictures and videos", page, |page| {
        let mut rows = Rows::new("capture");
        rows.next(page);
        let place = settings.get("capture-save-to");
        let note = match place {
            "clipboard" => "Videos go to the desktop",
            _ => "",
        };
        row("capture-save-r", "Save to", note, page, |page| {
            let places = "desktop=Desktop\ndocuments=Documents\npictures=Pictures\n\
                          clipboard=Clipboard";
            let folder = || place.rsplit('/').next().unwrap_or(place).to_owned();
            let places = with_own(places, place, folder);
            select("opt-capture-save-to", &places, place, page);
        });
        let switches = [
            ("pointer", "Show the pointer", ""),
            (
                "thumbnail",
                "Small picture afterwards",
                "In the corner for a few seconds, to open it or drag it somewhere",
            ),
            ("shadow", "Shadows of windows", ""),
        ];
        for (key, label, note) in switches {
            rows.next(page);
            let name = format!("capture-{key}");
            row(&format!("{name}-r"), label, note, page, |page| {
                switch(&format!("opt-{name}"), settings.is(&name), page);
            });
        }
    });
    card("videos", "Videos", page, |page| {
        let mut rows = Rows::new("videos");
        rows.next(page);
        row(
            "capture-sound-r",
            "Sound of the computer",
            "",
            page,
            |page| {
                let is_on = settings.is("capture-computer-sound");
                switch("opt-capture-computer-sound", is_on, page);
            },
        );
        rows.next(page);
        row("capture-rate-r", "Pictures per second", "", page, |page| {
            let rate = settings.get("capture-pictures-per-second");
            let rates = with_own("15=15\n30=30\n60=60", rate, || rate.to_owned());
            select("opt-capture-pictures-per-second", &rates, rate, page);
        });
    });
}

/// For how long nobody does anything, in minutes
fn minutes(value: &str) -> String {
    let options = "1=After 1 minute\n5=After 5 minutes\n10=After 10 minutes\n\
                   30=After 30 minutes\n60=After an hour\n0=Never";
    with_own(options, value, || format!("After {value} minutes"))
}

/// “Lock screen and passwords”: `byo-lock` and `byo-passwords`
pub fn draw_lock(settings: &Settings, page: &mut Page) {
    card("locking", "Lock screen", page, |page| {
        let mut rows = Rows::new("locking");
        rows.next(page);
        let note = "If nobody uses the computer";
        row("lock-after-r", "Lock it by itself", note, page, |page| {
            let after = settings.get("lock-after");
            select("opt-lock-after", &minutes(after), after, page);
        });
        rows.next(page);
        row(
            "lock-sleep-r",
            "Lock it before sleeping",
            "",
            page,
            |page| {
                switch("opt-lock-sleep", settings.is("lock-sleep"), page);
            },
        );
    });
    card("passwords", "Passwords", page, |page| {
        let note = "If nobody uses the file with them";
        row(
            "passwords-r",
            "Lock them by themselves",
            note,
            page,
            |page| {
                let after = settings.get("passwords-lock-after");
                select("opt-passwords-lock-after", &minutes(after), after, page);
            },
        );
    });
}
