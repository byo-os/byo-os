//! The application only sends BYO commands.
use byo::{Command, EventKind, byo_vec};

#[derive(Default)]
pub struct Tally {
    count: i32,
    step: i32,
}

impl Tally {
    pub fn start(&mut self) -> Vec<Command> {
        self.step = 1;
        byo_vec! {
            +app-window tally title="Tally" class="flex-col gap-4" {
                +view header class="flex-row" {
                    +text title content="Tally" class="text-xl font-bold text-left w-full"
                    +button reset label="Reset" disabled
                }
                +text count content="0" class="flex-1 text-8xl font-bold"
                +view actions class="flex-row gap-3" {
                    +button minus label="−" class="flex-1 text-3xl h-16"
                    +button plus label="+" class="flex-1 text-3xl h-16"
                }
                +view steps class="flex-row gap-1" {
                    +text hint content="Step" class="text-left w-full"
                    +button one label="1" selected
                    +button five label="5"
                    +button ten label="10"
                }
            }
        }
    }

    pub fn update(&mut self, event: Command) -> Vec<Command> {
        if matches!(&event, Command::Event {kind, id, ..} if kind.as_str() == "close" && id == "confirm")
        {
            return byo_vec! { -app-window confirm };
        }
        let Command::Event {
            kind: EventKind::Press,
            id,
            ..
        } = event
        else {
            return vec![];
        };
        match &*id {
            "plus" => self.count = self.count.saturating_add(self.step),
            "minus" => self.count = self.count.saturating_sub(self.step),
            "reset" => {
                return byo_vec! {
                    +app-window confirm parent=tally title="Reset count?" modal sheet fixed width=320 height=160 class="flex-col gap-3 p-4" {
                        +text question content="Reset the count to zero?"
                        +view choices class="flex-row gap-2" {
                            +button cancel label="Cancel" class="flex-1"
                            +button clear label="Reset count" class="flex-1"
                        }
                    }
                };
            }
            "cancel" => return byo_vec! { -app-window confirm },
            "clear" => self.count = 0,
            "one" | "five" | "ten" => {
                self.step = match &*id {
                    "one" => 1,
                    "five" => 5,
                    _ => 10,
                };
                return ["one", "five", "ten"]
                    .into_iter()
                    .map(|key| Command::Patch {
                        kind: "button".into(),
                        id: key.into(),
                        props: vec![if id == key {
                            byo::Prop::Boolean {
                                key: "selected".into(),
                            }
                        } else {
                            byo::Prop::Remove {
                                key: "selected".into(),
                            }
                        }],
                    })
                    .collect();
            }
            _ => return vec![],
        }
        let mut commands = byo_vec! { @text count content={self.count.to_string()} };
        if id == "clear" {
            commands.extend(byo_vec! { -app-window confirm });
        }
        commands.extend(if self.count == 0 {
            byo_vec! { @button reset disabled }
        } else {
            byo_vec! { @button reset ~disabled }
        });
        commands
    }
}
