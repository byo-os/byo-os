//! Sets of indexes as `list-view` and `grid-view` write them in `selected`, such as `0-4 7`.

/// The first and last of each range, as they are written. What isn't one is left out.
pub fn pairs(text: &str) -> impl Iterator<Item = (usize, usize)> {
    let parts = text.split(|c: char| c == ',' || c.is_whitespace());
    parts.filter_map(|part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        Some((first.parse().ok()?, last.parse().ok()?))
    })
}

/// All indexes of `0-4 7` or `all`, if there are `count` items
pub fn read(text: &str, count: usize) -> Vec<usize> {
    if text.trim() == "all" {
        return (0..count).collect();
    }
    let all = pairs(text).flat_map(|(first, last)| first..last.saturating_add(1).min(count));
    all.collect()
}

/// The other way around. They have to be in order.
pub fn show<'a>(all: impl IntoIterator<Item = &'a usize>) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in all {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == *index => *last = *index,
            _ => ranges.push((*index, *index)),
        }
    }
    let show = |(first, last): &(usize, usize)| match first == last {
        true => first.to_string(),
        false => format!("{first}-{last}"),
    };
    ranges.iter().map(show).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading() {
        assert_eq!(read("0-2 7", 9), [0, 1, 2, 7]);
        assert_eq!(read("0-1,4", 9), [0, 1, 4]);
        assert_eq!(read("all", 2), [0, 1]);
        assert_eq!(read("5-99999999999", 7), [5, 6]);
        assert_eq!(read("x 3-1 -2 7", 5), [0usize; 0]);
        assert_eq!(read("", 7), [0usize; 0]);
        assert_eq!(read("3", 0), [0usize; 0]);
        assert_eq!(read(&format!("0-{}", usize::MAX), 2), [0, 1]);
    }

    #[test]
    fn showing() {
        assert_eq!(show(&[0, 1, 2, 7]), "0-2 7");
        assert_eq!(show(&[3]), "3");
        assert_eq!(show(&[]), "");
        let set = std::collections::BTreeSet::from([8, 9, 1]);
        assert_eq!(show(&set), "1 8-9");
    }
}
