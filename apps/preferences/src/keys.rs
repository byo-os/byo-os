//! “Keyboard”: what keys do. That is in the `key-bindings` object of `byo-settings`.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::parts::{Rows, card, row, select};

pub fn draw(keys: &[Prop], page: &mut Page) {
    card("typing", "Keyboard", page, |page| {
        let mut rows = Rows::new("typing");
        rows.next(page);
        let style = get(keys, "style").unwrap_or("pc");
        let note = match style {
            "mac" => "⌘C copies, ⌘Q quits and ⌘Tab switches",
            _ => "Ctrl+C copies, Alt+F4 quits and Alt+Tab switches",
        };
        row("keys", "Shortcuts", note, page, |page| {
            select("key-style", "mac=As on a Mac\npc=As on a PC", style, page);
        });
        rows.next(page);
        let habit = get(keys, "text-editing").unwrap_or("standard");
        let note = match habit {
            "emacs" => "⌃K kills, ⌃Y yanks and ⌃Space sets the mark",
            "vim" => "Modes and motions, in fields with several lines",
            _ => "",
        };
        row("text-editing-r", "Editing text", note, page, |page| {
            let options = "standard=Standard\nemacs=Emacs\nvim=Vim";
            select("text-editing", options, habit, page);
        });
    });
}

/// What to change in the `key-bindings` object
pub fn event(kind: &str, id: &str, props: &[Prop]) -> Option<Prop> {
    let value = get(props, "value").unwrap_or_default();
    match (kind, id) {
        ("change", "key-style") => Some(val("style", value)),
        ("change", "text-editing") => Some(val("text-editing", value)),
        _ => None,
    }
}
