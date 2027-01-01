//! What went wrong when a program was run, as something for people

use byo_kit::programs::Done;
use byo_kit::tr;

/// The line that says most of what went wrong
pub fn problem(done: &Done) -> String {
    let last = done.problem().unwrap_or(tr!("Unknown error"));
    let last = last.strip_prefix("Error: ").unwrap_or(last);
    byo_kit::page::cut(&crate::model::shown(last), 400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong() {
        let done = Done {
            errors: "warning: x\nError: no such container\n\n".into(),
            ..Done::default()
        };
        assert_eq!(problem(&done), "no such container");
    }
}
