//! Browser guest. Navigate with a real link, so the browser enforces its
//! origin policy and handles Back, redirects and sites that forbid framing.
use byo::Command;
use byo_kit::{
    out::{SharedOut, val},
    page::Page,
    props::get,
};
pub fn run(shortcut: bool) {
    let out = SharedOut::new(std::io::stdout());
    let mut page = Page::new(());
    let title = if shortcut { "Web App" } else { "Browser" };
    page.put_with(
        "app-window",
        "window",
        &[val("title", title), val("class", "flex-col")],
        |p| {
            p.text("title", title, "text-xl font-bold");
            p.put(
                "text-field",
                "address",
                &[
                    val("placeholder", "https://example.org"),
                    val("events", "input,change"),
                ],
            );
            p.put("web-view", "site", &[val("url", "")]);
            p.text(
                "hint",
                if shortcut {
                    "Drag the link to your bookmarks bar to save a shortcut."
                } else {
                    "Use the Back button in your browser to return."
                },
                "text-sm text-fg-muted",
            );
        },
    );
    page.send(&out);
    byo_kit::input::read(|batch| {
        for cmd in batch {
            if let Command::Event {
                kind,
                id,
                seq,
                props,
            } = cmd
            {
                let handled = id == "address" && matches!(kind.as_str(), "input" | "change");
                out.batch(|em| {
                    if handled {
                        let address = get(&props, "value").unwrap_or_default().trim();
                        let url = if address.is_empty() || address.contains("://") {
                            address.to_owned()
                        } else {
                            format!("https://{address}")
                        };
                        em.patch("web-view", "site", &[val("url", url)])?;
                    }
                    em.ack(kind.as_str(), seq, &[val("handled", handled.to_string())])
                });
            }
        }
    });
}
