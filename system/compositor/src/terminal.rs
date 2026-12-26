//! What makes a `tty` a terminal, for programs that have one of their own on the other side.
//!
//! With `interactive`, the tty tells its owner what programs in it ask for: answers to give them,
//! the title, and how they want keys and the mouse. The owner moves the selection and scrolls.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{ClipboardType, TermMode};
use alacritty_terminal::vte::ansi::Rgb;
use base64::Engine;
use bevy::prelude::*;
use byo::protocol::{EventKind, Prop};

use crate::components::ByoTty;
use crate::events::engine::{EngineHandle, EngineInput};
use crate::id_map::IdMap;
use crate::props::tty::TtyProps;
use crate::tty::{CellSize, TtyState, palette_color};

pub struct TerminalPlugin;

impl Plugin for TerminalPlugin {
    fn build(&self, app: &mut App) {
        // What was written before comes first.
        let after = (
            crate::commands::process_commands,
            crate::io::process_deferred_tty,
        );
        app.add_message::<TtyMessage>()
            .add_message::<SelectionRequest>()
            .add_message::<WriteRequest>()
            .add_systems(PreUpdate, handle_messages.after(after.0).after(after.1));
    }
}

/// Keeps what the emulator has to say until someone asks.
#[derive(Debug, Clone, Default)]
pub struct Listener(Arc<Mutex<Vec<Event>>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if !matches!(event, Event::MouseCursorDirty | Event::Wakeup) {
            self.0.lock().unwrap().push(event);
        }
    }
}

impl Listener {
    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// What programs say with `ESC ] 9 ; 4 ; state ; percent ST`, as cargo and systemd do: the state,
/// and how far it is
pub type Progress = (&'static str, Option<u8>);

/// The emulator doesn't know that sequence, so this looks for it.
#[derive(Debug, Default)]
pub struct ProgressReader {
    /// The beginning of one that isn't complete yet
    seen: Vec<u8>,
    pub new: Option<Progress>,
}

impl ProgressReader {
    const START: &'static [u8] = b"\x1b]9;4;";
    const MOST: usize = 24;

    pub fn read(&mut self, data: &[u8]) {
        // Nearly everything has none.
        if self.seen.is_empty() && !data.contains(&0x1b) {
            return;
        }
        for &byte in data {
            let at = self.seen.len();
            if at < Self::START.len() {
                if byte != Self::START[at] {
                    self.seen.clear();
                }
                if byte == Self::START[self.seen.len()] {
                    self.seen.push(byte);
                }
            } else if matches!(byte, 0x07 | 0x1b) {
                let text = String::from_utf8_lossy(&self.seen[Self::START.len()..]).into_owned();
                self.new = parse_progress(&text).or(self.new);
                self.seen.clear();
                if byte == 0x1b {
                    self.seen.push(byte);
                }
            } else if at < Self::MOST {
                self.seen.push(byte);
            } else {
                self.seen.clear();
            }
        }
    }
}

fn parse_progress(text: &str) -> Option<Progress> {
    let (state, percent) = text.split_once(';').unwrap_or((text, ""));
    let percent = percent.parse().ok().map(|p: u32| p.min(100) as u8);
    Some(match state {
        "0" => ("none", None),
        "1" => ("running", Some(percent.unwrap_or(0))),
        "2" => ("failed", percent),
        "3" => ("running", None),
        "4" => ("paused", percent),
        _ => return None,
    })
}

/// What the owner was told last
#[derive(Debug, Default, PartialEq)]
pub struct Told {
    mode: Option<TermMode>,
    grid: Option<(usize, usize, Vec2)>,
}

/// Which of the modes say how to write keys and the mouse, and what they are called
const MODES: [(TermMode, &str); 8] = [
    (TermMode::APP_CURSOR, "app-cursor"),
    (TermMode::APP_KEYPAD, "app-keypad"),
    (TermMode::BRACKETED_PASTE, "bracketed-paste"),
    (TermMode::SGR_MOUSE, "sgr-mouse"),
    (TermMode::FOCUS_IN_OUT, "focus-events"),
    (TermMode::ALT_SCREEN, "alternate-screen"),
    (TermMode::ALTERNATE_SCROLL, "alternate-scroll"),
    (TermMode::DISAMBIGUATE_ESC_CODES, "disambiguate"),
];

fn mode_props(mode: TermMode) -> Vec<Prop> {
    let flags = MODES.iter().filter(|(m, _)| mode.contains(*m));
    let mut props: Vec<Prop> = flags.map(|(_, name)| Prop::flag(*name)).collect();
    let mouse = [
        (TermMode::MOUSE_MOTION, "motion"),
        (TermMode::MOUSE_DRAG, "drag"),
        (TermMode::MOUSE_REPORT_CLICK, "click"),
    ];
    let mouse = mouse.iter().find(|(m, _)| mode.contains(*m));
    props.extend(mouse.map(|(_, name)| Prop::val("mouse", *name)));
    props
}

/// Tell the owners of terminals what is new.
pub fn tell_owners(
    mut ttys: Query<(Entity, &TtyProps, &CellSize, &mut TtyState), With<ByoTty>>,
    id_map: Res<IdMap>,
    engine: Option<Res<EngineHandle>>,
) {
    for (entity, props, cell, mut state) in &mut ttys {
        // Nobody else may ever hear of it, but it shouldn't pile up.
        let state = state.bypass_change_detection();
        let events = state.term_events();
        let (Some(engine), Some(id)) = (&engine, id_map.get_id(entity)) else {
            continue;
        };
        if !props.interactive {
            continue;
        }
        let tell = |kind: &str, props: Vec<Prop>| {
            let (kind, id) = (EventKind::from_wire(kind), id.to_owned());
            engine.send(EngineInput::Direct { kind, id, props });
        };
        let (cols, rows) = state.grid_size();
        let grid = Some((cols, rows, cell.0));
        if state.told.grid != grid && state.is_laid_out {
            state.told.grid = grid;
            let of = |name: &'static str, value: f32| Prop::val(name, value.to_string());
            tell(
                "grid",
                vec![
                    Prop::val("cols", cols.to_string()),
                    Prop::val("rows", rows.to_string()),
                    of("cell-width", cell.0.x),
                    of("cell-height", cell.0.y),
                ],
            );
        }
        // Several answers are one, so that nothing gets between them.
        let mut reply = String::new();
        for event in events {
            match event {
                Event::PtyWrite(text) => reply += &text,
                Event::ColorRequest(index, format) => {
                    let color = palette_color(index, state).to_srgba().to_u8_array();
                    reply += &format(Rgb {
                        r: color[0],
                        g: color[1],
                        b: color[2],
                    });
                }
                Event::TextAreaSizeRequest(format) => {
                    reply += &format(WindowSize {
                        num_lines: rows as u16,
                        num_cols: cols as u16,
                        cell_width: cell.0.x.round() as u16,
                        cell_height: cell.0.y.round() as u16,
                    });
                }
                Event::Title(title) => tell("title", vec![Prop::val("title", title)]),
                Event::ResetTitle => tell("title", Vec::new()),
                Event::Bell => tell("bell", Vec::new()),
                // Reading it would let any program see what was copied, so that isn't answered.
                Event::ClipboardStore(which, text) => {
                    let mut props = vec![Prop::val("text", text)];
                    props
                        .extend((which == ClipboardType::Selection).then(|| Prop::flag("primary")));
                    tell("copy", props);
                }
                _ => {}
            }
        }
        if !reply.is_empty() {
            let data = base64::engine::general_purpose::STANDARD.encode(reply);
            tell("reply", vec![Prop::val("data", data)]);
        }
        if let Some((name, percent)) = state.take_progress() {
            let mut props = vec![Prop::val("state", name)];
            props.extend(percent.map(|p| Prop::val("value", p.to_string())));
            tell("progress", props);
        }
        let mode = Some(*state.mode());
        if state.told.mode.map(mode_props) != mode.map(mode_props) {
            state.told.mode = mode;
            tell("mode", mode_props(*state.mode()));
        }
    }
}

/// `.select`, `.extend` and `.scroll` for a tty
#[derive(Message, Debug)]
pub struct TtyMessage {
    pub target: String,
    pub kind: String,
    pub props: Vec<Prop>,
}

/// `?selection`: the text that is selected
#[derive(Message, Debug)]
pub struct SelectionRequest {
    pub target: String,
    pub seq: u64,
}

/// `?write`: what a program has written to the terminal. It only gets to the emulator, never to
/// where commands of the protocol come from, as anyone can have written it.
#[derive(Message, Debug)]
pub struct WriteRequest {
    pub target: String,
    pub seq: u64,
    /// In base64
    pub data: String,
}

pub fn handle_messages(
    mut writes: MessageReader<WriteRequest>,
    mut messages: MessageReader<TtyMessage>,
    mut requests: MessageReader<SelectionRequest>,
    mut ttys: Query<&mut TtyState>,
    id_map: Res<IdMap>,
    emitter: Res<crate::io::StdoutEmitter>,
) {
    for request in writes.read() {
        let tty = id_map.get_entity(&request.target);
        let data = base64::engine::general_purpose::STANDARD.decode(&request.data);
        let error = match (tty.and_then(|e| ttys.get_mut(e).ok()), data) {
            (None, _) => Some("not-found"),
            (_, Err(_)) => Some("invalid"),
            (Some(mut state), Ok(data)) => {
                state.feed(&data);
                None
            }
        };
        // Whoever writes a lot waits for this, so that we can keep up.
        let error: Vec<Prop> = error.map(|e| Prop::val("error", e)).into_iter().collect();
        emitter.frame(|em| em.response("write", request.seq, &error));
    }
    for message in messages.read() {
        let tty = id_map.get_entity(&message.target);
        if let Some(mut state) = tty.and_then(|e| ttys.get_mut(e).ok()) {
            state.on_message(&message.kind, &message.props);
        }
    }
    for request in requests.read() {
        let tty = id_map.get_entity(&request.target);
        let state = tty.and_then(|e| ttys.get(e).ok());
        let text = state.and_then(TtyState::selected_text);
        let answer = match text {
            Some(text) => Prop::val("text", text),
            None => Prop::val("error", "empty"),
        };
        emitter.frame(|em| em.response("selection", request.seq, &[answer]));
    }
}

fn text<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if *key == name => Some(value.as_ref()),
        _ => None,
    })
}

impl TtyState {
    /// The cell at a place, in cells from the top left, and the half of it.
    fn point(&self, props: &[Prop]) -> (Point, Side) {
        let number = |name| text(props, name).and_then(|v| v.parse::<f32>().ok());
        let (cols, rows) = self.grid_size();
        let column = number("column").unwrap_or(0.0).clamp(0.0, cols as f32);
        let row = number("row").unwrap_or(0.0).clamp(0.0, rows as f32 - 1.0);
        let last = cols - 1;
        let side = match column as usize > last || column.fract() >= 0.5 {
            true => Side::Right,
            false => Side::Left,
        };
        let line = Line(row as i32 - self.term().grid().display_offset() as i32);
        (Point::new(line, Column((column as usize).min(last))), side)
    }

    fn on_message(&mut self, kind: &str, props: &[Prop]) {
        let (point, side) = self.point(props);
        match kind {
            "select" => {
                let kind = match text(props, "by") {
                    Some("word") => Some(SelectionType::Semantic),
                    Some("line") => Some(SelectionType::Lines),
                    Some("block") => Some(SelectionType::Block),
                    Some("none") => None,
                    _ => Some(SelectionType::Simple),
                };
                let mut selection = kind.map(|kind| Selection::new(kind, point, side));
                if text(props, "by") == Some("all") {
                    let term = self.term();
                    let first = Point::new(term.topmost_line(), Column(0));
                    let last = Point::new(term.bottommost_line(), term.last_column());
                    let mut all = Selection::new(SelectionType::Simple, first, Side::Left);
                    all.update(last, Side::Right);
                    selection = Some(all);
                }
                self.term_mut().selection = selection;
            }
            "extend" => {
                if let Some(selection) = &mut self.term_mut().selection {
                    selection.update(point, side);
                }
            }
            "scroll" => {
                let lines = text(props, "lines").and_then(|l| l.parse().ok());
                let scroll = match text(props, "to") {
                    Some("top") => Scroll::Top,
                    Some("bottom") => Scroll::Bottom,
                    _ => Scroll::Delta(lines.unwrap_or(0)),
                };
                let before = self.term().grid().display_offset();
                self.term_mut().scroll_display(scroll);
                if self.term().grid().display_offset() == before {
                    return;
                }
            }
            _ => return,
        }
        self.redraw();
    }

    fn selected_text(&self) -> Option<String> {
        let text = self.term().selection_to_string();
        text.filter(|t| !t.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_in_pieces() {
        let mut reader = ProgressReader::default();
        for part in ["a\x1b]9;", "4;1;4", "2", "\x07b"] {
            assert_eq!(reader.new, None);
            reader.read(part.as_bytes());
        }
        assert_eq!(reader.new.take(), Some(("running", Some(42))));
        reader.read(b"\x1b\x1b]9;4;0;\x1b\\");
        assert_eq!(reader.new.take(), Some(("none", None)));
        reader.read(b"\x1b]9;4;1;12345678901234567890\x07\x1b]9;1;x\x07");
        assert_eq!(reader.new, None);
    }
}
