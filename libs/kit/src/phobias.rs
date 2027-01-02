//! What someone can't bear to see, for programs that show pictures of their own. People choose it in the settings, and it comes with the
//! `appearance` object, as `phobias="spiders clowns"`. The compositor takes care of emoji.
//!
//! `Avoided::is_about` takes what a picture is called, in English, or the name of its file.

pub use byo_access::phobias::{ALL, Avoided};

use byo::{Command, Prop};

use crate::props::get;

/// What this says about it, if it does: it is about the `appearance` object.
pub fn of(command: &Command) -> Option<Avoided> {
    match command {
        Command::Upsert { kind, props, .. } if kind == "appearance" => {
            Some(Avoided::parse(get(props, "phobias").unwrap_or_default()))
        }
        Command::Patch { kind, props, .. } if kind == "appearance" => {
            let prop = props.iter().find(|p| p.key() == "phobias")?;
            Some(match prop {
                Prop::Value { value, .. } => Avoided::parse(value),
                _ => Avoided::default(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_someone_has_chosen() {
        let of = |text: &str| super::of(&byo::parser::parse(text).unwrap()[0]);
        let some = of("+appearance a phobias=\"spiders clowns\"").unwrap();
        assert!(some.is_about("back-spider-2") && !some.is_about("castle"));
        assert!(of("@appearance a accent=red").is_none());
        assert!(of("@appearance a ~phobias").unwrap().is_empty());
        assert!(of("+view a phobias=dogs").is_none());
    }
}
