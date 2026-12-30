//! A plain-text round trip. All file access goes through BYO commands.
use byo::{Command, Prop, RequestKind, byo_vec};
mod common;

#[derive(Default)]
struct App {
    text: String,
    dirty: bool,
    reading: Option<String>,
}

fn value<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn request(kind: &str, seq: u64, path: String, text: Option<String>) -> Command {
    let mut props = vec![Prop::val("path", path)];
    if let Some(text) = text {
        props.push(Prop::val("text", text));
    }
    Command::Request {
        kind: RequestKind::from_wire(kind),
        seq,
        targets: vec!["host:files".into()],
        props,
    }
}

fn status(message: &str) -> Vec<Command> {
    byo_vec! {
        @text status content={message}
        @button open ~disabled
        @button save ~disabled
        @text-field note ~disabled
    }
}

impl App {
    fn start(&self) -> Vec<Command> {
        byo_vec! {
            +app-window filepad title="Filepad" width=568 class="flex-col p-4 gap-3 h-[480px]" {
                +view bar class="flex-row gap-2 items-center" {
                    +text heading content="Filepad" class="text-xl font-bold flex-1"
                    +button open label="Open…"
                    +button save label="Save as…" primary
                }
                +text-field note multiline class="flex-1 w-full" label="Document" placeholder="Write a note or open a UTF-8 text file…"
                +text status content="Local only · UTF-8 · 8 MiB maximum" class="text-fg-muted"
            }
        }
    }

    fn update(&mut self, event: Command) -> Vec<Command> {
        match event {
            Command::Event {
                kind, id, props, ..
            } => match (kind.as_str(), id.as_ref()) {
                ("input", "note") => {
                    self.text = value(&props, "value").unwrap_or_default().to_owned();
                    self.dirty = true;
                    let size = format!("{} bytes · Unsaved", self.text.len());
                    byo_vec! { @text status content={size} }
                }
                ("press", "open") if self.dirty => byo_vec! {
                    +alert confirm title="Open a different file?" parent=filepad
                        text="Opening another file will replace your unsaved edits."
                        buttons="replace=Open anyway\ncancel=Go back" danger=replace
                },
                ("press", "confirm") if value(&props, "button") != Some("replace") => {
                    byo_vec! {-alert confirm}
                }
                ("press", "open" | "save" | "confirm") => {
                    let mut commands = byo_vec! {
                        @button open disabled
                        @button save disabled
                        @text-field note disabled value={self.text.as_str()}
                        @text status content="Choosing a file…"
                    };
                    if id == "confirm" {
                        commands.extend(byo_vec! { -alert confirm });
                    }
                    if id == "save" {
                        commands.extend(byo_vec! { +file-dialog output mode=save title="Save as" parent=filepad name="Note.txt" filters="Text:*.txt" });
                    } else {
                        commands.extend(byo_vec! { +file-dialog input mode=open parent=filepad filters="Text:*.txt *.md" });
                    }
                    commands
                }
                ("select" | "close", "input" | "output") => {
                    let mut commands = vec![Command::Destroy {
                        kind: "file-dialog".into(),
                        id: id.clone(),
                    }];
                    if let Some(path) = value(&props, "paths") {
                        if id == "input" {
                            self.reading = Some(path.into());
                            commands.push(request("read", 1, path.into(), None));
                        } else {
                            commands.push(request(
                                "write",
                                2,
                                path.into(),
                                Some(self.text.clone()),
                            ));
                        }
                    } else {
                        commands.extend(status(value(&props, "error").unwrap_or("Cancelled")));
                    }
                    commands
                }
                _ => vec![],
            },
            Command::Response {
                seq: seq @ (1 | 2),
                props,
                ..
            } => {
                let mut commands = if let Some(error) = value(&props, "error") {
                    status(&format!("File error · {error}"))
                } else if seq == 1 {
                    self.text = value(&props, "text").unwrap_or_default().to_owned();
                    self.dirty = false;
                    let mut commands = status(value(&props, "name").unwrap_or("Opened"));
                    commands.extend(byo_vec! { @text-field note value={self.text.as_str()} });
                    commands
                } else if value(&props, "download").is_some() {
                    status("Download requested")
                } else {
                    self.dirty = false;
                    status("Saved")
                };
                if let Some(path) = self.reading.take() {
                    commands.push(request("release", 3, path, None));
                }
                commands
            }
            _ => vec![],
        }
    }
}

fn main() {
    common::start();
}
