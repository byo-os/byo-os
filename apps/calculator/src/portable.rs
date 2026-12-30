//! A small window for the same calculator and key definitions as the desktop.
use crate::{
    calculator::{Calculator, Mode},
    format::Style,
    keys::{self, Kind},
    word::Base,
};
use byo::{Command, Prop, byo_vec};

pub struct App {
    calc: Calculator,
    expression: String,
    size: u32,
}

impl Default for App {
    fn default() -> Self {
        Self {
            calc: Calculator::new(Style::default()),
            expression: String::new(),
            size: 48,
        }
    }
}

impl App {
    pub fn start(&self) -> Vec<Command> {
        let mut out = byo_vec! {
            +app-window calculator title="Calculator" width=440 height=610 class="flex-col gap-3" {
                +toolbar tools window=calculator class="flex-row gap-2" {
                    +menu modes label="Basic" {
                        +menu-item regular label="Basic"
                        +menu-item scientific label="Scientific"
                        +menu-item programmer label="Programmer"
                    }
                    +toolbar-space space flexible
                    +button settings label="Display"
                }
                +view entry class="flex-row gap-2" {
                    +text-field expression label="Expression" placeholder="Enter an expression" events="input,change" class="flex-1"
                    +button evaluate label="Calculate"
                }
                +view screen class="flex-col gap-1" {
                    +text above content="" class="text-right"
                    +text result content="0" class="text-right font-bold" font-size=48
                }
                +view pad class="flex-col flex-1 gap-2"
            }
        };
        out.extend(self.pad());
        out
    }

    fn pad(&self) -> Vec<Command> {
        let calc = &self.calc;
        let mut out = byo_vec! { @view pad };
        out.push(Command::Push { slot: None });
        for (index, row) in keys::of(calc.mode).iter().enumerate() {
            out.push(Command::Upsert {
                kind: "view".into(),
                id: format!("row-{index}").into(),
                props: vec![Prop::val("class", "flex-row gap-2 flex-1")],
            });
            out.push(Command::Push { slot: None });
            for &key in *row {
                let mut props = vec![
                    Prop::val("label", keys::label(calc, key)),
                    Prop::val("class", "flex-1"),
                ];
                if keys::is_disabled(calc, key) {
                    props.push(Prop::flag("disabled"));
                }
                if key.2 == Kind::Operator {
                    props.push(Prop::flag("primary"));
                }
                out.push(Command::Upsert {
                    kind: "button".into(),
                    id: format!("key-{}", key.0).into(),
                    props,
                });
            }
            out.push(Command::Pop);
        }
        out.push(Command::Pop);
        out
    }

    pub fn update(&mut self, event: Command) -> Vec<Command> {
        let Command::Event {
            kind, id, props, ..
        } = event
        else {
            return vec![];
        };
        let value = |name: &str| {
            props
                .iter()
                .find_map(|p| match p {
                    Prop::Value { key, value } if key == name => Some(value.as_ref()),
                    _ => None,
                })
                .unwrap_or("")
        };
        let mut out = vec![];
        match (kind.as_str(), &*id) {
            ("activate", mode) => {
                let Some(mode) = Mode::by_name(mode) else {
                    return vec![];
                };
                self.calc.set_mode(mode);
                if mode == Mode::Programmer {
                    self.calc.set_base(Base::Hexadecimal);
                }
                let label = if mode == Mode::Programmer {
                    "Programmer · HEX"
                } else {
                    mode.label()
                };
                out.extend(byo_vec! {
                    @menu modes label={label}
                    -view pad
                    @app-window calculator { +view pad class="flex-col flex-1 gap-2" }
                });
            }
            ("press", "settings") => {
                let checked = self.calc.style.group.is_some().to_string();
                return byo_vec! {
                    +app-window options parent=calculator modal sheet title="Display" width=320 height=218 class="flex-col gap-3 p-4" {
                        +text caption content="Result size"
                        +slider size min=24 max=64 step=4 value={self.size.to_string()} label="Result size"
                        +checkbox grouping label="Group thousands" checked={checked}
                        +button done label="Done"
                    }
                };
            }
            ("close", "options") | ("press", "done") => return byo_vec! { -app-window options },
            ("change", "grouping") => {
                self.calc.style.group = (value("checked") == "true").then_some(',');
                out.extend(byo_vec! { @checkbox grouping checked={self.calc.style.group.is_some().to_string()} });
            }
            ("input" | "change", "size") => {
                if let Ok(n) = value("value").parse::<u32>() {
                    self.size = n.clamp(24, 64);
                }
            }
            ("input" | "change", "expression") => {
                self.expression = value("value").into();
                if !props
                    .iter()
                    .any(|p| matches!(p,Prop::Boolean {key} if key=="entered"))
                {
                    return byo_vec! { @text-field expression value={self.expression.clone()} };
                }
                return self.evaluate();
            }
            ("press", "evaluate") => return self.evaluate(),
            ("press", key) if key.starts_with("key-") => {
                self.calc.press(&key[4..]);
            }
            _ => return vec![],
        }
        out.extend(self.display());
        out
    }

    fn evaluate(&mut self) -> Vec<Command> {
        if !self.calc.replace_expression(self.expression.trim()) {
            return byo_vec! { @text above content="Check the expression" };
        }
        self.calc.press("equals");
        self.expression.clear();
        let mut out = byo_vec! { @text-field expression value="" };
        out.extend(self.display());
        out
    }

    fn display(&self) -> Vec<Command> {
        let display = self.calc.display();
        let mut out = byo_vec! {
            @text above content={display.above}
            @text result content={display.main} font-size={self.size.to_string()}
        };
        out.extend(self.pad());
        out
    }
}
