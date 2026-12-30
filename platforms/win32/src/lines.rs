//! Protocol-only log viewer. The generated fixture never allocates 100,000 strings.
use byo::{Command, Prop, RequestKind, byo_vec};
use std::ops::Range;

#[derive(Default)]
pub struct App {
    source: Option<String>,
    offsets: Vec<usize>,
    visible: Range<usize>,
    opening: String,
}
fn field<'a>(props: &'a [Prop], name: &str) -> &'a str {
    props
        .iter()
        .find_map(|p| match p {
            Prop::Value { key, value } if key == name => Some(value.as_ref()),
            _ => None,
        })
        .unwrap_or_default()
}
fn request(method: &str, seq: u64, path: &str, content: Option<String>) -> Command {
    let mut props = vec![Prop::val("path", path.to_owned())];
    if let Some(data) = content {
        props.push(Prop::val("text", data));
    }
    Command::Request {
        kind: RequestKind::from_wire(method),
        targets: vec!["host:files".into()],
        seq,
        props,
    }
}
impl App {
    pub fn start(&self) -> Vec<Command> {
        byo_vec! {
            +app-window lines title="Lines" width=690 height=560 class="flex-col gap-3 p-5" {
                +view header class="flex-row gap-2 items-center"{
                    +text title content="Lines" class="text-left text-3xl font-bold flex-1"
                    +button open label="Open…"
                    +button save label="Save copy…"
                }
                +text file content="Sample log   ·   100,000 lines" class="text-left font-bold"
                +view track class="h-2 w-full" background-color="#d1dbe8"{
                    +layer mark class="absolute" left="0%" top="0%" width="0%" height="100%" background-color="#2161c9" transition="width 220ms ease-out"
                }
                +list-view rows count=100000 class="flex-1 min-h-0" row-height=32 selection=single
                +text status content="Select a line to see its position." class="text-left"
            }
        }
    }
    fn count(&self) -> usize {
        if self.source.is_none() {
            100000
        } else {
            self.offsets.len()
        }
    }
    fn line(&self, index: usize) -> String {
        if let Some(text) = &self.source {
            return text
                [self.offsets[index]..self.offsets.get(index + 1).copied().unwrap_or(text.len())]
                .trim_end_matches(['\r', '\n'])
                .to_owned();
        }
        let site = ["Fern Cove", "Sunset Ridge", "Sand Dunes", "North Cape"][index % 4];
        format!(
            "{:02}:{:02}:{:02}      {site:<20}     Wind   {} km/h",
            index / 3600 % 24,
            index / 60 % 60,
            index % 60,
            7 + index * 13 % 29
        )
    }
    fn show(&mut self, range: Range<usize>) -> Vec<Command> {
        let mut out = vec![];
        for i in self.visible.clone() {
            out.push(Command::Destroy {
                kind: "list-item".into(),
                id: format!("line-{i}").into(),
            });
        }
        self.visible = range.clone();
        out.extend(byo_vec! {@list-view rows});
        out.push(Command::Push { slot: None });
        for i in range {
            let label = format!("{:>6}      {}", i + 1, self.line(i));
            out.push(Command::Upsert {
                kind: "list-item".into(),
                id: format!("line-{i}").into(),
                props: vec![Prop::val("index", i.to_string()), Prop::val("label", label)],
            });
        }
        out.push(Command::Pop);
        out
    }
    fn move_to(&mut self, index: usize) -> Vec<Command> {
        let percent = 100. * (index + 1) as f64 / self.count().max(1) as f64;
        let status = format!(
            "Line {} of {}    ·    {:.1}%",
            index + 1,
            self.count(),
            percent
        );
        byo_vec! {@list-view rows selected={index.to_string()} @layer mark width={format!("{percent}%")} @text status content={status}}
    }
    pub fn update(&mut self, command: Command) -> Vec<Command> {
        match command {
            Command::Event {
                kind, id, props, ..
            } => {
                let num = |key| field(&props, key).parse::<usize>().unwrap_or_default();
                match (kind.as_str(), id.as_ref()) {
                    ("range", "rows") => {
                        self.show(num("first")..num("last").saturating_add(1).min(self.count()))
                    }
                    ("select", "rows") => self.move_to(num("current")),
                    ("open", "rows") => self.move_to(num("index")),
                    ("press", "open") => {
                        byo_vec! {+file-dialog input mode=open parent=lines title="Open text file" filters="Text:*.txt *.log *.md"}
                    }
                    ("press", "save") => {
                        byo_vec! {+file-dialog output mode=save parent=lines title="Save a copy" name="Lines.txt" filters="Text:*.txt"}
                    }
                    ("select" | "close", "input" | "output") => {
                        let mut out = vec![Command::Destroy {
                            kind: "file-dialog".into(),
                            id: id.clone(),
                        }];
                        let path = field(&props, "paths");
                        if path.is_empty() {
                            let error = field(&props, "error");
                            let status = if error.is_empty() { "Cancelled" } else { error };
                            out.extend(byo_vec! {@text status content={status}});
                        } else if id == "input" {
                            self.opening = path.into();
                            out.push(request("read", 1, path, None));
                        } else {
                            let data = self.source.clone().unwrap_or_else(|| {
                                (0..self.count()).map(|i| self.line(i) + "\r\n").collect()
                            });
                            out.push(request("write", 2, path, Some(data)));
                        }
                        out
                    }
                    _ => vec![],
                }
            }
            Command::Response {
                seq: seq @ (1 | 2),
                props,
                ..
            } => {
                let mut out = vec![];
                if seq == 1 {
                    out.push(request("release", 3, &self.opening, None));
                }
                let error = field(&props, "error");
                if !error.is_empty() {
                    out.extend(byo_vec! {@text status content={format!("File error · {error}")}});
                } else if seq == 2 {
                    out.extend(byo_vec! {@text status content="Copy saved"});
                } else {
                    let data = field(&props, "text");
                    self.offsets = data
                        .split_inclusive('\n')
                        .scan(0, |start, line| {
                            let i = *start;
                            *start += line.len();
                            Some(i)
                        })
                        .collect();
                    self.source = Some(data.into());
                    let count = self.count();
                    let file = format!("{}   ·   {count} lines", field(&props, "name"));
                    // A replacement with the same row count keeps its native scroll
                    // position and may not trigger another range request.
                    out.extend(
                        self.show(self.visible.start.min(count)..self.visible.end.min(count)),
                    );
                    out.extend(byo_vec!{@text file content={file} @list-view rows count={count.to_string()} selected="" @layer mark width="0%" @text status content="Select a line to see its position."});
                }
                out
            }
            _ => vec![],
        }
    }
}
