use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::{form, formats, live};
use byo_kit::{tr, tr_now};

use super::look::{self, Look};
use super::{APP, App, Step, Target, devices};
use crate::places::LANGUAGES;
use crate::plan::{Files, Place};

const ROWS: &str = "w-full flex-1 min-h-0";

pub fn window(look: &Look, page: &mut Page) {
    page.put("app", "main", &[val("app-id", APP)]);
    let title = tr!("Install {system}", system = live::system_name());
    let window = [
        val("title", title),
        val("app-id", APP),
        val("width", "860"),
        val("height", "600"),
        val("resizable", "false"),
    ];
    let class = "@container w-full h-full flex-row skin-window-content skin-dialog rounded-b-concentric overflow-clip";
    page.put_with("app-window", "w", &window, |page| {
        // Enter means the default button, wherever the focus is.
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
            flag("autofocus"),
        ];
        page.put_with("view", "body", &body, |page| {
            look.side(page);
            page.view(
                "page",
                "flex-1 min-w-0 h-full flex-col gap-3 p-dialog pb-safe-or-5",
                |_| (),
            );
        });
    });
}

fn title(step: Step) -> String {
    let system = live::system_name();
    match step {
        Step::Welcome => tr!("Welcome to {system}", system),
        Step::Keyboard => tr!("Keyboard").to_owned(),
        Step::Zone => tr!("Time Zone").to_owned(),
        Step::Disk => tr!("Disk").to_owned(),
        Step::Account => tr!("Your Account").to_owned(),
        Step::Devices => tr!("Your Devices").to_owned(),
        Step::Summary => tr!("Ready to Install").to_owned(),
        Step::Work => tr!("Installing {system}", system),
        Step::Done => tr!("{system} Is Installed", system),
        Step::Failed => tr!("{system} Couldn’t Be Installed", system),
    }
}

fn actions(app: &App) -> Actions {
    let actions = Actions::new();
    let step = app.step;
    match step {
        Step::Welcome => actions
            .cancel("leave", &tr!("Try {system}", system = live::system_name()))
            .confirm("next", tr!("Install…"))
            .with(flag("default")),
        Step::Work => actions,
        Step::Done => actions
            .cancel("leave", tr!("Keep Trying"))
            .confirm("restart", tr!("Restart Now"))
            .with(flag("default")),
        Step::Failed if app.targets.is_empty() => actions.confirm("leave", tr!("Close")),
        Step::Failed => actions
            .cancel("leave", tr!("Close"))
            .confirm("again", tr!("Try Again")),
        _ => {
            let has_account = devices::account(&app.pages).is_some();
            let label = match step {
                Step::Summary => tr!("Install…"),
                // Nobody has to have one, and it can also be set up later.
                Step::Devices if !has_account => tr!("Skip"),
                _ => tr!("Continue"),
            };
            actions
                .when(step == Step::Disk, |a| {
                    a.extra("look", tr!("Refresh"))
                        .extra("utility", tr!("Open Disk Utility"))
                })
                .note("problem", app.problem().unwrap_or_default())
                .cancel("back", tr!("Back"))
                .confirm("next", label)
                .with(flag("default"))
                .disabled_if(app.problem().is_some())
        }
    }
}

/// The page as a whole. The one before is replaced.
pub fn page(app: &mut App, page: &mut Page) {
    app.actions = actions(app);
    let title = title(app.step);
    let mut dialog = Dialog::new("dialog", &title, app.actions.clone()).question();
    if matches!(
        app.step,
        Step::Keyboard | Step::Zone | Step::Devices | Step::Work
    ) {
        dialog = dialog.fills();
    }
    page.remove("dialog", "dialog");
    let (names, at) = app.steps();
    page.patch_with("view", "page", |page| {
        dialog.draw(page, |page| {
            if app.step.is_asked() {
                look::place(&names, at, page);
            }
            content(app, page);
        });
    });
}

fn content(app: &mut App, page: &mut Page) {
    match app.step {
        Step::Welcome => welcome(app, page),
        Step::Keyboard | Step::Zone => list(app, page),
        Step::Disk => disk(app, page),
        Step::Account => account(app, page),
        Step::Devices => {
            app.devices = Parts::default();
            page.view("devices", "w-full flex-1 min-h-0 flex-col gap-2", |_| ());
        }
        Step::Summary => summary(app, page),
        Step::Work => {
            app.look.stage(page);
            // Nobody touches anything meanwhile, but a screen saver would only take time from it.
            let props = [
                val("class", "w-full shrink-0 flex-col gap-2"),
                flag("keep-awake"),
            ];
            page.put_with("view", "middle", &props, |page| {
                page.put("progress-bar", "progress", &[val("class", "w-full")]);
                let text = tr!("Keep the computer on and connected to power. You can use other apps in the meantime.");
                page.text("about", text, "text-xs text-fg-muted");
            });
        }
        Step::Done => {
            look::mark(
                "sf:checkmark.circle.fill fd:emblem-ok",
                "text-success",
                page,
            );
            let text = [
                tr!(
                    "Restart the computer to use it. Remove the disc or USB drive when the screen turns dark."
                ),
                tr!(
                    "You can also continue to try the system. Changes that you make are lost when you restart."
                ),
            ];
            paragraphs(
                &text.join("\n\n"),
                "text-sm text-fg text-center w-full",
                page,
            );
        }
        Step::Failed => {
            look::mark(
                "sf:exclamationmark.triangle.fill fd:dialog-warning",
                "text-warning",
                page,
            );
            paragraphs(&app.error, "text-sm text-danger break-words w-full", page);
        }
    }
}

/// A text for each line, as one has none of its own
fn paragraphs(text: &str, class: &str, page: &mut Page) {
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    for (i, line) in lines.enumerate() {
        page.text(&format!("about-{i}"), line, class);
    }
}

fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    form::select_as_wide(id, options, value, "w-64", page);
}

fn welcome(app: &App, page: &mut Page) {
    if let Some(base) = live::system_base() {
        page.text("base", &base, "text-sm text-fg-muted w-full");
    }
    look::hints(page);
    form::card("language-card", "", page, |page| {
        let note =
            tr!("The language of the system and its apps, and how dates and numbers are written");
        form::row(
            "language-row",
            tr!("Language and region"),
            note,
            page,
            |page| {
                let options: Vec<String> = LANGUAGES
                    .iter()
                    .map(|l| format!("{}={}", l.id, l.name))
                    .collect();
                select("language", &options.join("\n"), &app.choices.language, page);
            },
        );
    });
}

fn list(app: &App, page: &mut Page) {
    let (hint, place) = match app.step {
        Step::Keyboard => (
            tr!("Choose the layout that matches what is printed on your keyboard."),
            tr!("Search Layouts"),
        ),
        _ => (
            tr!("Choose a city in your time zone."),
            tr!("Search Cities"),
        ),
    };
    page.text("about", hint, "text-sm text-fg-muted");
    let find = [
        val("placeholder", place),
        val("purpose", "search"),
        val("class", "w-full shrink-0"),
        val("events", "input"),
    ];
    page.put("text-field", "find", &find);
    let mut props = vec![
        val("count", app.search.found.len().to_string()),
        val("item-height", "28"),
        val("class", format!("{ROWS} skin-document")),
    ];
    props.extend(app.selected().map(|at| val("selected", at.to_string())));
    page.put("list-view", "list", &props);
    if app.step == Step::Keyboard {
        let test = [
            val("placeholder", tr!("Type here to try the current layout")),
            val("class", "w-full shrink-0"),
            val("spelling", "off"),
        ];
        page.put("text-field", "try", &test);
    }
}

pub fn item(at: usize, name: &str, class: &str) -> Part {
    let (name, class) = (name.to_owned(), format!("text-sm truncate {class}"));
    Part::new("list-item", format!("item-{at}"), move |id, page| {
        let props = [
            val("index", at.to_string()),
            val("class", "flex-row items-center px-2"),
        ];
        page.put_with("list-item", id, &props, |page| {
            page.text(&format!("{id}-name"), &name, &class);
        });
    })
}

/// A disk and what is done with it, as a choice or only as a name
pub fn name_of(target: &Target, is_choice: bool) -> String {
    let disk = &target.disk;
    let name = format!("{} ({})", disk.name(), formats::bytes(disk.size));
    match (&target.place, is_choice) {
        (Place::Whole, true) => tr!("Erase {name}", name),
        (Place::Whole, false) => tr!("{name}, erased", name),
        (Place::Free(gap), _) => tr!(
            "{size} of free space on {name}",
            size = formats::bytes(gap.size),
            name
        ),
    }
}

/// What is on the disk now, so that people recognize it
pub(super) fn what_is_there(target: &Target) -> String {
    let parts = &target.disk.parts;
    let name = |p: &crate::disks::Part| {
        let name = match (p.label.as_str(), p.format.as_str()) {
            // Translators: Stands in for the name of a partition of a disk
            ("", "") => tr!("Unknown"),
            ("", format) => format,
            (label, _) => label,
        };
        format!("{name} ({})", formats::bytes(p.size))
    };
    let names: Vec<String> = parts.iter().map(name).collect();
    let path = &target.disk.path;
    match (&target.place, names.is_empty()) {
        (_, true) => tr!("{path} has no partitions.", path),
        (Place::Whole, _) => tr!(
            "This deletes everything on {path}: {names}.",
            path,
            names = formats::list(&names)
        ),
        (Place::Free(_), _) => tr!(
            "What is on {path} stays there: {names}.",
            path,
            names = formats::list(&names)
        ),
    }
}

fn disk(app: &App, page: &mut Page) {
    if app.targets.is_empty() {
        let text = match app.problem.as_str() {
            "" => {
                tr!(
                    "There is no disk that can be used. One with at least 26 GB is needed, and nothing on it may be in use. Connect another disk, and choose Refresh."
                )
            }
            why => why,
        };
        page.text("about", text, "text-sm text-fg w-full");
        return;
    }
    form::card(
        "target-card",
        &tr!("Where to install {system}", system = live::system_name()),
        page,
        |page| {
            form::plain_row("target-row", page, |page| {
                let options = app.targets.iter().enumerate();
                let options: Vec<String> = options
                    .map(|(i, t)| format!("{i}={}", name_of(t, true).replace('\n', " ")))
                    .collect();
                let props = [
                    val("options", options.join("\n")),
                    val("value", app.choices.target.to_string()),
                    val("events", "change"),
                    val("class", "w-full p-3"),
                ];
                page.put("radio-group", "target", &props);
            });
        },
    );
    page.text("there", "", "text-sm text-fg-muted w-full px-1 break-words");
    let note = tr!(
        "Nobody can read the files without the password, even if the disk is moved to another computer."
    );
    form::card("encryption-card", "", page, |page| {
        form::row("encrypt-row", tr!("Encrypt the disk"), note, page, |page| {
            form::switch("encrypt", app.choices.is_encrypted, page);
        });
        if app.choices.is_encrypted {
            let choices = &app.choices;
            let note = tr!(
                "You enter it each time the computer starts. If you forget it, your files can’t be recovered."
            );
            password(
                "encryption",
                tr!("Password"),
                note,
                &choices.encryption,
                page,
            );
            let again = &choices.encryption_again;
            password("encryption-again", tr!("Repeat password"), "", again, page);
        }
        let note = tr!(
            "btrfs detects damaged files and can have snapshots. ext4 is simpler and has been around longer."
        );
        form::row("files-row", tr!("File system"), note, page, |page| {
            let options = [Files::Btrfs, Files::Ext4].map(|f| format!("{0}={0}", f.name()));
            form::select_as_wide(
                "files",
                &options.join("\n"),
                app.choices.files.name(),
                "w-32",
                page,
            );
        });
    });
}

fn field(id: &str, label: &str, note: &str, value: &str, more: (&str, &str), page: &mut Page) {
    form::row(&format!("{id}-row"), label, note, page, |page| {
        let props = [
            val("value", value),
            val("class", "w-64"),
            val("events", "input"),
            val(more.0, more.1),
        ];
        page.put("text-field", id, &props);
    });
}

fn password(id: &str, label: &str, note: &str, value: &str, page: &mut Page) {
    field(id, label, note, value, ("purpose", "password"), page);
}

fn account(app: &App, page: &mut Page) {
    let choices = &app.choices;
    let plain = ("spelling", "off");
    form::card("who", "", page, |page| {
        field(
            "full-name",
            tr!("Full name"),
            "",
            &choices.full_name,
            plain,
            page,
        );
        let note = tr!("Also the name of your home folder");
        field(
            "user",
            tr!("Account name"),
            note,
            &choices.user,
            plain,
            page,
        );
        let note = tr!("How other devices see this computer");
        field(
            "computer",
            tr!("Computer name"),
            note,
            &choices.computer,
            plain,
            page,
        );
    });
    form::card("secret", "", page, |page| {
        password("password", tr!("Password"), "", &choices.password, page);
        password(
            "password-again",
            tr!("Repeat password"),
            "",
            &choices.password_again,
            page,
        );
        let note = tr!("Without asking for the password when the computer starts");
        form::row(
            "logs-in-row",
            tr!("Log in automatically"),
            note,
            page,
            |page| {
                form::switch("logs-in", choices.logs_in, page);
            },
        );
    });
}

fn summary(app: &App, page: &mut Page) {
    form::card("summary", "", page, |page| {
        for (i, (label, value)) in app.summary().into_iter().enumerate() {
            form::row(&format!("sum-{i}"), label, "", page, |page| {
                page.text(
                    &format!("sum-{i}-value"),
                    &value,
                    "text-sm text-fg-muted truncate max-w-sm",
                );
            });
        }
    });
    page.text(
        "about",
        tr!("Nothing has been changed on the disk yet."),
        "text-sm text-fg-muted px-1",
    );
}

/// What can be different while someone stays on a page
pub fn update(app: &mut App, page: &mut Page) {
    // Whether there is the service for devices is only known after a moment.
    let (names, at) = app.steps();
    app.look.show_steps(&names, at, page);
    let mut old = std::mem::take(&mut app.actions);
    actions(app).update(&mut old, "dialog", page);
    app.actions = old;
    match app.step {
        Step::Disk => {
            if let Some(target) = app.target() {
                let text = [val("content", what_is_there(target))];
                app.sent.patch("text", "there", &text, page);
            }
        }
        Step::Keyboard | Step::Zone => {
            let selected = app.selected().map(|at| at.to_string());
            let list = [
                val("count", app.search.found.len().to_string()),
                val("selected", selected.unwrap_or_default()),
            ];
            app.sent.patch("list-view", "list", &list, page);
            let items = app.items();
            app.search.items.update_in("list-view", "list", items, page);
        }
        Step::Devices => {
            let parts = devices::parts(&app.pages);
            app.devices.update("devices", parts, page);
        }
        Step::Work => {
            app.look.show_feature(page);
            let doing = match app.doing.as_str() {
                "" => tr!("Starting"),
                // The installer itself runs as another user. If it finds no translations there, these are in English.
                doing => tr_now!(doing),
            };
            let mut props = vec![val("max", "100"), val("label", doing)];
            props.extend(match app.percent {
                Some(percent) => [
                    val("value", percent.to_string()),
                    val("detail", formats::percent(f64::from(percent) / 100.0)),
                ],
                None => [Prop::remove("value"), Prop::remove("detail")],
            });
            app.sent.patch("progress-bar", "progress", &props, page);
        }
        _ => {}
    }
}
