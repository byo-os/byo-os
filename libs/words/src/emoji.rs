//! Emoji for words that people write, as the names and keywords of Unicode say. Whoever has those gives them.

/// The ones for a word, from lines such as `😀\tgrinning face smile`. Names that are only that word come first.
pub fn emoji_for<'a>(data: &'a str, word: &str, count: usize) -> Vec<&'a str> {
    let word = word.to_lowercase();
    if word.chars().count() < 2 {
        return Vec::new();
    }
    let mut found: Vec<(usize, &str)> = Vec::new();
    for line in data.lines() {
        let Some((emoji, words)) = line.split_once('\t') else {
            continue;
        };
        let words: Vec<&str> = words.split(' ').collect();
        if let Some(at) = words.iter().position(|w| *w == word) {
            found.push((at * 4 + words.len(), emoji));
        }
    }
    found.sort_by_key(|(far, _)| *far);
    found
        .into_iter()
        .take(count)
        .map(|(_, emoji)| emoji)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_name_first() {
        let data = "🐶\tdog face pet\n🐕\tdog pet\n🌭\thot dog sausage\n❤️\tred heart love";
        assert_eq!(emoji_for(data, "Dog", 2), ["🐕", "🐶"]);
        assert_eq!(emoji_for(data, "love", 2), ["❤️"]);
        assert!(emoji_for(data, "a", 2).is_empty());
    }
}
