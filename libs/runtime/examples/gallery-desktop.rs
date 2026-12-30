//! BYO desktop client for the same gallery the platform adapters host.
#[path = "../../../examples/gallery/mod.rs"]
mod gallery;

use byo::{Command, Prop, emitter::Emitter};
use byo_runtime::Frames;
use std::io::{self, Read};

fn main() -> io::Result<()> {
    let mut app = gallery::App::default();
    let mut output = Emitter::new(io::stdout().lock());
    output.frame(|em| em.commands(&app.start()))?;
    let mut frames = Frames::default();
    let mut buf = [0; 8192];
    let mut input = io::stdin().lock();
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        let mut events = vec![];
        frames.feed(&buf[..n], |result| {
            if let Ok(commands) = result {
                events.extend(commands);
            }
        });
        for command in events {
            let Command::Event { kind, seq, id, .. } = &command else {
                continue;
            };
            let quit = kind.as_str() == "quit" || (kind.as_str() == "close" && id == "gallery");
            let (name, seq) = (kind.as_str().to_owned(), *seq);
            let delta = app.update(command);
            output.frame(|em| {
                em.commands(&delta)?;
                em.ack(
                    &name,
                    seq,
                    &[Prop::val(
                        "handled",
                        (quit || !delta.is_empty()).to_string(),
                    )],
                )
            })?;
            if quit {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::tree::PropValue;
    use byo_runtime::{Action, Runtime};

    #[test]
    fn changing_paper_usage_and_reviewing_settings() {
        let mut app = gallery::App::default();
        let mut runtime = Runtime::default();
        runtime.apply(&app.start());
        let mut send = |runtime: &mut Runtime, id: &str, action: Action| {
            let event = runtime.control(id, action).unwrap();
            runtime.apply(&app.update(event));
        };
        send(&mut runtime, "copies", Action::Change("5".into()));
        send(&mut runtime, "duplex", Action::Change("false".into()));
        assert!(runtime.control("review", Action::Press).is_none());
        send(&mut runtime, "duplex", Action::Change("true".into()));
        send(&mut runtime, "cover", Action::Change("true".into()));
        send(&mut runtime, "quality", Action::Change("best".into()));
        send(&mut runtime, "paper", Action::Change("a5".into()));
        send(&mut runtime, "ink", Action::Change("mono".into()));
        send(&mut runtime, "review", Action::Press);
        let text = |id: &str| runtime.tree().get(&id.into()).unwrap().props["content"].clone();
        assert_eq!(
            text("sheets"),
            PropValue::Str("35 of 48 sheets needed".into())
        );
        assert_eq!(
            text("choices"),
            PropValue::Str("A5  ·  best  ·  grayscale".into())
        );
        send(&mut runtime, "preview", Action::Close);
        assert!(runtime.tree().get(&"preview".into()).is_none());
        send(&mut runtime, "reset", Action::Press);
        assert_eq!(
            runtime.tree().get(&"tray".into()).unwrap().props["value"],
            PropValue::Str("24".into())
        );
    }
}
