//! Small widgets that are programs of their own. Each is in one file, and `src/bin` has one line for it.

pub mod moon;
pub mod photo;
pub mod timer;
pub mod word;

#[cfg(test)]
mod tests {
    use byo::tree::ObjectTree;
    use byo_kit::widgets::{Ask, Provider, Size};

    /// What a widget draws in all sizes has to be something that the daemon takes.
    pub fn all_sizes(provider: &mut impl Provider, answers: &byo_kit::widgets::Answers) -> String {
        let mut all = String::new();
        for size in Size::ALL {
            let (columns, rows) = size.cells();
            let ask = Ask {
                size,
                width: columns as f64 * 74.0,
                height: rows as f64 * 74.0,
                now: 1_798_711_200,
                ..Ask::default()
            };
            let text = provider.draw(&ask, &ObjectTree::new(), answers).entries();
            byo_widgets::check(&text).unwrap_or_else(|e| panic!("{size:?}: {e}\n{text}"));
            all += &text;
        }
        all
    }
}
