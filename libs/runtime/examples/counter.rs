//! One headless interaction. Substitute the platform's preferred sizes and
//! button callback to drive the same application with real widgets.
use byo::{Command, EventKind, byo_vec, tree::PropValue};
use byo_runtime::{
    Runtime,
    layout::{self, Size},
};

#[derive(Default)]
struct Counter(u32);

impl Counter {
    fn start(&self) -> Vec<Command> {
        byo_vec! {
            +app-window main title="Counter" class="flex-col p-4 gap-2" {
                +text count content="0"
                +button add label="Add one"
            }
        }
    }

    fn update(&mut self, event: Command) -> Vec<Command> {
        match event {
            Command::Event {
                kind: EventKind::Press,
                id,
                ..
            } if id == "add" => {
                self.0 += 1;
                byo_vec! { @text count content={self.0.to_string()} }
            }
            _ => vec![],
        }
    }
}

fn main() -> Result<(), layout::TaffyError> {
    let mut app = Counter::default();
    let mut host = Runtime::default();
    host.apply(&app.start());
    let viewport = Size {
        width: 240.0,
        height: 120.0,
    };
    let boxes = layout::compute(host.tree(), "main", viewport, |node, _, _| {
        let height = if node.kind.as_type() == Some("button") {
            32.0
        } else {
            20.0
        };
        Size {
            width: 80.0,
            height,
        }
    })?;
    for id in ["count", "add"] {
        let rect = boxes[id];
        println!("{id} at {:?}, size {:?}", rect.location, rect.size);
    }

    let event = host.event("add", EventKind::Press, vec![]).unwrap();
    let changes = host.apply(&app.update(event));
    assert_eq!(changes.changed, ["count"]);
    let label = host.tree().get(&"count".into()).unwrap();
    assert_eq!(label.props["content"], PropValue::Str("1".into()));
    println!("Pressed add. Only count changed, from 0 to 1.");
    Ok(())
}
