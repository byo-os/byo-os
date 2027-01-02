//! Most of the widgets that come with BYO/OS. Each group of them runs as a process of its own, so that it can only see what
//! it needs: `byo-widgets-standard weather` knows nothing about calendars.

mod apps;
mod calendar;
mod clock;
mod controls;
mod files;
mod hardware;
mod look;
mod people;
mod system;
mod weather;

use byo::pipes::Io;
use byo_kit::widgets;

pub fn run(io: Io, args: Vec<String>) -> i32 {
    let name = args.first().map(String::as_str).unwrap_or_default();
    match name {
        "clock" => widgets::run(io, name, clock::Clock),
        "calendar" => widgets::run(io, name, calendar::Calendar),
        "weather" => widgets::run(io, name, weather::Forecast::default()),
        "battery" => widgets::run(io, name, hardware::Batteries),
        "controls" => widgets::run(io, name, controls::Controls::default()),
        "system" => widgets::run(io, name, system::System::default()),
        "media" => widgets::run(io, name, apps::Media),
        "tasks" => widgets::run(io, name, apps::Tasks),
        "clipboard" => widgets::run(io, name, apps::Clipboard),
        "shortcuts" => widgets::run(io, name, apps::Shortcuts),
        "capture" => widgets::run(io, name, apps::Capture),
        "backup" => widgets::run(io, name, apps::Backup),
        "wallpaper" => widgets::run(io, name, apps::Wallpaper),
        "mail" => widgets::run(io, name, people::Mail),
        "messages" => widgets::run(io, name, people::Messages),
        "people" => widgets::run(io, name, people::Birthdays),
        "files" => widgets::run(io, name, files::Files::default()),
        _ => {
            eprintln!("usage: byo-widgets-standard <group>");
            2
        }
    }
}

#[cfg(test)]
mod tests;
