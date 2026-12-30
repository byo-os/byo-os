//! One interactive specimen for comparing host controls. No printer required.
use byo::{Command, Prop, byo_vec};

const PAPER: &str = "a4=A4\nletter=Letter\na5=A5";
const QUALITY: &str = "draft=Draft\nnormal=Normal\nbest=Best";
const INK: &str = "color=Color\nmono=Grayscale";

pub struct App {
    name: String,
    paper: String,
    quality: String,
    ink: String,
    copies: u32,
    scale: u32,
    duplex: bool,
    cover: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            name: "Coastal field guide".into(),
            paper: "a4".into(),
            quality: "normal".into(),
            ink: "color".into(),
            copies: 4,
            scale: 90,
            duplex: true,
            cover: false,
        }
    }
}

impl App {
    pub fn start(&self) -> Vec<Command> {
        let mut commands = byo_vec! {
            +app-window gallery title="Control gallery" width=464 height=640 class="flex-col gap-4 p-6" {
                +view heading class="flex-col gap-1" {
                    +text category class="text-xs text-left font-bold text-accent" content="CONTROL GALLERY"
                    +text title class="text-3xl font-bold text-left" content="Print settings"
                    +text description class="text-left text-fg-muted" content="12 pages  ·  48 sheets in the tray"
                }
                +text-field job label="Document name" placeholder="Document name"
                +view paper-row class="flex-row items-center gap-3" {
                    +text paper-label class="text-left flex-1" content="Paper size"
                    +select paper label="Paper size" options={PAPER} class="w-36"
                }
                +view quality-row class="flex-col gap-2" {
                    +text quality-label class="text-left" content="Quality"
                    +segmented quality label="Quality" options={QUALITY} class="w-full"
                }
                +radio-group ink label="Ink" options={INK} inline
                +view count-row class="flex-row items-center gap-3" {
                    +text copies-label class="text-left flex-1" content="Copies"
                    +stepper copies label="Copies" min=1 max=8 step=1 class="w-36"
                }
                +view finishing class="flex-row items-center gap-4" {
                    +switch duplex label="Two-sided" class="flex-1"
                    +checkbox cover label="Cover sheet"
                }
                +view scaling class="flex-row items-center gap-3" {
                    +text scale-label class="text-left" content="Scale"
                    +slider scaling-value label="Scale" min=50 max=100 step=5 class="flex-1"
                    +text percent class="text-right w-12"
                }
                +view usage class="flex-col gap-2" {
                    +text sheets class="text-left font-bold"
                    +progress-bar tray max=48
                }
                +view actions class="flex-row gap-3" {
                    +button reset label="Reset"
                    +button review label="Review settings" primary class="flex-1"
                }
            }
        };
        commands.extend(self.values());
        commands
    }

    fn sheets(&self) -> u32 {
        self.copies * (if self.duplex { 6 } else { 12 } + u32::from(self.cover))
    }

    fn values(&self) -> Vec<Command> {
        let needed = self.sheets();
        let message = if needed > 48 {
            match needed - 48 {
                1 => "Add 1 more sheet".into(),
                n => format!("Add {n} more sheets"),
            }
        } else {
            format!("{needed} of 48 sheets needed")
        };
        let mut out = byo_vec! {
            @text-field job value={self.name.as_str()}
            @select paper value={self.paper.as_str()}
            @segmented quality value={self.quality.as_str()}
            @radio-group ink value={self.ink.as_str()}
            @stepper copies value={self.copies.to_string()}
            @switch duplex checked={self.duplex.to_string()}
            @checkbox cover checked={self.cover.to_string()}
            @slider scaling-value value={self.scale.to_string()}
            @text percent content={format!("{}%",self.scale)}
            @text sheets content={message}
            @progress-bar tray value={needed.min(48).to_string()}
        };
        out.extend(if needed > 48 || self.name.trim().is_empty() {
            byo_vec! { @button review disabled }
        } else {
            byo_vec! { @button review ~disabled }
        });
        out
    }

    fn review(&self) -> Vec<Command> {
        let copies = if self.copies == 1 {
            "1 copy".into()
        } else {
            format!("{} copies", self.copies)
        };
        let summary = format!(
            "{copies}  ·  {} sheets  ·  {}% scale",
            self.sheets(),
            self.scale
        );
        let options = format!(
            "{}  ·  {}  ·  {}",
            self.paper.to_uppercase(),
            self.quality,
            if self.ink == "mono" {
                "grayscale"
            } else {
                "color"
            }
        );
        let sides = match (self.duplex, self.cover) {
            (true, true) => "Two-sided with cover",
            (true, false) => "Two-sided",
            (false, true) => "One-sided with cover",
            (false, false) => "One-sided",
        };
        byo_vec! {
            +app-window preview title="Review settings" parent=gallery modal width=340 height=242 class="flex-col gap-3 p-5" {
                +text document content={self.name.as_str()} class="text-xl font-bold truncate"
                +text summary content={summary}
                +text choices content={options}
                +text sides content={sides}
                +button done label="Done" primary
            }
        }
    }

    pub fn update(&mut self, event: Command) -> Vec<Command> {
        let Command::Event {
            kind, id, props, ..
        } = event
        else {
            return vec![];
        };
        let prop = |name: &str| {
            props
                .iter()
                .find_map(|p| match p {
                    Prop::Value { key, value } if key == name => Some(value.as_ref()),
                    _ => None,
                })
                .unwrap_or_default()
        };
        let value = prop("value");
        match (kind.as_str(), id.as_ref()) {
            ("press", "done") | ("close", "preview") => return byo_vec! {-app-window preview},
            ("press", "review") if self.sheets() <= 48 && !self.name.trim().is_empty() => {
                return self.review();
            }
            ("press", "reset") => *self = Self::default(),
            ("input" | "change", "job") => self.name = value.into(),
            ("change", "copies") => self.copies = value.parse().unwrap_or(self.copies).clamp(1, 8),
            ("input" | "change", "scaling-value") => {
                self.scale = value.parse().unwrap_or(self.scale).clamp(50, 100)
            }
            ("change", "duplex") => self.duplex = prop("checked") == "true",
            ("change", "cover") => self.cover = prop("checked") == "true",
            ("change", "quality") => self.quality = value.into(),
            ("change", "ink") => self.ink = value.into(),
            ("change", "paper") => self.paper = value.into(),
            _ => return vec![],
        }
        self.values()
    }
}
