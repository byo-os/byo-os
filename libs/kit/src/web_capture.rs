//! A browser owns the device picker, recording controls and download. Keep
//! the live stream in the media view rather than copying it through stdout.
use crate::out::{SharedOut, val};
use crate::page::Page;

pub fn open(title: &str, source: &str) {
    let out = SharedOut::new(std::io::stdout());
    let mut page = Page::new(());
    page.put_with(
        "app-window",
        "window",
        &[val("title", title), val("class", "flex-col")],
        |p| {
            p.text("title", title, "text-xl font-bold");
            p.put("media-view", "capture", &[val("capture", source)]);
        },
    );
    page.send(&out);
    crate::input::read(|batch| {
        for cmd in batch {
            if let byo::Command::Event { kind, seq, .. } = cmd {
                out.batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "false")]));
            }
        }
    });
}
