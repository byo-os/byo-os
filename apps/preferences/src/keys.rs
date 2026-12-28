//! “Keyboard”: what keys do. That is in the `key-bindings` object of `byo-settings`.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::devices;
use crate::parts::{card, row, select, switch};

pub fn draw(keys: &[Prop], page: &mut Page) {
    // On a phone, that is only about one that is connected.
    let title = match devices::on_phone() {
        true => "Hardware keyboard",
        false => "",
    };
    card("typing", title, page, |page| {
        let style = get(keys, "style").unwrap_or("pc");
        let note = match style {
            "mac" => "⌘C to copy, ⌘Q to quit, ⌘Tab to switch apps",
            _ => "Ctrl+C to copy, Alt+F4 to quit, Alt+Tab to switch apps",
        };
        row("keys", "Keyboard shortcuts", note, page, |page| {
            select(
                "key-style",
                "mac=Cupertino style\npc=Redmond style",
                style,
                page,
            );
        });
        let is_on = has(keys, "keyboard-navigation");
        let note = match is_on {
            true => "Tab moves between all controls. Press ⌃F7 to turn this off.",
            false => "Tab moves only between text fields and lists. Press ⌃F7 to turn this on.",
        };
        row(
            "key-navigation-r",
            "Keyboard navigation",
            note,
            page,
            |page| {
                switch("key-navigation", is_on, page);
            },
        );
        let habit = get(keys, "text-editing").unwrap_or("standard");
        let note = match habit {
            "emacs" => "⌃K to kill, ⌃Y to yank, ⌃Space to set the mark",
            "vim" => "Single-line fields start in insert mode",
            _ => "",
        };
        row("text-editing-r", "Text editing", note, page, |page| {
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
        // Without a value, it would be up to the style.
        ("change", "key-navigation") => {
            let is_on = get(props, "checked").unwrap_or("false");
            Some(val("keyboard-navigation", is_on))
        }
        _ => None,
    }
}
