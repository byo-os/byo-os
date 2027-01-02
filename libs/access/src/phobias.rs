//! What some people can't bear to see. They choose it in the settings, and then pictures and emoji of it are left out.
//! It is only about what we know: emoji, and what programs say about their own pictures.

/// Each has the name in the settings, its emoji, and English words that a description or a name of a file can have.
pub struct Phobia {
    pub id: &'static str,
    pub emoji: &'static [char],
    pub words: &'static [&'static str],
}

const fn one(id: &'static str, emoji: &'static [char], words: &'static [&'static str]) -> Phobia {
    Phobia { id, emoji, words }
}

pub const ALL: [Phobia; 12] = [
    one(
        "spiders",
        &['🕷', '🕸'],
        &["spider", "tarantula", "cobweb", "scorpion", "arachnid"],
    ),
    one(
        "insects",
        &[
            '🪳', '🐛', '🐜', '🪲', '🦗', '🦟', '🪰', '🪱', '🐝', '🐞', '🦂', '🦠',
        ],
        &[
            "cockroach",
            "roach",
            "beetle",
            "insect",
            "maggot",
            "worm",
            "centipede",
            "mosquito",
            "wasp",
        ],
    ),
    one(
        "snakes",
        &['🐍', '⚕', '⛎', '🐉', '🐲'],
        &["snake", "serpent", "cobra", "viper", "python snake"],
    ),
    one(
        "clowns",
        &['🤡', '🃏', '🎪'],
        &["clown", "jester", "harlequin", "joker"],
    ),
    one(
        "rodents",
        &['🐀', '🐁', '🐭', '🐹'],
        &["rat", "mouse animal", "rodent"],
    ),
    one(
        "birds",
        &[
            '🐦', '🐔', '🐓', '🐤', '🐥', '🐣', '🦅', '🦆', '🦉', '🦃', '🦜', '🦢', '🦩', '🦚',
            '🕊', '🐧', '🪿',
        ],
        &["bird", "pigeon", "crow", "raven", "seagull"],
    ),
    one(
        "dogs",
        &['🐕', '🐶', '🐩', '🦮', '🐺'],
        &["dog", "wolf", "hound"],
    ),
    one(
        "sharks",
        &['🦈', '🐙', '🦑', '🪼'],
        &["shark", "octopus", "jellyfish", "deep sea"],
    ),
    one(
        "blood",
        &['💉', '🩸', '🩹', '🔪', '🩻', '🦷', '🧟', '🧛'],
        &["blood", "needle", "syringe", "surgery", "wound"],
    ),
    one(
        "death",
        &['💀', '☠', '⚰', '⚱', '🪦', '👻', '🎃'],
        &["skull", "skeleton", "coffin", "grave", "corpse", "ghost"],
    ),
    one(
        "holes",
        &['🪸', '🧽', '🍯', '🪷'],
        &["honeycomb", "lotus pod", "coral", "sponge"],
    ),
    one(
        "heights",
        &['🧗', '🪂', '🎢', '🚡', '🚠', '🎡'],
        &["cliff", "skyscraper", "climbing", "rooftop"],
    ),
];

/// Those that someone has chosen: their names, with spaces or commas between them
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Avoided(Vec<&'static str>);

impl Avoided {
    pub fn parse(names: &str) -> Self {
        let has = |id: &str| names.split([' ', ',']).any(|n| n == id);
        Self(ALL.iter().map(|p| p.id).filter(|id| has(id)).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn all(&self) -> impl Iterator<Item = &'static Phobia> {
        ALL.iter().filter(|p| self.0.contains(&p.id))
    }

    pub fn has_emoji(&self, c: char) -> bool {
        !self.is_empty() && !c.is_ascii() && self.all().any(|p| p.emoji.contains(&c))
    }

    /// Whether a description of a picture, or the name of its file, is about one of them
    pub fn is_about(&self, text: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        if text.chars().any(|c| self.has_emoji(c)) {
            return true;
        }
        let words = text.to_lowercase();
        let words: Vec<&str> = words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let is_same = |word: &str, wanted: &str| {
            word == wanted
                || word
                    .strip_prefix(wanted)
                    .is_some_and(|rest| matches!(rest, "s" | "es"))
        };
        self.all().flat_map(|p| p.words).any(|wanted| {
            let wanted: Vec<&str> = wanted.split(' ').collect();
            words
                .windows(wanted.len())
                .any(|w| w.iter().zip(&wanted).all(|(a, b)| is_same(a, b)))
        })
    }

    /// The text with a plain square instead of each of these emoji. It has as many bytes as before, so that places in it
    /// stay right. `None` if there is nothing to do.
    pub fn clean(&self, text: &str) -> Option<String> {
        if self.is_empty() || text.is_ascii() || !text.chars().any(|c| self.has_emoji(c)) {
            return None;
        }
        // Three bytes, and four
        let instead = |c: char| {
            if c.len_utf8() == 3 {
                '▫'
            } else {
                '\u{1f533}'
            }
        };
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            out.push(if self.has_emoji(c) { instead(c) } else { c });
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_replaced_in_place() {
        let avoided = Avoided::parse("spiders clowns");
        let text = "a 🕷️ b 🤡 c 🐍 ☠";
        let clean = avoided.clean(text).unwrap();
        assert_eq!(clean.len(), text.len());
        assert!(!clean.contains('🕷') && !clean.contains('🤡') && clean.contains('🐍'));
        assert_eq!(avoided.clean("nothing 😀"), None);
        assert_eq!(Avoided::default().clean(text), None);
        let death = Avoided::parse("death").clean("☠!").unwrap();
        assert_eq!(death, "▫!");
    }

    #[test]
    fn descriptions() {
        let avoided = Avoided::parse("spiders,rodents");
        assert!(avoided.is_about("Two Spiders in a web"));
        assert!(avoided.is_about("big-tarantula_02.jpg"));
        assert!(avoided.is_about("a rat"));
        assert!(!avoided.is_about("the rate of a congratulation"));
        assert!(!avoided.is_about("click with the mouse"));
        assert!(!Avoided::parse("").is_about("spider"));
    }

    #[test]
    fn names_are_unique() {
        for (i, phobia) in ALL.iter().enumerate() {
            assert!(ALL[i + 1..].iter().all(|p| p.id != phobia.id));
            assert!(phobia.emoji.iter().all(|c| c.len_utf8() >= 3));
        }
    }
}
