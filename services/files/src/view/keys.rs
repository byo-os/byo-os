//! What keys do in a view.

use std::time::Instant;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has};

use super::{MODES, Mode, Row, TYPING, Told, View};
use crate::folder::Folders;
use crate::page::Page;

impl View {
    pub fn key(
        &mut self,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let key = get(props, "key").unwrap_or_default();
        if self.settings.is_editable
            && let Some(handled) = self.edit_key(key, props, seat, page, told)
        {
            return handled;
        }
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let alt = has(props, "mod-alt");
        // There is only one folder to be in.
        let goes = match key {
            "[" | "]" | "1" | "2" | "3" | "4" => ctrl,
            "ArrowUp" => alt || ctrl,
            "ArrowLeft" | "ArrowRight" => alt,
            _ => key == "Backspace",
        };
        if self.settings.is_desktop && goes {
            return false;
        }
        let changes = match key {
            "Enter" if ctrl && self.settings.has_tabs => {
                self.choose_item("tab", seat, folders, page, told);
                return true;
            }
            "[" if ctrl => self.change(seat, folders, page, Self::back),
            "]" if ctrl => self.change(seat, folders, page, Self::forward),
            // As on a Mac
            "ArrowDown" if ctrl => {
                self.choose_item("open", seat, folders, page, told);
                return true;
            }
            "ArrowUp" if alt || ctrl => self.change(seat, folders, page, Self::up),
            "Backspace" => self.change(seat, folders, page, Self::up),
            "ArrowLeft" if alt => self.change(seat, folders, page, Self::back),
            "ArrowRight" if alt => self.change(seat, folders, page, Self::forward),
            "ArrowLeft" | "ArrowRight" if !ctrl => {
                return self.sideways(key == "ArrowRight", seat, folders, page, told);
            }
            "f" if ctrl && self.settings.is_browser => self.start_search(seat, folders, page),
            "h" if ctrl => {
                self.choose_item("hidden", seat, folders, page, told);
                return true;
            }
            "i" if ctrl && self.settings.is_editable && !self.settings.is_desktop => {
                self.toggle_panel(page, told);
                return true;
            }
            "+" | "=" | "-" | "0" if ctrl && self.mode == Mode::Grid => {
                let by = match key {
                    "0" => 0,
                    "-" => -1,
                    _ => 1,
                };
                self.change(seat, folders, page, |v| v.resize(by))
            }
            "1" | "2" | "3" | "4" if ctrl => {
                let mode = MODES[key.parse::<usize>().unwrap_or(1) - 1].0;
                self.change(seat, folders, page, |v| v.set_mode(mode))
            }
            "Escape" if self.peek.is_some() => {
                self.close_peek(page);
                return true;
            }
            "Escape" if self.search().is_some() => self.change(seat, folders, page, Self::up),
            " " if self.is_typing() => return self.type_letter(" ", folders, page, told),
            " " if self.peek.is_some() || self.single().is_some() => {
                self.show_peek(self.peek.is_none(), folders, page);
                return true;
            }
            _ if ctrl || alt => return false,
            _ => {
                let text = get(props, "text").unwrap_or(key);
                let is_letter = text.chars().count() == 1 && !text.contains(char::is_control);
                return is_letter && self.type_letter(text, folders, page, told);
            }
        };
        told.extend(changes);
        true
    }

    pub(super) fn is_typing(&self) -> bool {
        self.typed.1.is_some_and(|t| t.elapsed() < TYPING)
    }

    /// Go to what begins with the letters that were typed.
    pub(super) fn type_letter(
        &mut self,
        letter: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        if !self.is_typing() {
            self.typed.0.clear();
        }
        self.typed.0 += &letter.to_lowercase();
        self.typed.1 = Some(Instant::now());
        let typed = self.typed.0.clone();
        let active = self.active.min(self.panes.len() - 1);
        let rows = &self.panes[active].rows;
        let found = rows
            .iter()
            .position(|r| r.entry.name.to_lowercase().starts_with(&typed));
        if let Some(row) = found {
            self.choose(active, row, folders, page, told);
        }
        true
    }

    /// Select a single row, and tell the list about it.
    pub(super) fn choose(
        &mut self,
        pane: usize,
        row: usize,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        let id = self.pane_id(&self.panes[pane]);
        self.active = pane;
        self.select(pane, vec![(row, row)], folders, page, told);
        if self.is_desk() {
            return self.go_to(row, page);
        }
        page.message("select", &id, &[val("selected", row.to_string())]);
    }

    /// Left and right go to other columns, and open and close folders in trees, and stacks.
    pub(super) fn sideways(
        &mut self,
        is_right: bool,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let active = self.active.min(self.panes.len() - 1);
        match (self.mode, is_right) {
            (Mode::Columns, true) if active + 1 < self.panes.len() => {
                let next = active + 1;
                if !self.panes[next].rows.is_empty() {
                    self.choose(next, 0, folders, page, told);
                }
                self.active = next;
                self.focus(seat, page);
            }
            (Mode::Columns, false) if active > 0 => {
                let from = &self.panes[active];
                let rows = &self.panes[active - 1].rows;
                let leads = |r: &Row| match &from.stack {
                    Some(stack) => r.entry.path == *stack,
                    None => self.leads_to(&r.entry).as_ref() == Some(&from.folder),
                };
                if let Some(row) = rows.iter().position(leads) {
                    self.choose(active - 1, row, folders, page, told);
                }
                self.active = active - 1;
                self.focus(seat, page);
            }
            (Mode::Tree | Mode::List, _) if self.mode == Mode::Tree || self.panes[0].has_stacks => {
                let rows = &self.panes[0].rows;
                let last = self.selected.last();
                let in_hand = self.in_hand();
                let is_it = |r: &Row| match in_hand {
                    Some(stack) => r.entry.path == stack,
                    None => last.is_some() && r.files().last().map(|f| &f.path) == last,
                };
                let Some(at) = rows.iter().position(is_it) else {
                    return false;
                };
                if self.toggle(0, at, Some(is_right), folders, page) {
                    return true;
                }
                let rows = &self.panes[0].rows;
                let depth = rows[at].depth;
                let to = match is_right {
                    true => Some(at + 1).filter(|i| rows.get(*i).is_some_and(|r| r.depth > depth)),
                    false => rows[..at].iter().rposition(|r| r.depth < depth),
                };
                if let Some(to) = to {
                    self.choose(0, to, folders, page, told);
                }
            }
            _ => return false,
        }
        true
    }
}
