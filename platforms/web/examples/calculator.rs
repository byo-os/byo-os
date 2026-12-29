use byo_calculator::{app::Embedded as App, format::Style};
mod common;

#[unsafe(no_mangle)]
pub extern "C" fn initialize() {
    common::initialize(|input| {
        let (locale, saved) = input.split_once('\n').unwrap_or_default();
        let (draft, saved) = saved.split_once('\n').unwrap_or_default();
        let mut app = App::new(saved.into(), Style::of_place(&locale.replace('-', "_")));
        app.restore_draft(draft);
        app
    });
}

fn main() {
    common::start();
}
