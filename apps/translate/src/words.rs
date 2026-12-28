//! Languages, texts that are too long for one request, and phrases that people often need.

use byo_kit::language::LANGUAGES;

/// How much is translated at once. `byo-assistant` takes at most 20,000 characters, but shorter ones go better.
const PART: usize = 6_000;

/// `de` for `German`, and `zh` for `Simplified Chinese`
pub fn code_of(name: &str) -> Option<&'static str> {
    let is_it = |of: &str| name == of || name.split_whitespace().any(|word| word == of);
    let found = LANGUAGES.iter().find(|(_, of)| is_it(of));
    found.map(|(code, _)| *code)
}

pub fn name_of(code: &str) -> Option<&'static str> {
    let found = LANGUAGES.iter().find(|(c, _)| *c == code);
    found.map(|(_, name)| *name)
}

/// The languages to translate into: first those that are chosen in the settings
pub fn targets(preferred: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let preferred = preferred.lines().map(str::trim).filter(|l| !l.is_empty());
    for name in preferred.chain(LANGUAGES.iter().map(|(_, name)| *name)) {
        if !all.iter().any(|n| n == name) {
            all.push(name.to_owned());
        }
    }
    all
}

/// Parts of a text that aren't too long, which are the text again if one puts them together. They end between paragraphs, or else
/// between lines, sentences or words.
pub fn parts(text: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = text;
    while let Some((most, _)) = rest.char_indices().nth(PART) {
        let start = &rest[..most];
        let ends = ["\n\n", "\n", ". ", " "];
        let end = ends.iter().find_map(|e| Some(start.rfind(e)? + e.len()));
        let (part, after) = rest.split_at(end.unwrap_or(most));
        all.push(part);
        rest = after;
    }
    if !rest.is_empty() {
        all.push(rest);
    }
    all
}

/// In English, by what they are for
pub static PHRASES: [(&str, &[&str]); 6] = [
    (
        "Basics",
        &[
            "Hello.",
            "Goodbye.",
            "Please.",
            "Thank you very much.",
            "Excuse me.",
            "I’m sorry.",
            "I don’t understand.",
            "Do you speak English?",
            "Could you say that again more slowly, please?",
        ],
    ),
    (
        "Getting Around",
        &[
            "Where is the train station?",
            "How do I get to the airport?",
            "I’d like a ticket to the city center.",
            "When does the next bus leave?",
            "Please take me to this address.",
            "I’m lost. Can you help me?",
        ],
    ),
    (
        "Food and Drink",
        &[
            "A table for two, please.",
            "Could I see the menu, please?",
            "I’m allergic to nuts.",
            "I don’t eat meat.",
            "A glass of water, please.",
            "The check, please.",
        ],
    ),
    (
        "Shopping",
        &[
            "How much does this cost?",
            "Can I pay by card?",
            "Do you have this in a larger size?",
            "I’m just looking, thanks.",
        ],
    ),
    (
        "Staying Somewhere",
        &[
            "I have a reservation.",
            "Do you have a room for tonight?",
            "What time is breakfast?",
            "What is the Wi-Fi password?",
        ],
    ),
    (
        "Emergencies",
        &[
            "Help!",
            "Please call an ambulance.",
            "I need a doctor.",
            "Where is the nearest pharmacy?",
            "My bag was stolen.",
            "Please call the police.",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        assert_eq!(code_of("German"), Some("de"));
        assert_eq!(code_of("Simplified Chinese"), Some("zh"));
        assert_eq!(code_of("Klingon"), None);
        assert_eq!(name_of("de"), Some("German"));
        let all = targets("Simplified Chinese\n\nGerman");
        assert_eq!(all[..2], ["Simplified Chinese", "German"]);
        assert_eq!(all.iter().filter(|n| *n == "German").count(), 1);
        assert_eq!(all.len(), LANGUAGES.len() + 1);
    }

    #[test]
    fn long_texts() {
        assert!(parts("").is_empty());
        assert_eq!(parts("Hi"), ["Hi"]);
        let text = format!("{}\n\n{}\n\nEnd", "ä b. ".repeat(900), "c ".repeat(1000));
        let all = parts(&text);
        assert_eq!(all.concat(), text);
        assert_eq!(all.len(), 2);
        assert!(all[0].ends_with("\n\n") && all[1].starts_with("c "));
        let long = "x".repeat(PART * 2 + 1);
        let all = parts(&long);
        assert_eq!((all.len(), all.concat()), (3, long.clone()));
    }
}
