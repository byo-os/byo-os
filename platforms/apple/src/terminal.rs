//! One VT parser per protocol tty. Keep partial sequences across APC batches
//! and only project the visible rows when the native surface needs a frame.
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, TermMode, cell::Flags, color::Colors},
    vte::ansi::{Color, CursorShape, Processor, Rgb},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[path = "../../../system/compositor/src/terminal_progress.rs"]
mod progress;

#[derive(Default)]
pub struct Terminals(HashMap<String, Screen>);

#[derive(Default, Clone)]
struct Events(Arc<Mutex<Vec<Event>>>);
impl EventListener for Events {
    fn send_event(&self, e: Event) {
        if !matches!(e, Event::Wakeup | Event::MouseCursorDirty) {
            self.0.lock().unwrap().push(e);
        }
    }
}

struct Size(usize, usize);
impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.0
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn total_lines(&self) -> usize {
        self.1
    }
}

struct Screen {
    term: Term<Events>,
    events: Events,
    processor: Processor,
    progress: progress::ProgressReader,
    mode: Option<TermMode>,
    cell: (u16, u16),
    history: usize,
}

impl Default for Screen {
    fn default() -> Self {
        let events = Events::default();
        let config = Config::default();
        Self {
            history: config.scrolling_history,
            term: Term::new(config, &Size(80, 24), events.clone()),
            events,
            processor: Processor::new(),
            progress: Default::default(),
            mode: None,
            cell: (8, 16),
        }
    }
}

fn palette(colors: &Colors, index: usize) -> u32 {
    if index < alacritty_terminal::term::color::COUNT
        && let Some(rgb) = colors[index]
    {
        return u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]);
    }
    // Same base colors as the compositor, with the standard xterm cube.
    const ANSI: [u32; 16] = [
        0, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
    ];
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let v = index - 16;
            let c = |n: usize| [0, 95, 135, 175, 215, 255][n % 6];
            c(v / 36) << 16 | c(v / 6) << 8 | c(v)
        }
        232..=255 => (8 + (index as u32 - 232) * 10) * 0x010101,
        257 => 0,
        259..=266 => ANSI[index - 259],
        _ => ANSI[7],
    }
}

fn color(colors: &Colors, c: Color) -> u32 {
    match c {
        Color::Named(n) => palette(colors, n as usize),
        Color::Indexed(i) => palette(colors, i as usize),
        Color::Spec(rgb) => u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]),
    }
}

impl Terminals {
    pub fn perform(&mut self, id: &str, request: &Value) -> Value {
        let op = request["op"].as_str().unwrap_or("");
        if op == "remove" {
            self.0.remove(id);
            return json!({});
        }
        let screen = self.0.entry(id.to_owned()).or_default();
        let term = &mut screen.term;
        let text = |key: &str| request[key].as_str().unwrap_or("");
        let number = |key: &str| {
            text(key)
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .unwrap_or(0.)
        };
        match op {
            "write" => {
                let Ok(bytes) = STANDARD.decode(text("data")) else {
                    return json!({"error":"invalid-data"});
                };
                screen.progress.read(&bytes);
                screen.processor.advance(term, &bytes);
            }
            "grid" => {
                let cols = (number("cols") as usize).clamp(2, 512);
                let rows = (number("rows") as usize).clamp(1, 256);
                let history = (number("history") as usize)
                    .min(100_000)
                    .min(4_000_000 / cols);
                if history != screen.history {
                    term.set_options(Config {
                        scrolling_history: history,
                        ..Config::default()
                    });
                    screen.history = history;
                }
                screen.cell = (number("width") as u16, number("height") as u16);
                term.resize(Size(cols, rows));
            }
            "scroll" => term.scroll_display(match text("to") {
                "top" => Scroll::Top,
                "bottom" => Scroll::Bottom,
                _ => Scroll::Delta(number("lines").clamp(-100_000., 100_000.) as i32),
            }),
            "select" | "extend" => {
                let col = number("column").clamp(0., term.columns() as f64);
                let row = number("row").clamp(0., (term.screen_lines() - 1) as f64);
                let point = Point::new(
                    Line(row as i32 - term.grid().display_offset() as i32),
                    Column((col as usize).min(term.columns() - 1)),
                );
                let side = if col.fract() >= 0.5 || col as usize >= term.columns() {
                    Side::Right
                } else {
                    Side::Left
                };
                if op == "extend" {
                    if let Some(selection) = &mut term.selection {
                        selection.update(point, side);
                    }
                } else {
                    term.selection = match text("by") {
                        "none" => None,
                        "all" => {
                            let mut s = Selection::new(
                                SelectionType::Simple,
                                Point::new(term.topmost_line(), Column(0)),
                                Side::Left,
                            );
                            s.update(
                                Point::new(term.bottommost_line(), term.last_column()),
                                Side::Right,
                            );
                            Some(s)
                        }
                        by => Some(Selection::new(
                            match by {
                                "word" => SelectionType::Semantic,
                                "line" => SelectionType::Lines,
                                "block" => SelectionType::Block,
                                _ => SelectionType::Simple,
                            },
                            point,
                            side,
                        )),
                    };
                }
            }
            "selection" => return json!({"text":term.selection_to_string().unwrap_or_default()}),
            "frame" => return screen.frame(),
            _ => return json!({"error":"unknown-operation"}),
        }
        screen.notifications()
    }
}

impl Screen {
    fn notifications(&mut self) -> Value {
        let mut events = Vec::new();
        let mut reply = String::new();
        for event in std::mem::take(&mut *self.events.0.lock().unwrap()) {
            match event {
                Event::Title(title) => events.push(json!(["title",{"title":title}])),
                Event::ResetTitle => events.push(json!(["title", {}])),
                Event::Bell => events.push(json!(["bell", {}])),
                Event::PtyWrite(s) => reply += &s,
                Event::TextAreaSizeRequest(format) => {
                    reply += &format(WindowSize {
                        num_lines: self.term.screen_lines() as u16,
                        num_cols: self.term.columns() as u16,
                        cell_width: self.cell.0,
                        cell_height: self.cell.1,
                    })
                }
                Event::ColorRequest(index, format) => {
                    let [_, r, g, b] = palette(self.term.colors(), index).to_be_bytes();
                    reply += &format(Rgb { r, g, b });
                }
                // Never read or write the platform clipboard on an escape sequence.
                _ => {}
            }
        }
        if !reply.is_empty() {
            events.push(json!(["reply",{"data":STANDARD.encode(reply)}]));
        }
        if let Some((state, percent)) = self.progress.new.take() {
            let mut props = json!({"state":state});
            if let Some(value) = percent {
                props["value"] = json!(value.to_string());
            }
            events.push(json!(["progress", props]));
        }
        let mode = *self.term.mode();
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            let mut props = json!({});
            for (flag, name) in [
                (TermMode::APP_CURSOR, "app-cursor"),
                (TermMode::BRACKETED_PASTE, "bracketed-paste"),
                (TermMode::APP_KEYPAD, "app-keypad"),
                (TermMode::FOCUS_IN_OUT, "focus-events"),
                (TermMode::SGR_MOUSE, "sgr-mouse"),
                (TermMode::ALT_SCREEN, "alternate-screen"),
                (TermMode::ALTERNATE_SCROLL, "alternate-scroll"),
                (TermMode::DISAMBIGUATE_ESC_CODES, "disambiguate"),
            ] {
                if mode.contains(flag) {
                    props[name] = json!(true);
                }
            }
            for (flag, name) in [
                (TermMode::MOUSE_MOTION, "motion"),
                (TermMode::MOUSE_DRAG, "drag"),
                (TermMode::MOUSE_REPORT_CLICK, "click"),
            ] {
                if mode.contains(flag) {
                    props["mouse"] = json!(name);
                    break;
                }
            }
            events.push(json!(["mode", props]));
        }
        json!({"events":events})
    }

    fn frame(&self) -> Value {
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let colors = self.term.colors();
        let background = palette(colors, 257);
        let mut runs = Vec::new();
        let mut current = None;
        let mut text = String::new();
        let mut start = 0;
        let mut end = 0;
        for cell in content.display_iter {
            let f = cell.flags;
            if f.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let row = cell.point.line.0 + offset;
            let col = cell.point.column.0;
            let (mut fg, mut bg) = (color(colors, cell.fg), color(colors, cell.bg));
            if f.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let selected = content.selection.is_some_and(|s| s.contains(cell.point));
            let style = u8::from(f.contains(Flags::BOLD))
                | u8::from(f.contains(Flags::ITALIC)) << 1
                | u8::from(f.intersects(Flags::ALL_UNDERLINES)) << 2
                | u8::from(f.contains(Flags::STRIKEOUT)) << 3
                | u8::from(f.contains(Flags::DIM)) << 4
                | u8::from(selected) << 5;
            let ch = if f.contains(Flags::HIDDEN) || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            if ch == ' ' && style == 0 && bg == background && cell.zerowidth().is_none() {
                continue;
            }
            let key = (row, fg, bg, style);
            if current != Some(key) || end != col {
                if let Some((y, fore, back, flags)) = current {
                    runs.push(json!([start, y, end - start, fore, back, flags, text]));
                    text.clear();
                }
                current = Some(key);
                start = col;
            }
            end = col + if f.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            text.push(ch);
            if !f.contains(Flags::HIDDEN) {
                text.extend(cell.zerowidth().unwrap_or_default());
            }
        }
        if let Some((y, fore, back, flags)) = current {
            runs.push(json!([start, y, end - start, fore, back, flags, text]));
        }
        let shape = match cursor.shape {
            CursorShape::Hidden => 0,
            CursorShape::Block => 1,
            CursorShape::Beam => 2,
            CursorShape::Underline => 3,
            CursorShape::HollowBlock => 4,
        };
        json!({"runs":runs,"background":background,"cursor":[cursor.point.column.0 as i32,cursor.point.line.0+offset,shape]})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn write(t: &mut Terminals, bytes: &[u8]) -> Value {
        t.perform("a", &json!({"op":"write","data":STANDARD.encode(bytes)}))
    }
    fn frame(t: &mut Terminals) -> Value {
        t.perform("a", &json!({"op":"frame"}))
    }
    #[test]
    fn terminal_tasks() {
        let mut t = Terminals::default();
        write(&mut t, b"\x1b]9;4;1;");
        assert_eq!(
            write(&mut t, b"40\x07")["events"],
            json!([["progress",{"state":"running","value":"40"}]])
        );
        assert_eq!(
            write(&mut t, b"\x1b]9;4;0\x1b\\")["events"],
            json!([["progress",{"state":"none"}]])
        );
        assert_eq!(write(&mut t, b"normal")["events"], json!([]));
    }
    #[test]
    fn screen_and_stream() {
        let mut t = Terminals::default();
        write(&mut t, b"old\r\x1b[2K\x1b[3");
        write(&mut t, b"1mred\x1b[0m\xe7");
        write(&mut t, b"\x95\x8c");
        let view = frame(&mut t);
        assert_eq!(view["runs"][0][6], "red");
        assert_eq!(view["runs"][0][3], 0xcd3131);
        assert_eq!(view["runs"][1][6], "界");
        assert_eq!(view["cursor"][0], 5);
        let events = write(&mut t, b"\x1b[?1049h\x1b[?2004h\x1b]2;test\x07\x1b[6n");
        assert!(events.to_string().contains("bracketed-paste"));
        assert!(events.to_string().contains("reply"));
        assert!(events.to_string().contains("test"));
        assert!(frame(&mut t)["runs"].as_array().unwrap().is_empty());
        write(&mut t, b"\x1b[?1049l");
        assert_eq!(frame(&mut t)["runs"], view["runs"]);
        t.perform("a", &json!({"op":"select","by":"all"}));
        assert!(
            t.perform("a", &json!({"op":"selection"}))["text"]
                .as_str()
                .unwrap()
                .starts_with("red界")
        );
        assert_eq!(t.perform("b", &json!({"op":"selection"}))["text"], "");
    }
    #[test]
    fn scrollback_and_resize() {
        let mut t = Terminals::default();
        t.perform(
            "a",
            &json!({"op":"grid","cols":"20","rows":"2","history":"5"}),
        );
        write(&mut t, b"first\r\nsecond\r\nthird");
        assert_eq!(frame(&mut t)["runs"][0][6], "second");
        t.perform("a", &json!({"op":"scroll","to":"top"}));
        assert_eq!(frame(&mut t)["runs"][0][6], "first");
        t.perform("a", &json!({"op":"remove"}));
        assert!(frame(&mut t)["runs"].as_array().unwrap().is_empty());
    }
}
