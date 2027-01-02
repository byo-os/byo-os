//! What screen savers show that isn't in `byo-scenes`: the cards of Solitaire, and emoji.

use std::sync::{Arc, LazyLock};

use byo_scenes::savers;

use crate::cards::{Card, art};
use crate::icons::{self, Picture};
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

/// For `Ask::pieces`
pub fn pieces() -> savers::Pieces {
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
