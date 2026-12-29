//! The application only sends BYO commands. All DOM work is in the host.
use byo::{Command, EventKind, byo_vec};
use byo_web::Web;
use std::cell::RefCell;

#[derive(Default)]
struct Tally {
    count: i32,
    step: i32,
}

impl Tally {
    fn start(&mut self) -> Vec<Command> {
        self.step = 1;
        byo_vec! {
            +app-window tally title="Tally" class="flex-col" {
                +view header class="flex-row" {
                    +text title content="Tally"
                    +button reset label="Reset" disabled
                }
                +text count content="0"
                +view actions class="flex-row gap-3" {
                    +button minus label="−" class="flex-1"
                    +button plus label="+" class="flex-1"
                }
                +view steps class="flex-row gap-1" {
                    +text hint content="Step"
                    +button one label="1" selected
                    +button five label="5"
                    +button ten label="10"
                }
            }
        }
    }

    fn update(&mut self, event: Command) -> Vec<Command> {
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
            "reset" => self.count = 0,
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
        commands.extend(if self.count == 0 {
            byo_vec! { @button reset disabled }
        } else {
            byo_vec! { @button reset ~disabled }
        });
        commands
    }
}

thread_local! {
    static APP: RefCell<(Tally, Web)> = RefCell::default();
}

fn dispatch(handle: Option<u32>) {
    let batch = APP.with_borrow_mut(|(app, web)| {
        let commands = match handle {
            None => app.start(),
            Some(key) => app.update(web.press(key)?),
        };
        Some(web.apply(&commands))
    });
    if let Some(batch) = batch {
        #[cfg(target_arch = "wasm32")]
        byo_web::render(&batch);
        #[cfg(not(target_arch = "wasm32"))]
        println!("{batch}");
    }
}

// SAFETY: this example owns the single press export of its WASM module.
#[unsafe(no_mangle)]
pub extern "C" fn press(handle: u32) {
    dispatch(Some(handle));
}

fn main() {
    dispatch(None);
}
