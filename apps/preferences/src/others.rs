//! Pages with a few settings of one or two programs each

use byo_kit::page::Page;

use crate::devices;
use crate::finding::Index;
use crate::parts::{button, card, row, select, switch, with_own};
use crate::privacy::Privacy;
use crate::settings::Settings;

/// “Files and Search”: `byo-files` and `byo-search`
pub fn draw_files(settings: &Settings, index: &Index, page: &mut Page) {
    card("archives", "Archives", page, |page| {
        row("archives-r", "Opening archives", "", page, |page| {
            let options = "extract=Extract\nbrowse=Show contents";
            let value = settings.get("files-open-archives");
            select("opt-files-open-archives", options, value, page);
        });
    });
    card("finding", "Search", page, |page| {
        let note = "When off, only file names are searched";
        row("content-r", "Search file contents", note, page, |page| {
            switch("opt-search-content", settings.is("search-content"), page);
        });
        let note = "Only while they’re online";
        row(
            "search-devices-r",
            "Search your other devices",
            note,
            page,
            |page| {
                switch("opt-search-devices", settings.is("search-devices"), page);
            },
        );
        row("search-pause-r", "Pause indexing", "", page, |page| {
            switch("opt-search-pause", settings.is("search-pause"), page);
        });
        if index.is_there() {
            row("search-index-r", "Index", &index.state(), page, |page| {
                button("search-rebuild", "Rebuild Index", "", page);
            });
        }
    });
}

/// “Screenshots”: `byo-capture`. What one chooses each time, such as the timer, is in its own bar.
pub fn draw_capture(settings: &Settings, page: &mut Page) {
    card("capture", "Screenshots and recordings", page, |page| {
        let place = settings.get("capture-save-to");
        let note = match place {
            "clipboard" => "Recordings are saved to the desktop",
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
            ("pointer", "Show pointer", ""),
            (
                "thumbnail",
                "Show floating thumbnail",
                "Appears in the corner for a few seconds. Press it to open it, or drag it somewhere.",
            ),
            ("shadow", "Include window shadows", ""),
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
    card("videos", "Recordings", page, |page| {
        row(
            "capture-sound-r",
            "Record computer audio",
            "",
            page,
            |page| {
                let is_on = settings.is("capture-computer-sound");
                switch("opt-capture-computer-sound", is_on, page);
            },
        );
        row("capture-rate-r", "Frame rate", "", page, |page| {
            let rate = settings.get("capture-pictures-per-second");
            let rates = with_own("15=15 fps\n30=30 fps\n60=60 fps", rate, || {
                format!("{rate} fps")
            });
            select("opt-capture-pictures-per-second", &rates, rate, page);
        });
    });
}

/// For how long nobody does anything, in minutes
fn minutes(value: &str) -> String {
    let options = "1=After 1 minute\n5=After 5 minutes\n10=After 10 minutes\n\
                   30=After 30 minutes\n60=After 1 hour\n0=Never";
    with_own(options, value, || format!("After {value} minutes"))
}

/// “Lock Screen”: `byo-lock` and `byo-passwords`
pub fn draw_lock(settings: &Settings, page: &mut Page) {
    card("locking", "Lock screen", page, |page| {
        let note = "When the computer isn’t in use";
        row("lock-after-r", "Lock automatically", note, page, |page| {
            let after = settings.get("lock-after");
            select("opt-lock-after", &minutes(after), after, page);
        });
        row("lock-sleep-r", "Lock before sleep", "", page, |page| {
            switch("opt-lock-sleep", settings.is("lock-sleep"), page);
        });
    });
    card("passwords", "Passwords", page, |page| {
        let note = "When the vault isn’t in use";
        row("passwords-r", "Lock automatically", note, page, |page| {
            let after = settings.get("passwords-lock-after");
            select("opt-passwords-lock-after", &minutes(after), after, page);
        });
    });
}

/// “Notifications”: `byo-panel` shows them, and the orchestrator knows who may have some.
pub fn draw_notifications(settings: &Settings, privacy: &Privacy, page: &mut Page) {
    card("quiet", "", page, |page| {
        let note = "Only urgent notifications pop up. All others go to the list.";
        row("quiet-r", "Do Not Disturb", note, page, |page| {
            let is_on = settings.is("panel-do-not-disturb");
            switch("opt-panel-do-not-disturb", is_on, page);
        });
    });
    privacy.draw_one("notifications", true, page);
}

/// “Other Devices”: `byo-together`. What a single device may do is in the app Devices.
pub fn draw_together(settings: &Settings, page: &mut Page) {
    let toggle = |key: &str, label: &str, note: &str, page: &mut Page| {
        let name = format!("together-{key}");
        row(&format!("{name}-r"), label, note, page, |page| {
            switch(&format!("opt-{name}"), settings.is(&name), page);
        });
    };
    card("together", "", page, |page| {
        let note = "Paste what was copied on another device within the last two minutes";
        toggle("clipboard", "Shared Clipboard", note, page);
        let note = "Each device has to be allowed in Devices, too";
        toggle(
            "notifications",
            "Show notifications on my other devices",
            note,
            page,
        );
        toggle("players", "Media controls", "", page);
        let note = "What you’re doing on another device is at the end of the dock";
        toggle("continue", "Continue on Other Devices", note, page);
        let note = "Sizes, displays and folders stay different";
        toggle("settings", "Settings and themes", note, page);
        toggle("printers", "Printers", "", page);
    });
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
        let label = "Share with host system";
        let note = "If BYO/OS runs in a window, you can copy and paste between it and the system around it";
        toggle("share-with-host", label, note, page);
    });
    card("history", "History", page, |page| {
        let note = "Turning this off deletes the history, including pinned items";
        toggle("history", "Keep clipboard history", note, page);
        if !has_history {
            return;
        }
        let note = "When off, the item that you choose is only copied";
        toggle("paste", "Paste chosen item immediately", note, page);
        row("clipboard-app-r", "More options", "", page, |page| {
            button("launch-clipboard", "Settings…", "default", page);
        });
    });
    if !has_history {
        return;
    }
    card("kept", "Items", page, |page| {
        let note = "Pinned items aren’t counted";
        row("clipboard-count-r", "Maximum number", note, page, |page| {
            let count = settings.get("clipboard-count");
            let counts = with_own("50=50\n200=200\n1000=1000", count, || count.to_owned());
            select("opt-clipboard-count", &counts, count, page);
        });
        row("clipboard-days-r", "Keep for", "", page, |page| {
            let days = settings.get("clipboard-days");
            let options = "1=1 day\n7=7 days\n30=30 days\n365=1 year\n0=Forever";
            let options = with_own(options, days, || format!("{days} days"));
            select("opt-clipboard-days", &options, days, page);
        });
        toggle("pictures", "Include images", "", page);
        let note = "The files aren’t encrypted. When off, the history is deleted when you log out.";
        toggle("save", "Save history to disk", note, page);
    });
}
