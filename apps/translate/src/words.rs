//! Languages, texts that are too long for one request, and phrases that people often need.

use byo_kit::language::{self, LANGUAGES};
use byo_kit::{tr_later, tr_now};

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

/// A name such as `German` for people. The names in English are what `byo-assistant` gets, and what we save.
pub fn shown(name: &str) -> String {
    let found = LANGUAGES.iter().find(|(_, of)| *of == name);
    found.map_or_else(|| name.to_owned(), |(code, _)| language::shown(code))
}

/// One of the phrases in the language of whoever uses this, if there is a translation, and which language that is
pub fn phrase(phrase: &'static str) -> (&'static str, &'static str) {
    let text = tr_now!(phrase);
    let own = name_of(&language::main_part(&byo_kit::localized::code()));
    match own.filter(|_| text != phrase) {
        Some(own) => (text, own),
        None => (phrase, "English"),
    }
}

/// By what they are for. People translate them from their own language into another one.
pub static PHRASES: [(&str, &[&str]); 6] = [
    (
        tr_later!("phrases", "Basics"),
        &[
            tr_later!("Hello."),
            tr_later!("Goodbye."),
            tr_later!("Please."),
            tr_later!("Thank you very much."),
            tr_later!("Excuse me."),
            tr_later!("I’m sorry."),
            tr_later!("I don’t understand."),
            // Translators: Use your own language instead of English.
            tr_later!("Do you speak English?"),
            tr_later!("Could you say that again more slowly, please?"),
        ],
    ),
    (
        tr_later!("Getting Around"),
        &[
            tr_later!("Where is the train station?"),
            tr_later!("How do I get to the airport?"),
            tr_later!("I’d like a ticket to the city center."),
            tr_later!("When does the next bus leave?"),
            tr_later!("Please take me to this address."),
            tr_later!("I’m lost. Can you help me?"),
        ],
    ),
    (
        tr_later!("Food and Drink"),
        &[
            tr_later!("A table for two, please."),
            tr_later!("Could I see the menu, please?"),
            tr_later!("I’m allergic to nuts."),
            tr_later!("I don’t eat meat."),
            tr_later!("A glass of water, please."),
            tr_later!("The check, please."),
        ],
    ),
    (
        tr_later!("Shopping"),
        &[
            tr_later!("How much does this cost?"),
            tr_later!("Can I pay by card?"),
            tr_later!("Do you have this in a larger size?"),
            tr_later!("I’m just looking, thanks."),
        ],
    ),
    (
        tr_later!("Staying Somewhere"),
        &[
            tr_later!("I have a reservation."),
            tr_later!("Do you have a room for tonight?"),
            tr_later!("What time is breakfast?"),
            tr_later!("What is the Wi-Fi password?"),
        ],
    ),
    (
        tr_later!("Emergencies"),
        &[
            tr_later!("Help!"),
            tr_later!("Please call an ambulance."),
            tr_later!("I need a doctor."),
            tr_later!("Where is the nearest pharmacy?"),
            tr_later!("My bag was stolen."),
            tr_later!("Please call the police."),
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
