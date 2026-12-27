//! Orders that people choose, such as those of the icons in the menu bar and the dock: how the others make space while
//! someone drags one of them, and what is kept of it.

/// How far the pointer moves until something is dragged
pub const FAR: f64 = 5.0;

/// The order that someone has chosen, with what it doesn't have. Those come after the one that is before them in the
/// `usual` order. What is chosen but isn't there now stays, so that it has its place when it is back.
pub fn merged(chosen: &[String], usual: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in chosen {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    let mut last: Option<&String> = None;
    for name in usual {
        if !all.contains(name) {
            let before = last.and_then(|l| all.iter().position(|a| a == l));
            all.insert(before.map_or(0, |at| at + 1), name.clone());
        }
        last = Some(name);
    }
    all
}

/// Put something right before or after something else.
pub fn put(all: &mut Vec<String>, name: &str, next_to: &str, is_after: bool) {
    if name == next_to || !all.iter().any(|a| a == next_to) {
        return;
    }
    all.retain(|a| a != name);
    let at = all.iter().position(|a| a == next_to).unwrap_or(all.len());
    all.insert(at + usize::from(is_after), name.to_owned());
}

/// Put something where it is in the new order of those that are `shown`. The others stay.
pub fn follow(all: &mut Vec<String>, name: &str, shown: &[String]) {
    let Some(at) = shown.iter().position(|n| n == name) else {
        return;
    };
    match at.checked_sub(1) {
        Some(before) => put(all, name, &shown[before], true),
        None if shown.len() > 1 => put(all, name, &shown[1], false),
        None => {}
    }
}

/// How far each thing in a row moves if that in the place `from` goes to the place `to`. `lengths` are how much space
/// they take, with that between them.
pub fn shifts(lengths: &[f64], from: usize, to: usize) -> Vec<f64> {
    let own = lengths[from];
    let shift = |(at, _): (usize, &f64)| match at {
        at if at == from && to > from => lengths[from + 1..=to].iter().sum::<f64>(),
        at if at == from => -lengths[to..from].iter().sum::<f64>(),
        at if from < at && at <= to => -own,
        at if to <= at && at < from => own,
        _ => 0.0,
    };
    let all = lengths.iter().enumerate().map(shift);
    // Not -0, which is written like that
    all.map(|shift: f64| shift + 0.0).collect()
}

/// The place that something goes to that was moved `by` this much, out of those that it can have
pub fn nearest(
    lengths: &[f64],
    from: usize,
    by: f64,
    places: impl IntoIterator<Item = usize>,
) -> usize {
    let far = |to: &usize| (shifts(lengths, from, *to)[from] - by).abs();
    let places = places.into_iter().filter(|p| *p < lengths.len());
    places
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(all: &str) -> Vec<String> {
        all.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn what_was_chosen_and_what_is_new() {
        let usual = names("a b c d");
        assert_eq!(merged(&[], &usual), usual);
        assert_eq!(merged(&names("d a"), &usual), names("d a b c"));
        // What isn't there keeps its place, and what is new at the start is there.
        assert_eq!(merged(&names("x d b x"), &usual), names("a x d b c"));
        let mut all = names("a x b c");
        put(&mut all, "c", "a", true);
        assert_eq!(all, names("a c x b"));
        put(&mut all, "b", "a", false);
        assert_eq!(all, names("b a c x"));
        put(&mut all, "b", "b", true);
        put(&mut all, "b", "nothing", true);
        assert_eq!(all, names("b a c x"));
        follow(&mut all, "c", &names("b c a"));
        assert_eq!(all, names("b c a x"));
        follow(&mut all, "a", &names("a b c"));
        assert_eq!(all, names("a b c x"));
    }

    #[test]
    fn others_make_space() {
        let lengths = [10.0, 30.0, 20.0, 40.0];
        assert_eq!(shifts(&lengths, 1, 3), [0.0, 60.0, -30.0, -30.0]);
        assert_eq!(shifts(&lengths, 2, 0), [20.0, 20.0, -40.0, 0.0]);
        assert_eq!(shifts(&lengths, 2, 2), [0.0; 4]);
        let to = |by| nearest(&lengths, 1, by, 0..4);
        assert_eq!([to(-9.0), to(-4.0), to(11.0), to(500.0)], [0, 1, 2, 3]);
        // Some can't go everywhere.
        assert_eq!(nearest(&lengths, 1, 500.0, 0..=2), 2);
    }
}
