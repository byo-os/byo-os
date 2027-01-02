//! What screen savers show that isn't in `byo-scenes`: the cards of Solitaire, emoji, and words in the language of people.

use std::sync::{Arc, LazyLock};

use byo_scenes::savers;

use crate::cards::{Card, art};
use crate::icons::{self, Picture};
use crate::localized::Domain;
use crate::pieces::{Files, Look};

/// `card:hearts-10` or `emoji:🥐`
fn draw(name: &str, height: u32) -> Option<Picture> {
    static CARDS: LazyLock<Files> = LazyLock::new(|| Files::find("cards"));
    let Some(card) = name.strip_prefix("card:") else {
        return name
            .starts_with("emoji:")
            .then(|| icons::by_name(name, height))?;
    };
    if !Card::all().any(|c| c.name() == card) {
        return None;
    }
    let own = || icons::decode(art::draw(card, Look::default())?.as_bytes(), height);
    CARDS.read(card, height).or_else(own)
}

/// Gives a saver all of it.
pub fn furnish(ask: &mut savers::Ask) {
    ask.pieces = Some(pieces());
    ask.words = Some(words());
    ask.writer = Some(crate::writer::writer());
}

fn words() -> savers::Words {
    Arc::new(|text, arguments, several| {
        let domain = Domain("byo-scenes");
        let (context, text) = match text.split_once('\u{4}') {
            Some((context, text)) => (Some(context), text),
            None => (None, text),
        };
        let arguments: Vec<_> = arguments
            .iter()
            .map(|(name, value)| (*name, value as &dyn std::fmt::Display))
            .collect();
        match several {
            Some((many, n)) => domain.count(context, (text, many), f64::from(n), &arguments),
            None => domain.say(context, text, &arguments),
        }
    })
}

/// For `Ask::pieces`
fn pieces() -> savers::Pieces {
    Arc::new(|name, height| {
        let picture = draw(name, height)?;
        Some((picture.width, picture.height, picture.rgba))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards() {
        let (wide, high, rgba) = pieces()("card:hearts-q", 96).unwrap();
        assert_eq!(high, 96);
        assert!((60..80).contains(&wide));
        assert_eq!(rgba.len() as u32, wide * high * 4);
        for name in ["card:back-waves", "card:../a", "a", "emoji:"] {
            assert!(draw(name, 20).is_none(), "{name}");
        }
    }
}
