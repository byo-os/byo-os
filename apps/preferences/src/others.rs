//! Pages with a few settings of one or two programs each

use byo_kit::out::options;
use byo_kit::page::Page;
use byo_kit::{tr, trc, trn};

use crate::devices;
use crate::finding::Index;
use crate::parts::{button, card, row, select, switch, with_own};
use crate::privacy::Privacy;
use crate::programs::Programs;
use crate::settings::Settings;

/// “Files and Search”: `byo-files` and `byo-search`. `has_others`: there are other devices of one’s own.
pub fn draw_files(settings: &Settings, index: &Index, has_others: bool, page: &mut Page) {
    card("archives", tr!("Archives"), page, |page| {
        // Translators: What happens when someone opens an archive
        row("archives-r", tr!("Opening archives"), "", page, |page| {
            let options = &options(&[
                // Translators: An option: archives are extracted when opened
                ("extract", tr!("Extract")),
                ("browse", tr!("Show contents")),
            ]);
            let value = settings.get("files-open-archives");
            select("opt-files-open-archives", options, value, page);
        });
    });
    // Translators: A heading above settings for searching files
    card("finding", trc!("noun", "Search"), page, |page| {
        let note = tr!("When off, only file names are searched");
        row(
            "content-r",
            tr!("Search file contents"),
            note,
            page,
            |page| {
                switch("opt-search-content", settings.is("search-content"), page);
            },
        );
        if has_others {
            let (label, note) = (
                tr!("Search your other devices"),
                tr!("Only while they’re online"),
            );
            row("search-devices-r", label, note, page, |page| {
                switch("opt-search-devices", settings.is("search-devices"), page);
            });
        }
        row("search-pause-r", tr!("Pause indexing"), "", page, |page| {
            switch("opt-search-pause", settings.is("search-pause"), page);
        });
        if index.is_there() {
            row(
                "search-index-r",
                // Translators: What makes finding files fast. The noun
                tr!("Index"),
                &index.state(),
                page,
                |page| {
                    button("search-rebuild", tr!("Rebuild Index"), "", page);
                },
            );
        }
    });
}

/// “Screenshots”: `byo-capture`. What one chooses each time, such as the timer, is in its own bar.
pub fn draw_capture(settings: &Settings, page: &mut Page) {
    card("capture", tr!("Screenshots and recordings"), page, |page| {
        let place = settings.get("capture-save-to");
        let note = match place {
            "clipboard" => tr!("Recordings are saved to the desktop"),
            _ => "",
        };
        row("capture-save-r", tr!("Save to"), note, page, |page| {
            let places = &options(&[
                ("desktop", tr!("Desktop")),
                ("documents", tr!("Documents")),
                ("pictures", tr!("Pictures")),
                ("clipboard", tr!("Clipboard")),
            ]);
            let folder = || place.rsplit('/').next().unwrap_or(place).to_owned();
            let places = with_own(places, place, folder);
            select("opt-capture-save-to", &places, place, page);
        });
        let switches = [
            ("pointer", tr!("Show pointer"), ""),
            (
                "thumbnail",
                tr!("Show floating thumbnail"),
                tr!(
                    "Appears in the corner for a few seconds. Press it to open it, or drag it somewhere."
                ),
            ),
            ("shadow", tr!("Include window shadows"), ""),
        ];
        // Windows fill the screen of a phone, and there is no pointer.
        let is_here = |key: &str| key == "thumbnail" || devices::on_desktop();
        for (key, label, note) in switches.into_iter().filter(|s| is_here(s.0)) {
            let name = format!("capture-{key}");
            row(&format!("{name}-r"), label, note, page, |page| {
                switch(&format!("opt-{name}"), settings.is(&name), page);
            });
        }
    });
    // Translators: A heading above settings for videos of the screen
    card("videos", tr!("Recordings"), page, |page| {
        row(
            "capture-sound-r",
            tr!("Record computer audio"),
            "",
            page,
            |page| {
                let is_on = settings.is("capture-computer-sound");
                switch("opt-capture-computer-sound", is_on, page);
            },
        );
        row("capture-rate-r", tr!("Frame rate"), "", page, |page| {
            let rate = settings.get("capture-pictures-per-second");
            let rates = with_own(
                &options(&[
                    ("15", tr!("15 fps")),
                    ("30", tr!("30 fps")),
                    ("60", tr!("60 fps")),
                ]),
                rate,
                || {
                    // Translators: Frames per second
                    tr!("{rate} fps", rate)
                },
            );
            select("opt-capture-pictures-per-second", &rates, rate, page);
        });
    });
}

/// For how long nobody does anything, in minutes
fn minutes(value: &str) -> String {
    let options = &options(&[
        ("1", tr!("After 1 minute")),
        ("5", tr!("After 5 minutes")),
        ("10", tr!("After 10 minutes")),
        ("30", tr!("After 30 minutes")),
        ("60", tr!("After 1 hour")),
        ("0", tr!("Never")),
    ]);
    with_own(options, value, || {
        let minutes = value.parse().unwrap_or(0);
        trn!("After {count} minute", "After {count} minutes", minutes)
    })
}

/// “Lock Screen”: `byo-lock` and `byo-passwords`
pub fn draw_lock(settings: &Settings, page: &mut Page) {
    // Translators: What is shown while the screen is locked. A noun
    card("locking", tr!("Lock screen"), page, |page| {
        let note = tr!("When the computer isn’t in use");
        row(
            "lock-after-r",
            tr!("Lock automatically"),
            note,
            page,
            |page| {
                let after = settings.get("lock-after");
                select("opt-lock-after", &minutes(after), after, page);
            },
        );
        row("lock-sleep-r", tr!("Lock before sleep"), "", page, |page| {
            switch("opt-lock-sleep", settings.is("lock-sleep"), page);
        });
    });
    card("passwords", tr!("Passwords"), page, |page| {
        let note = tr!("When the vault isn’t in use");
        row(
            "passwords-r",
            tr!("Lock automatically"),
            note,
            page,
            |page| {
                let after = settings.get("passwords-lock-after");
                select("opt-passwords-lock-after", &minutes(after), after, page);
            },
        );
    });
}

/// “Notifications”: `byo-panel` shows them, and the orchestrator knows who may have some.
pub fn draw_notifications(
    settings: &Settings,
    privacy: &Privacy,
    programs: &Programs,
    page: &mut Page,
) {
    card("quiet", "", page, |page| {
        let note = tr!("Only urgent notifications pop up. All others go to the list.");
        row("quiet-r", tr!("Do Not Disturb"), note, page, |page| {
            let is_on = settings.is("panel-do-not-disturb");
            switch("opt-panel-do-not-disturb", is_on, page);
        });
    });
    programs.draw_badges(settings, page);
    privacy.draw_one("notifications", true, page);
}

/// “Clipboard”: `byo-clipboard`. The app has the rest.
pub fn draw_clipboard(settings: &Settings, page: &mut Page) {
    let toggle = |key: &str, label: &str, note: &str, page: &mut Page| {
        let name = format!("clipboard-{key}");
        row(&format!("{name}-r"), label, note, page, |page| {
            switch(&format!("opt-{name}"), settings.is(&name), page);
        });
    };
    let has_history = settings.is("clipboard-history");
    card("outside", "", page, |page| {
        let label = tr!("Share with host system");
        let note = tr!(
            "If BYO/OS runs in a window, you can copy and paste between it and the system around it"
        );
        toggle("share-with-host", label, note, page);
    });
    card("history", tr!("History"), page, |page| {
        let note = tr!("Turning this off deletes the history, including pinned items");
        toggle("history", tr!("Keep clipboard history"), note, page);
        if !has_history {
            return;
        }
        let note = tr!("When off, the item that you choose is only copied");
        toggle("paste", tr!("Paste chosen item immediately"), note, page);
        row("clipboard-app-r", tr!("More options"), "", page, |page| {
            button("launch-clipboard", tr!("Settings…"), "default", page);
        });
    });
    if !has_history {
        return;
    }
    card("kept", tr!("Items"), page, |page| {
        let note = tr!("Pinned items aren’t counted");
        row(
            "clipboard-count-r",
            tr!("Maximum number"),
            note,
            page,
            |page| {
                let count = settings.get("clipboard-count");
                let counts = with_own("50=50\n200=200\n1000=1000", count, || count.to_owned());
                select("opt-clipboard-count", &counts, count, page);
            },
        );
        // Translators: For how long copied things are kept. A time follows, such as “7 days”
        row("clipboard-days-r", tr!("Keep for"), "", page, |page| {
            let days = settings.get("clipboard-days");
            let options = &options(&[
                ("1", tr!("1 day")),
                ("7", tr!("7 days")),
                ("30", tr!("30 days")),
                ("365", tr!("1 year")),
                // Translators: How long something is kept
                ("0", tr!("Forever")),
            ]);
            let options = with_own(options, days, || {
                let days = days.parse().unwrap_or(0);
                trn!("{count} day", "{count} days", days)
            });
            select("opt-clipboard-days", &options, days, page);
        });
        toggle("pictures", tr!("Include images"), "", page);
        let note =
            tr!("The files aren’t encrypted. When off, the history is deleted when you log out.");
        toggle("save", tr!("Save history to disk"), note, page);
    });
}
