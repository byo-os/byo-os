//! Pages with a few settings of one or two programs each

use byo_kit::page::Page;

use crate::parts::{Rows, button, card, row, select, switch, with_own};
use crate::privacy::Privacy;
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

/// “Notifications”: `byo-panel` shows them, and the orchestrator knows who may have some.
pub fn draw_notifications(settings: &Settings, privacy: &Privacy, page: &mut Page) {
    card("quiet", "Interruptions", page, |page| {
        let note = "They are only in the list then, unless something is urgent";
        row("quiet-r", "Do not disturb", note, page, |page| {
            let is_on = settings.is("panel-do-not-disturb");
            switch("opt-panel-do-not-disturb", is_on, page);
        });
    });
    privacy.draw_one("notifications", page);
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
    card("history", "History", page, |page| {
        let mut rows = Rows::new("history");
        rows.next(page);
        let note = "Turning this off forgets everything";
        toggle("history", "Keep what is copied", note, page);
        if !has_history {
            return;
        }
        rows.next(page);
        let note = "Otherwise, it is only on the clipboard";
        toggle("paste", "Paste what is chosen at once", note, page);
        rows.next(page);
        toggle("menu-bar", "Show in the menu bar", "", page);
        rows.next(page);
        row(
            "clipboard-app-r",
            "More about the history",
            "",
            page,
            |page| {
                button("launch-clipboard", "Settings…", "default", page);
            },
        );
    });
    if !has_history {
        return;
    }
    card("kept", "What is kept", page, |page| {
        let mut rows = Rows::new("kept");
        rows.next(page);
        let note = "What is pinned doesn’t count";
        row("clipboard-count-r", "How many", note, page, |page| {
            let count = settings.get("clipboard-count");
            let counts = with_own("50=50\n200=200\n1000=1000", count, || count.to_owned());
            select("opt-clipboard-count", &counts, count, page);
        });
        rows.next(page);
        row("clipboard-days-r", "For how long", "", page, |page| {
            let days = settings.get("clipboard-days");
            let options = "1=1 day\n7=7 days\n30=30 days\n365=1 year\n0=Forever";
            let options = with_own(options, days, || format!("{days} days"));
            select("opt-clipboard-days", &options, days, page);
        });
        rows.next(page);
        toggle("pictures", "Pictures, too", "", page);
        rows.next(page);
        let note = "In files that aren’t encrypted. Otherwise, it is gone when you log out";
        toggle("save", "Keep it on the disk", note, page);
    });
}
