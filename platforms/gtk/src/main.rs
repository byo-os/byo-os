//! The host for GTK 4 and Adwaita: the compositor of an app that runs on a desktop such as GNOME. See `README.md`.

mod content;
mod dialogs;
mod draw;
mod element;
mod host;
mod inbox;
mod input;
mod menus;
mod pickers;
mod resources;
mod shot;
mod surroundings;
mod text;
mod widgets;
mod window;

use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(e) = adw::init() {
        eprintln!("byo-host-gtk: GTK can't start, maybe as there is no display: {e}");
        return ExitCode::FAILURE;
    }
    widgets::load_style();
    host::run();
    ExitCode::SUCCESS
}
