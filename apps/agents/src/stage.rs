//! What a conversation looks like.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use byo_kit::markdown::{self, Block, Rich};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Part, cut};
use byo_kit::{tr, trc, trn};

use crate::asks::{self, About, Ask, Entered, Field, Kind, Shape};
use crate::diff::{self, Kind as Line};
use crate::session::{Content, Item, Picture, Piece, Plan, Status, Step, Tool, path_of};
use crate::words;
use crate::{App, State, Terminal, paths};
use byo_acp::tools::{self, Access, Deed, Level, Scope};

/// So many items are there at first, and more for each time that someone wants to see earlier ones.
pub const SHOWN: usize = 60;

/// How much of something long is shown at once
const LINES: usize = 400;
const LETTERS: usize = 40_000;

/// Larger pictures aren't shown.
const LARGEST_PICTURE: usize = 8 << 20;
const WIDEST_PICTURE: u32 = 4096;

const MONO: &str = "text-xs font-mono text-fg w-full break-words";
const BOX: &str = "w-full flex-col rounded-lg border border-line-faint bg-raised overflow-clip";
const SMALL: &str = "text-xs text-fg-muted";

/// What was made for an item, which stays until it changes
#[derive(Default)]
pub struct Drawn {
    pub version: u64,
    pub is_open: bool,
    pub parts: Vec<Part>,
    /// Where links are in texts, by the ID of the text
    pub links: Vec<(String, Links)>,
    /// What buttons copy, by their IDs
    pub codes: Vec<(String, String)>,
    /// Those that are shown
    pub terminals: Vec<u64>,
}

pub type Links = Vec<(Range<usize>, String)>;

/// A picture that was uploaded, and how large it is
pub struct Shown {
    data: usize,
    /// `None` if it can't be shown
    pub image: Option<(Image, u32, u32)>,
}

pub type Pictures = HashMap<(u64, usize), Shown>;

/// What drawing an item needs besides
pub struct Context<'a> {
    pub terminals: &'a BTreeMap<u64, Terminal>,
    pub pictures: &'a mut Pictures,
    pub gone: &'a mut Vec<Image>,
    pub out: &'a SharedOut,
}

pub fn is_open(item: &Item, shows_thoughts: bool) -> bool {
    match &item.content {
        Content::Thought(_) => item.is_open.unwrap_or(shows_thoughts),
        _ => item.shows_all(),
    }
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

/// A text that takes the space that is left in a row. In a view of its own, it is measured with the width
/// that it really gets, and not as if it had none.
fn filling(id: &str, text: &str, class: &str, page: &mut Page) {
    page.view(&format!("{id}-space"), "flex-1 min-w-0 flex-col", |page| {
        long(id, text, &format!("{class} break-words w-full"), page);
    });
}

/// Text with several lines. It has to be safe to look at already.
fn long(id: &str, text: &str, class: &str, page: &mut Page) {
    page.put("text", id, &[val("content", text), val("class", class)]);
}

// -- Markdown -------------------------------------------------------------------

fn spans(rich: &Rich) -> String {
    let look = |(range, style): &(Range<usize>, u8)| {
        let names = [
            (markdown::BOLD, "font-semibold"),
            (markdown::ITALIC, "italic"),
            (markdown::CODE, "font-mono"),
            (markdown::STRIKE, "line-through"),
            (markdown::LINK, "text-accent underline"),
        ];
        let names = names.iter().filter(|(s, _)| s & style != 0);
        let names: Vec<&str> = names.map(|(_, name)| *name).collect();
        format!("{}-{} {}", range.start, range.end, names.join(" "))
    };
    rich.spans.iter().map(look).collect::<Vec<_>>().join(", ")
}

struct Writer<'a> {
    item: u64,
    next: usize,
    drawn: &'a mut Drawn,
}

impl Writer<'_> {
    fn number(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    /// A text in a view that can be clicked if there are links in it
    fn rich(&mut self, rich: &Rich, class: &str, page: &mut Page) {
        let n = self.number();
        let id = format!("rich-{}-{n}", self.item);
        let mut around = vec![val("class", "flex-1 min-w-0 flex-col")];
        if !rich.links.is_empty() {
            around.push(val("events", "click"));
            self.drawn.links.push((id.clone(), rich.links.clone()));
        }
        page.put_with(
            "view",
            &format!("prose-{}-{n}", self.item),
            &around,
            |page| {
                let mut props = vec![
                    val("content", &*rich.text),
                    val("class", format!("{class} w-full break-words")),
                ];
                props.extend((!rich.spans.is_empty()).then(|| val("spans", spans(rich))));
                page.put("text", &id, &props);
            },
        );
    }

    fn part(&mut self, class: &str, f: impl FnOnce(&mut Self, &mut Page)) {
        let number = self.number();
        let id = format!("block-{}-{number}", self.item);
        let part = Part::new("view", id, |id, page| {
            page.view(id, class, |page| f(self, page));
        });
        self.drawn.parts.push(part);
    }

    fn code(&mut self, language: &str, text: &str) {
        let n = self.number();
        let (item, name) = (self.item, words::line(language, 30));
        let copy = format!("copy-{item}-{n}");
        self.drawn.codes.push((copy.clone(), text.to_owned()));
        self.part(BOX, |_, page| {
            let id = format!("code-{item}-{n}");
            let class = "w-full flex-row items-center justify-between ps-3 pe-1 h-8";
            page.view(&format!("{id}-top"), class, |page| {
                page.text(&format!("{id}-name"), &name, SMALL);
                let props = [
                    val("label", tr!("Copy")),
                    val("size", "sm"),
                    val("variant", "ghost"),
                ];
                page.put("button", &copy, &props);
            });
            page.view(&format!("{id}-in"), "w-full flex-col px-3 pb-2", |page| {
                clipped(&id, &words::reveal(text), page);
            });
        });
    }

    fn block(&mut self, block: &Block) {
        const BODY: &str = "text-sm text-fg";
        const ROW: &str = "w-full flex-row";
        match block {
            Block::Text(rich) => self.part(ROW, |w, page| w.rich(rich, BODY, page)),
            Block::Heading(level, rich) => {
                let class = match level {
                    1 => "text-xl font-semibold text-fg",
                    2 => "text-lg font-semibold text-fg",
                    _ => "text-base font-semibold text-fg",
                };
                self.part("w-full flex-row pt-1", |w, page| w.rich(rich, class, page));
            }
            Block::Quote(rich) => {
                let class = "w-full flex-row ps-3 border-s-2 border-line";
                self.part(class, |w, page| w.rich(rich, "text-sm text-fg-muted", page));
            }
            Block::Item(depth, sign, rich) => {
                let class = format!("w-full flex-row gap-2 ps-[{}px]", 8 + 20 * depth);
                self.part(&class, |w, page| {
                    let number = w.number();
                    let id = format!("sign-{}-{number}", w.item);
                    page.text(&id, sign, "text-sm text-fg-muted shrink-0");
                    w.rich(rich, BODY, page);
                });
            }
            Block::Code { language, text } => self.code(language, text),
            Block::Table(rows) => self.part(BOX, |w, page| {
                for (i, row) in rows.iter().take(LINES).enumerate() {
                    let class = match i {
                        0 => "w-full flex-row gap-3 px-3 py-1.5 bg-control/50",
                        _ => "w-full flex-row gap-3 px-3 py-1.5 border-t border-line-faint",
                    };
                    let number = w.number();
                    let id = format!("row-{}-{number}", w.item);
                    page.view(&id, class, |page| {
                        for cell in row {
                            let class = match i {
                                0 => "text-sm font-semibold text-fg",
                                _ => BODY,
                            };
                            w.rich(cell, class, page);
                        }
                    });
                }
            }),
            Block::Rule => self.part("w-full h-px bg-line shrink-0", |_, _| ()),
        }
    }

    fn markdown(&mut self, text: &str) {
        for block in markdown::read(&words::plain(text)) {
            self.block(&block);
        }
    }
}

/// The start of something long, and that there is more
fn clipped(id: &str, text: &str, page: &mut Page) {
    let (start, left) = words::start(text, LINES, LETTERS);
    long(&format!("{id}-text"), start, MONO, page);
    if left > 0 {
        let more = trn!("{count} more line", "{count} more lines", left);
        page.text(&format!("{id}-more"), &more, SMALL);
    }
}

// -- Items ----------------------------------------------------------------------

fn upload(picture: &Picture, out: &SharedOut) -> Option<(Image, u32, u32)> {
    use base64::Engine;
    if picture.data.len() > LARGEST_PICTURE / 3 * 4 {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(picture.data.trim())
        .ok()?;
    // Others could be anything, such as SVG with links to files.
    crate::compose::picture_type(&data)?;
    let (width, height) = byo_kit::icons::dimensions(&data)?;
    if width.max(height) > WIDEST_PICTURE || width.min(height) == 0 {
        return None;
    }
    let decoded = byo_kit::icons::decode(&data, width.max(height).min(1200))?;
    let size = (decoded.width, decoded.height);
    Some((out.lock().upload(&decoded), size.0, size.1))
}

fn hash(text: &str) -> usize {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish() as usize
}

fn picture(id: &str, key: (u64, usize), new: &Picture, cx: &mut Context, page: &mut Page) {
    let data = hash(&new.data);
    if cx.pictures.get(&key).is_none_or(|old| old.data != data) {
        let image = upload(new, cx.out);
        let old = cx.pictures.insert(key, Shown { data, image });
        cx.gone
            .extend(old.and_then(|o| o.image).map(|(image, ..)| image));
    }
    let image = cx.pictures.get(&key).and_then(|shown| shown.image.as_ref());
    let Some((image, width, height)) = image else {
        let kind = words::line(&new.kind, 40);
        let note = tr!("This image can’t be shown ({kind})", kind);
        return page.text(id, &note, SMALL);
    };
    // At most as wide as the text, and not higher than the window
    let share = (480.0 / f64::from(*width))
        .min(360.0 / f64::from(*height))
        .min(1.0);
    let props = [
        val("class", "rounded-lg shrink-0"),
        val("width", format!("{:.0}", f64::from(*width) * share)),
        val("height", format!("{:.0}", f64::from(*height) * share)),
        image.prop("background-image"),
    ];
    page.put("view", id, &props);
}

/// What an address is for people: a path if it is a file here
fn show_uri(name: &str, uri: &str) -> String {
    let place = path_of(uri).map_or_else(|| uri.to_owned(), |path| paths::show(&path));
    let place = words::reveal(&place);
    match words::line(name, 100) {
        name if name.is_empty() || place.ends_with(&name) => place,
        name => format!("{name} ({place})"),
    }
}

fn changes(id: &str, path: &str, old: Option<&str>, new: &str, page: &mut Page) {
    let all = diff::diff(old.unwrap_or_default(), new);
    let path = paths::show(std::path::Path::new(path));
    page.view(id, BOX, |page| {
        let class = "w-full flex-row items-center gap-2 px-3 py-1.5 border-b border-line-faint";
        page.view(&format!("{id}-top"), class, |page| {
            let class = "text-xs font-mono text-fg";
            filling(&format!("{id}-path"), &words::reveal(&path), class, page);
            let count = match old {
                None => trn!("New, {count} line", "New, {count} lines", all.added),
                Some(_) => format!("+{} −{}", all.added, all.removed),
            };
            page.text(
                &format!("{id}-count"),
                &count,
                "text-xs text-fg-muted shrink-0",
            );
        });
        let mut left = LINES;
        let mut letters = LETTERS;
        for (h, hunk) in all.hunks.iter().enumerate() {
            if h > 0 {
                let at = tr!("Line {number}", number = hunk.at.1);
                let class = "text-xs text-fg-faint px-3 py-1";
                page.text(&format!("{id}-at-{h}"), &at, class);
            }
            for (r, run) in hunk.runs.iter().enumerate() {
                let (sign, class) = match run.kind {
                    Line::Same => (' ', "w-full flex-col px-3"),
                    Line::Old => ('−', "w-full flex-col px-3 bg-danger/15"),
                    Line::New => ('+', "w-full flex-col px-3 bg-success/15"),
                };
                let mut text = String::new();
                for line in run.lines.iter().take(left) {
                    let line = words::reveal(line);
                    if text.len() + line.len() > letters {
                        break;
                    }
                    text += &format!("{sign} {line}\n");
                    left -= 1;
                }
                letters = letters.saturating_sub(text.len());
                if text.is_empty() {
                    continue;
                }
                page.view(&format!("{id}-run-{h}-{r}"), class, |page| {
                    let id = format!("{id}-lines-{h}-{r}");
                    long(&id, text.trim_end_matches('\n'), MONO, page);
                });
            }
        }
        let shown: usize = LINES - left;
        let total: usize = all
            .hunks
            .iter()
            .flat_map(|h| &h.runs)
            .map(|r| r.lines.len())
            .sum();
        if total > shown {
            // One has to know that this isn't everything, above all if one is about to allow it.
            let more = trn!(
                "{count} more line isn’t shown here",
                "{count} more lines aren’t shown here",
                total - shown
            );
            let class = "text-xs font-semibold text-fg px-3 py-1.5";
            page.text(&format!("{id}-more"), &more, class);
        }
    });
}

fn terminal(id: &str, number: Option<u64>, cx: &Context, page: &mut Page) -> Option<u64> {
    let known = number.and_then(|n| Some((n, cx.terminals.get(&n)?)));
    let Some((number, terminal)) = known else {
        page.text(id, tr!("The terminal output is no longer available"), SMALL);
        return None;
    };
    page.view(id, BOX, |page| {
        let class = "w-full flex-col px-3 py-1.5 border-b border-line-faint";
        page.view(&format!("{id}-top"), class, |page| {
            long(&format!("{id}-command"), &terminal.command, MONO, page);
        });
        let props = [
            flag("interactive"),
            val("class", "w-full h-56"),
            val("scrollback", "5000"),
            val("caret", "none"),
            val("font-size", "12"),
        ];
        page.view(
            &format!("{id}-screen"),
            "w-full h-60 p-2 bg-black",
            |page| {
                page.put("tty", &format!("tty-{number}"), &props);
            },
        );
        let end = terminal.exit.map(|exit| match (exit.code, exit.signal) {
            (Some(0), _) => trc!("process", "Finished").to_owned(),
            (Some(code), _) => tr!("Exited with status {code}", code),
            (None, Some(signal)) => tr!("Ended by signal {signal}", signal),
            (None, None) => tr!("Ended").to_owned(),
        });
        if let Some(end) = end {
            page.text(
                &format!("{id}-end"),
                &end,
                "text-xs text-fg-muted px-3 py-1.5",
            );
        }
    });
    Some(number)
}

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "read" => "sf:doc.text fd:text-x-generic",
        "edit" => "sf:pencil fd:document-edit",
        "delete" => "sf:trash fd:edit-delete",
        "move" => "sf:arrow.right.arrow.left fd:edit-cut",
        "search" => "sf:magnifyingglass fd:edit-find",
        "execute" => "sf:terminal fd:utilities-terminal",
        "think" => "sf:brain fd:help-about",
        "fetch" => "sf:globe fd:web-browser",
        _ => "sf:wrench.and.screwdriver fd:applications-utilities",
    }
}

fn status_icon(status: Status) -> (&'static str, &'static str) {
    match status {
        // Translators: The state of a step that hasn’t begun yet
        Status::Pending => ("sf:circle.dotted fd:content-loading", tr!("Waiting")),
        // Translators: The state of a command or tool of an agent
        Status::Running => ("sf:hourglass fd:content-loading", tr!("Running")),
        Status::Done => (
            "sf:checkmark.circle fd:emblem-default",
            trc!("state", "Done"),
        ),
        Status::Failed => ("sf:xmark.circle fd:dialog-error", tr!("Failed")),
        // Translators: Someone has stopped this step
        Status::Stopped => ("sf:stop.fill fd:process-stop", trc!("canceled", "Stopped")),
    }
}

/// The line that opens and closes something. There are many, so they only are a bit of text.
fn fold(id: &str, name: &str, title: &str, is_open: bool, more: &str, page: &mut Page) {
    let class = "max-w-full self-start flex-row items-center gap-1.5 min-h-6 phone:min-h-9 rounded";
    page.press(id, class, |page| {
        let class = "shrink-0 opacity-60";
        icon(&format!("{id}-icon"), name, "13", class, page);
        let class = "text-sm text-fg-muted truncate min-w-0";
        page.text(&format!("{id}-title"), title, class);
        if !more.is_empty() {
            let class = "text-xs text-fg-muted shrink-0 opacity-80";
            page.text(&format!("{id}-state"), more, class);
        }
        page.row_sign(&format!("{id}-sign"), is_open);
    });
}

/// What to call a tool, in one line, with what it was given if that is short
fn tool_title(tool: &Tool) -> String {
    let Some((_, name)) = tool.of_server() else {
        // Commands are often written as code in Markdown.
        return match words::line(tool.title.trim().trim_matches('`'), 200) {
            none if none.is_empty() => match words::line(&tool.name, 100) {
                none if none.is_empty() => tr!("Something").to_owned(),
                name => name,
            },
            title => title,
        };
    };
    let name = name.replace('_', " ");
    let mut letters = name.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let mut all = vec![first.unwrap_or_default() + letters.as_str()];
    for (key, value) in tool.input.as_object().into_iter().flatten() {
        let text = match value {
            _ if key == "reason" => continue,
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Number(number) => number.to_string(),
            _ => continue,
        };
        if !text.is_empty() && !text.contains('\n') && text.len() <= 80 {
            all.push(text);
        }
    }
    words::line(&words::reveal(&all.join(" ")), 120)
}

fn tool(item: &Item, tool: &Tool, is_open: bool, cx: &mut Context, drawn: &mut Drawn) {
    let part = Part::new("view", format!("tool-{}", item.id), |id, page| {
        // Several are close to each other.
        page.view(id, "w-full flex-col -my-1", |page| {
            // That it has worked is nothing special.
            let state = match tool.status {
                Status::Done => "",
                status => status_icon(status).1,
            };
            let fold_id = format!("fold-{}", item.id);
            let title = tool_title(tool);
            let name = match tool.of_server() {
                Some((s, _)) if s.starts_with("byo-computer-") || s.starts_with("byo-desktop-") => {
                    "sf:desktopcomputer fd:computer"
                }
                _ => kind_icon(&tool.kind),
            };
            fold(&fold_id, name, &title, is_open, state, page);
            if !is_open {
                return;
            }
            let class = "w-full flex-col gap-2 ps-5 pt-1 pb-2";
            page.view(&format!("{id}-in"), class, |page| {
                tool_body(id, item.id, tool, cx, drawn, page);
            });
        });
    });
    drawn.parts.push(part);
}

fn tool_body(
    id: &str,
    item: u64,
    tool: &Tool,
    cx: &mut Context,
    drawn: &mut Drawn,
    page: &mut Page,
) {
    let has_terminal = tool.pieces.iter().any(|p| matches!(p, Piece::Terminal(_)));
    if let Some(command) = tool.command().filter(|_| !has_terminal) {
        clipped(&format!("{id}-command"), &words::reveal(&command), page);
    }
    for (i, (path, line)) in tool.places.iter().take(20).enumerate() {
        let path = words::reveal(&paths::show(std::path::Path::new(path)));
        let place = line.map_or(path.clone(), |line| format!("{path}, line {line}"));
        page.text(
            &format!("{id}-place-{i}"),
            &place,
            "text-xs font-mono text-fg-muted",
        );
    }
    for (i, piece) in tool.pieces.iter().enumerate() {
        let id = format!("{id}-piece-{i}");
        match piece {
            // It is what came out of something more often than Markdown.
            Piece::Text(text) => clipped(&id, words::reveal(text).trim_end(), page),
            Piece::Picture(new) => picture(&id, (item, i), new, cx, page),
            Piece::Link(name, uri) => page.text(&id, &show_uri(name, uri), SMALL),
            Piece::Diff { path, old, new } => changes(&id, path, old.as_deref(), new, page),
            Piece::Terminal(name) => {
                let number = byo_acp::terminal_number(name);
                drawn.terminals.extend(terminal(&id, number, cx, page));
            }
        }
    }
    if tool.pieces.is_empty() && !tool.output.is_null() {
        let text = match tool.output.as_str() {
            Some(text) => text.to_owned(),
            None => format!("{:#}", tool.output),
        };
        clipped(&format!("{id}-output"), &words::reveal(&text), page);
    }
}

pub fn item(item: &Item, is_open: bool, cx: &mut Context) -> Drawn {
    let mut drawn = Drawn {
        version: item.version,
        is_open,
        ..Drawn::default()
    };
    let n = item.id;
    match &item.content {
        Content::Question { text, with } => {
            drawn
                .parts
                .push(Part::new("view", format!("asked-{n}"), |id, page| {
                    page.view(id, "w-full flex-row justify-end pt-3", |page| {
                        let class = "max-w-[85%] flex-col gap-1 px-4 py-2 rounded-2xl bg-control";
                        page.view(&format!("{id}-in"), class, |page| {
                            let (start, left) = words::start(text, LINES, LETTERS);
                            let class = "text-sm text-fg break-words";
                            long(&format!("{id}-text"), &words::plain(start), class, page);
                            if left > 0 {
                                page.text(&format!("{id}-more"), "…", SMALL);
                            }
                            for (i, name) in with.iter().enumerate() {
                                let name = words::reveal(&cut(name, 120));
                                page.text(
                                    &format!("{id}-with-{i}"),
                                    &tr!("With {name}", name),
                                    SMALL,
                                );
                            }
                        });
                    });
                }));
        }
        Content::Answer { text, pieces } => {
            let mut writer = Writer {
                item: n,
                next: 0,
                drawn: &mut drawn,
            };
            writer.markdown(text);
            for (i, piece) in pieces.iter().enumerate() {
                let id = format!("said-{n}-{i}");
                drawn.parts.push(Part::new("view", id, |id, page| {
                    page.view(id, "w-full flex-col", |page| {
                        let id = format!("{id}-in");
                        match piece {
                            Piece::Picture(new) => picture(&id, (n, i), new, cx, page),
                            Piece::Link(name, uri) => {
                                page.text(&id, &show_uri(name, uri), SMALL);
                            }
                            _ => {}
                        }
                    });
                }));
            }
        }
        Content::Thought(text) => {
            drawn
                .parts
                .push(Part::new("view", format!("thought-{n}"), |id, page| {
                    page.view(id, "w-full flex-col", |page| {
                        let name = "sf:brain fd:help-about";
                        fold(
                            &format!("fold-{n}"),
                            name,
                            // Translators: What the agent has thought before it answered
                            tr!("Thoughts"),
                            is_open,
                            "",
                            page,
                        );
                        if is_open {
                            let (start, _) = words::start(text, LINES, LETTERS);
                            let class = "text-sm text-fg-muted break-words w-full ps-5 pb-2";
                            long(
                                &format!("{id}-text"),
                                words::plain(start).trim(),
                                class,
                                page,
                            );
                        }
                    });
                }));
        }
        Content::Tool(call) => tool(item, call, is_open, cx, &mut drawn),
        Content::Note(text, is_wrong) => {
            drawn
                .parts
                .push(Part::new("view", format!("note-{n}"), |id, page| {
                    let class = match is_wrong {
                        true => "w-full flex-col px-3 py-2 rounded-lg bg-danger/15",
                        false => "w-full flex-row justify-center py-1",
                    };
                    page.view(id, class, |page| {
                        let class = match is_wrong {
                            true => "text-sm text-fg break-words w-full",
                            false => SMALL,
                        };
                        long(&format!("{id}-text"), text, class, page);
                    });
                }));
        }
    }
    drawn
}

// -- What is going on ---------------------------------------------------------------

/// What there is at the end of a conversation
pub fn state(app: &App) -> Vec<Part> {
    let Some(chat) = app.chat() else {
        return Vec::new();
    };
    let name = app.agent_name(&chat.agent);
    let row = |text: String, class: &str, button: Option<(&str, &str)>| {
        Part::new("view", "state", |id, page| {
            page.view(id, class, |page| {
                filling("state-text", &text, "text-sm text-fg", page);
                if let Some((name, label)) = button {
                    let props = [val("label", label), val("variant", "primary")];
                    page.put("button", &format!("do-{name}"), &props);
                }
            });
        })
    };
    let calm = "w-full flex-row items-center gap-3 py-2";
    let seconds = chat.since.elapsed().as_secs();
    let with_time = |text: String, time: &str| match time.is_empty() {
        true => text,
        false => format!("{text} {time}"),
    };
    let time = match seconds {
        0..3 => String::new(),
        3..60 => tr!("({seconds} s)", seconds),
        _ => tr!("({minutes} min)", minutes = seconds / 60),
    };
    match &chat.state {
        State::Ready => Vec::new(),
        State::Asleep => {
            let text = match chat.session {
                Some(_) => tr!("This session is closed"),
                None => tr!("This session hasn’t started yet"),
            };
            vec![row(text.to_owned(), calm, Some(("go-on", tr!("Continue"))))]
        }
        State::Starting => {
            let agent = app.agent(&chat.agent);
            let way = agent.and_then(|a| a.launch(None)).map(|(_, way)| way);
            let is_loaded = way.is_some_and(|w| w[0] == "npx" || w[0] == "uvx");
            let mut text = with_time(tr!("Starting {name}…", name), &time);
            if is_loaded && seconds > 2 {
                let more =
                    tr!("If it isn’t installed, it’s downloaded first, which can take a while.");
                text = format!("{text} {more}");
            }
            vec![row(text, calm, None)]
        }
        State::Working => {
            let is_asking = app.asks.iter().any(|a| a.session == app.current);
            let text = match (is_asking, chat.is_stopping) {
                (_, true) => tr!("Stopping {name}…", name),
                // The question is right below.
                (true, _) => return Vec::new(),
                _ => with_time(tr!("{name} is working…", name), &time),
            };
            vec![row(text, calm, None)]
        }
        State::SignedOut => {
            let text = tr!("Sign in to {name} to continue", name);
            let button = match chat.link {
                Some(_) => ("sign-in", tr!("Sign In…")),
                None => ("go-on", tr!("Try Again")),
            };
            vec![row(text, calm, Some(button))]
        }
        State::Broken(why) => {
            let (start, _) = words::start(why, 14, 2000);
            let class = "w-full flex-row items-center gap-3 px-3 py-2 rounded-lg bg-danger/15";
            let button = Some(("go-on", tr!("Restart")));
            vec![row(start.to_owned(), class, button)]
        }
    }
}

/// While it works, all of them are shown. Afterwards they are one line, which can be opened: agents often don't
/// say how it went in the end.
pub fn plans(plans: &[(String, Plan)], is_working: bool, is_open: bool) -> Vec<Part> {
    if plans.is_empty() {
        return Vec::new();
    }
    let plan = |(n, (_, plan)): (usize, &(String, Plan))| {
        let id = format!("plan-{n}");
        Part::new("scroll-view", format!("{id}-scroll"), |_, page| {
            let class = "w-full min-h-0 max-h-40 rounded-lg bg-control/50";
            page.scroll(&id, class, "flex-col gap-1 px-3 py-2", |page| match plan {
                Plan::Text(text) => {
                    let class = "text-sm text-fg break-words w-full";
                    let (start, _) = words::start(text, LINES, LETTERS);
                    long(&format!("{id}-text"), &words::plain(start), class, page);
                }
                Plan::Steps(steps) => {
                    if is_working {
                        page.text(&format!("{id}-title"), &describe_plan(steps), SMALL);
                    }
                    for (i, step) in steps.iter().take(100).enumerate() {
                        plan_step(&format!("{id}-step-{i}"), step, is_working, page);
                    }
                }
            });
        })
    };
    let all = plans.iter().enumerate().map(plan);
    if is_working {
        return all.collect();
    }
    let title = plans.iter().find_map(|(_, plan)| match plan {
        Plan::Steps(steps) => Some(describe_plan(steps)),
        Plan::Text(_) => None,
    });
    // Translators: The steps that an agent is going to take. A noun
    let title = title.unwrap_or_else(|| tr!("Plan").to_owned());
    let line = Part::new("view", "plans", |id, page| {
        page.view(id, "w-full flex-col", |page| {
            let name = "sf:checklist fd:view-list-bullet";
            fold("plans-fold", name, &title, is_open, "", page);
        });
    });
    std::iter::once(line)
        .chain(all.filter(|_| is_open))
        .collect()
}

fn describe_plan(steps: &[Step]) -> String {
    let done = steps.iter().filter(|s| s.status == Status::Done).count();
    tr!("Plan, {done} of {total} done", done, total = steps.len())
}

fn plan_step(id: &str, step: &Step, is_working: bool, page: &mut Page) {
    // Nothing goes on any more once it has stopped.
    let status = match step.status {
        Status::Running if !is_working => Status::Pending,
        status => status,
    };
    page.view(id, "w-full shrink-0 flex-row items-start gap-2", |page| {
        let (name, _) = status_icon(status);
        icon(&format!("{id}-icon"), name, "14", "shrink-0 mt-0.5", page);
        let look = match (status, step.is_important) {
            (Status::Done, _) => "text-sm text-fg-muted",
            (Status::Running, _) | (_, true) => "text-sm text-fg font-medium",
            _ => "text-sm text-fg",
        };
        filling(&format!("{id}-text"), &words::plain(&step.text), look, page);
    });
}

// -- What an agent asks ---------------------------------------------------------------

/// A name and what it is, all of it. Without a name, it is what the question is about. The name looks different, so that
/// nothing in the value can be taken for another one.
fn fact(id: &str, label: &str, value: &str, page: &mut Page) {
    let mut props = vec![val("class", MONO)];
    if label.is_empty() {
        props.push(val("content", value));
    } else {
        let end = label.chars().count();
        props.push(val("content", format!("{label}  {value}")));
        props.push(val("spans", format!("0-{end} font-sans text-fg-muted")));
    }
    page.put("text", id, &props);
}

fn title_of(ask: &Ask, name: &str) -> String {
    match &ask.about {
        About::Tool { tool, .. } => match tool.kind.as_str() {
            _ if tool.command().is_some() => tr!("Allow {name} to run a command?", name),
            "read" => tr!("Allow {name} to read something?", name),
            "edit" => tr!("Allow {name} to make changes?", name),
            "delete" => tr!("Allow {name} to delete something?", name),
            "move" => tr!("Allow {name} to move something?", name),
            "search" => tr!("Allow {name} to search for something?", name),
            "execute" => tr!("Allow {name} to run code?", name),
            "fetch" => tr!("Allow {name} to access the network?", name),
            "switch_mode" => tr!("Allow {name} to switch to another mode?", name),
            _ => tr!("Allow {name} to use a tool?", name),
        },
        About::Read { .. } => tr!("Allow {name} to read a file outside its folder?", name),
        About::Write { is_rule: true, .. } => {
            tr!(
                "Allow {name} to change a file that controls what programs are allowed to do?",
                name
            )
        }
        About::Write { .. } => tr!("Allow {name} to change a file outside its folder?", name),
        About::Run { .. } => tr!("Allow {name} to run a command?", name),
        About::Form { .. } => tr!("{name} has a question", name),
        About::Website { .. } => tr!("Allow {name} to open a website?", name),
        About::Access { access, .. } => may_title(access, name),
        About::Change { deed, .. } => match deed {
            Deed::Window { .. } => tr!("Allow {name} to change a window?", name),
            Deed::Open(_) => tr!("Allow {name} to open an app?", name),
            Deed::Setting { .. } => tr!("Allow {name} to change a setting?", name),
        },
    }
}

/// Whether an agent may see or use something
fn may_title(access: &Access, name: &str) -> String {
    let can_use = access.level == Level::Control;
    match &access.scope {
        Scope::App { name: app, .. } if can_use => {
            tr!("Allow {name} to see and use {app}?", name, app)
        }
        Scope::App { name: app, .. } => tr!("Allow {name} to see {app}?", name, app),
        Scope::Desktop if can_use => tr!("Allow {name} to see and use the whole desktop?", name),
        Scope::Desktop => tr!("Allow {name} to see the whole desktop?", name),
        Scope::Windows if can_use => tr!("Allow {name} to arrange windows?", name),
        Scope::Windows => tr!("Allow {name} to see which windows are open?", name),
        Scope::Opening => tr!("Allow {name} to open apps?", name),
        Scope::Settings => tr!("Allow {name} to read your settings?", name),
        Scope::Domain(_) => tr!("Allow {name} to change settings?", name),
        Scope::Drawing => tr!("Allow {name} to draw on the screen?", name),
    }
}

/// What that means
fn may_note(access: &Access) -> &'static str {
    let can_use = access.level == Level::Control;
    match &access.scope {
        Scope::App { .. } if can_use => tr!(
            "Until the session ends, it can do anything there that you can, such as sending or deleting something."
        ),
        Scope::App { .. } => {
            tr!("It sees everything in the windows of this app until the session ends.")
        }
        Scope::Desktop if can_use => tr!(
            "Until the session ends, it can click and type anywhere, arrange windows and open apps. Only apps with passwords and questions like this one are out of its reach."
        ),
        Scope::Desktop => tr!(
            "It sees everything on your screen until the session ends, except apps with passwords and questions like this one."
        ),
        Scope::Windows => tr!(
            "The agent sees the titles of all windows, which can contain names of files and websites."
        ),
        Scope::Settings => tr!("The agent sees the settings of the desktop and apps."),
        Scope::Drawing => tr!(
            "The agent can show arrows, text and shapes on top of all windows. You can clear them at any time."
        ),
        Scope::Opening | Scope::Domain(_) => "",
    }
}

/// What the agent has said about why, which can be anything
fn reason(why: &str, page: &mut Page) {
    if !why.is_empty() {
        fact(
            "ask-why",
            tr!("Reason given by the agent"),
            &words::reveal(why),
            page,
        );
    }
}

/// Exactly what will be done
fn details(ask: &Ask, page: &mut Page) {
    match &ask.about {
        About::Tool { tool, .. } => {
            let command = tool.command();
            if let Some(command) = &command {
                fact("ask-command", "", &words::reveal(command), page);
            }
            // The agent can write anything there, so nobody should mistake it for ours.
            let title = tool.title.trim();
            let is_same = command.is_some_and(|c| c.trim() == title.trim_matches('`').trim());
            if !title.is_empty() && !is_same {
                let title = words::reveal(title);
                fact("ask-title", tr!("Description by the agent"), &title, page);
            }
            for (i, (path, _)) in tool.places.iter().enumerate() {
                let path = words::reveal(&paths::show(std::path::Path::new(path)));
                fact(&format!("ask-place-{i}"), "", &path, page);
            }
            for (i, piece) in tool.pieces.iter().enumerate() {
                let id = format!("ask-piece-{i}");
                match piece {
                    Piece::Diff { path, old, new } => {
                        changes(&id, path, old.as_deref(), new, page);
                    }
                    Piece::Text(text) => {
                        fact(&id, tr!("Details"), words::reveal(text).trim(), page);
                    }
                    Piece::Link(name, uri) => fact(&id, tr!("Link"), &show_uri(name, uri), page),
                    Piece::Picture(_) | Piece::Terminal(_) => {}
                }
            }
            for (i, (name, value)) in asks::input_of(tool).iter().enumerate() {
                fact(&format!("ask-input-{i}"), name, value, page);
            }
        }
        About::Read { path, line, limit } => {
            let path = words::reveal(&path.to_string_lossy());
            fact("ask-path", "", &path, page);
            if let (Some(line), Some(limit)) = (line, limit) {
                let lines = tr!("{number}, from line {line}", number = limit, line);
                // Translators: Which lines of a file an agent wants to read
                fact("ask-lines", tr!("Lines"), &lines, page);
            }
        }
        About::Write {
            path, text, old, ..
        } => {
            changes(
                "ask-diff",
                &path.to_string_lossy(),
                old.as_deref(),
                text,
                page,
            );
        }
        About::Run { launch, .. } => {
            fact("ask-command", "", &asks::command_of(launch), page);
            let folder = launch
                .folder
                .as_deref()
                .unwrap_or(std::path::Path::new("/"));
            let folder = words::reveal(&paths::show(folder));
            fact("ask-folder", tr!("Folder"), &folder, page);
            for (i, (name, value)) in launch.variables.iter().enumerate() {
                let line = words::reveal(&format!("{name}={value}"));
                // Translators: An environment variable of a program
                fact(&format!("ask-variable-{i}"), tr!("Variable"), &line, page);
            }
        }
        About::Form { message, fields } => {
            let class = "text-sm text-fg break-words w-full";
            long("ask-message", message, class, page);
            for (i, field) in fields.iter().enumerate() {
                form_field(ask.id, i, field, page);
            }
        }
        About::Website { message, address } => {
            let class = "text-sm text-fg break-words w-full";
            long("ask-message", message, class, page);
            fact("ask-address", "", &words::reveal(address), page);
        }
        About::Access { access, why } => {
            let note = may_note(access);
            if !note.is_empty() {
                let class = "text-xs text-fg-muted break-words w-full";
                long("ask-means", note, class, page);
            }
            if let Scope::App { id, .. } = &access.scope {
                // Several could have the same name.
                fact("ask-app", tr!("App ID"), &words::reveal(id), page);
            }
            reason(why, page);
        }
        About::Change { deed, why } => {
            fact("ask-deed", "", &deed.label(), page);
            if let Deed::Setting { old, new, .. } = deed {
                let value = |value: &Option<String>| tools::value_of(value.as_deref());
                // Translators: The value of a setting that is there now
                fact("ask-old", tr!("Current value"), &value(old), page);
                fact("ask-new", tr!("New value"), &value(new), page);
            }
            reason(why, page);
        }
    }
}

fn form_field(ask: u64, i: usize, field: &Field, page: &mut Page) {
    let id = |start: &str| format!("{start}-{ask}-{i}");
    page.view(&id("field"), "w-full shrink-0 flex-col gap-1", |page| {
        if field.shape != Shape::Flag {
            let label = match field.is_required {
                true => field.title.clone(),
                false => tr!("{name} (optional)", name = field.title),
            };
            page.text(&id("label"), &label.replace('\n', " "), "text-sm text-fg");
        }
        if !field.about.is_empty() {
            long(
                &id("about"),
                &field.about,
                "text-xs text-fg-muted break-words w-full",
                page,
            );
        }
        match (&field.shape, &field.entered) {
            (Shape::Text { .. } | Shape::Number { .. }, Entered::Text(text)) => {
                // What was typed since then is in the field already.
                let props = [
                    val("default-value", &**text),
                    val("events", "input"),
                    val("class", "w-full"),
                ];
                page.put("text-field", &id("fin"), &props);
            }
            (Shape::Flag, Entered::Flag(is_on)) => {
                let props = [
                    val("label", field.title.replace('\n', " ")),
                    val("checked", is_on.to_string()),
                ];
                page.put("switch", &id("fsw"), &props);
            }
            (Shape::One(all), Entered::Chosen(chosen)) => {
                let line = |(i, (_, name)): (usize, &(String, String))| format!("{i}={name}");
                let options: Vec<_> = all.iter().enumerate().map(line).collect();
                let at = chosen.first().map_or(String::new(), ToString::to_string);
                let kind = if all.len() > 6 {
                    "select"
                } else {
                    "radio-group"
                };
                let props = [
                    val("options", options.join("\n")),
                    val("value", at),
                    val("class", "w-full"),
                ];
                page.put(kind, &id("fse"), &props);
            }
            (Shape::Many { all, .. }, Entered::Chosen(chosen)) => {
                for (j, (_, name)) in all.iter().enumerate() {
                    let is_on = chosen.contains(&j).to_string();
                    let props = [val("label", &**name), val("checked", is_on)];
                    page.put("checkbox", &format!("{}-{j}", id("fch")), &props);
                }
            }
            _ => {}
        }
    });
}

/// The buttons, in the order in which `App::answer` counts them
fn answers(ask: &Ask) -> Vec<(String, &'static str)> {
    let two = |yes: &str, no: &str| vec![(yes.to_owned(), "primary"), (no.to_owned(), "default")];
    match &ask.about {
        About::Tool { choices, .. } => {
            let look = |c: &asks::Choice| match c.kind {
                Kind::Allow => (c.label(), "primary"),
                _ => (c.label(), "default"),
            };
            choices.iter().map(look).collect()
        }
        About::Read { path, .. } => {
            let folder = path.parent().unwrap_or(path);
            let always = tr!(
                "Allow in “{folder}” for This Session",
                folder = words::reveal(&paths::show(folder))
            );
            own(always)
        }
        About::Write { .. } => own(tr!("Allow File for This Session").to_owned()),
        About::Run { .. } => own(tr!("Allow Command for This Session").to_owned()),
        About::Form { .. } => two(tr!("Send"), tr!("Decline")),
        About::Website { .. } => two(tr!("Open in Browser"), tr!("Don’t Open")),
        // For the session. Who wants to can allow everything at once.
        About::Access { access, .. } => match access.wider() {
            Some(_) => own(tr!("Allow Whole Desktop").to_owned()),
            None => two(tr!("Allow"), tr!("Don’t Allow")),
        },
        About::Change { deed, .. } => match deed.access().map(|a| a.scope) {
            Some(Scope::Windows) => {
                own(tr!("Allow All Window Changes for This Session").to_owned())
            }
            Some(Scope::Opening) => own(tr!("Allow Opening Apps for This Session").to_owned()),
            Some(Scope::Domain(domain)) => own(tr!(
                "Allow All Changes in “{domain}” for This Session",
                domain = words::reveal(&domain)
            )),
            _ => two(tr!("Allow"), tr!("Don’t Allow")),
        },
    }
}

fn own(always: String) -> Vec<(String, &'static str)> {
    vec![
        (tr!("Allow").to_owned(), "primary"),
        (always, "default"),
        (tr!("Don’t Allow").to_owned(), "default"),
    ]
}

/// The first one that waits, and how many more there are. `name` is that of the agent.
pub fn ask(all: &[&Ask], name: &str, error: Option<&str>) -> Option<Part> {
    let ask = all.first()?;
    let count = all.len() - 1;
    Some(Part::new("view", format!("ask-{}", ask.id), |id, page| {
        let class =
            "w-full flex-col gap-2 px-3 py-2.5 rounded-lg border border-line-faint bg-raised";
        // No program can answer for someone.
        let props = [val("class", class), flag("only-people")];
        page.put_with("view", id, &props, |page| {
            page.view("ask-head", "w-full flex-row items-center gap-2", |page| {
                let title = title_of(ask, name).replace('\n', " ");
                filling("ask-what", &title, "text-sm font-medium text-fg", page);
                if count > 0 {
                    page.text(
                        "ask-count",
                        // Translators: Questions of the agent that come after this one
                        &trn!("{count} more", "{count} more", count),
                        SMALL,
                    );
                }
            });
            // Its bar is at the edge of the card.
            let class = "min-h-0 max-h-48 -mx-3";
            page.scroll("ask-details", class, "flex-col gap-1 px-3", |page| {
                details(ask, page);
            });
            if let Some(error) = error {
                long(
                    "ask-error",
                    error,
                    "text-sm text-danger break-words w-full",
                    page,
                );
            }
            page.view("ask-buttons", "w-full flex-row flex-wrap gap-2", |page| {
                for (i, (label, variant)) in answers(ask).iter().enumerate() {
                    let props = [
                        val("label", &**label),
                        val("variant", *variant),
                        val("size", "sm"),
                    ];
                    page.put("button", &format!("ans-{}-{i}", ask.id), &props);
                }
            });
        });
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(show_uri("a.rs", "file:///src/a.rs"), "/src/a.rs");
        assert_eq!(
            show_uri("Docs", "https://x.org/\u{202e}"),
            "Docs (https://x.org/⟨U+202E⟩)"
        );
        assert_eq!(show_uri("", "x:y"), "x:y");
    }

    #[test]
    fn styles() {
        let rich = markdown::inline("a **b** `c`");
        assert_eq!(spans(&rich), "2-3 font-semibold, 4-5 font-mono");
    }
}
