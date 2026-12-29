//! The order of messages, which is the same on all devices that have the same ones, however those have arrived.
//!
//! Each message says what time it was, and which ones its author knew. The latter is always right: a message comes after
//! those. The time is only a hint, for messages that were written without knowing of each other. A device whose clock
//! contradicts others isn't believed any more, so its messages go right after those that it knew.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::id::Id;

/// Clocks may differ by this much, in milliseconds.
pub const TOLERANCE: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: Id,
    pub claimed: i64,
    pub after: Vec<Id>,
}

/// Two devices whose clocks contradict each other: one that seems to be ahead, and one that seems to be behind
pub type Conflict = (String, String);

/// Whether a message can come after another one at all. A device can't know what it only writes later.
pub fn can_follow(id: &Id, parent: &Id) -> bool {
    id.device != parent.device || parent.counter < id.counter
}

/// What a message and one that it comes after say about the clocks
pub fn conflict(id: &Id, claimed: i64, parent: &Id, parent_claimed: i64) -> Option<Conflict> {
    let is_wrong = parent_claimed > claimed.saturating_add(TOLERANCE);
    is_wrong.then(|| (parent.device.clone(), id.device.clone()))
}

/// Whose time doesn't count: those who contradict more devices than the other one does, or else the one that is ahead,
/// as that would keep its messages at the end.
pub fn distrusted(conflicts: &BTreeSet<Conflict>) -> BTreeSet<String> {
    let mut others: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (ahead, behind) in conflicts {
        others.entry(ahead).or_default().insert(behind);
        others.entry(behind).or_default().insert(ahead);
    }
    let count = |device: &String| others.get(device.as_str()).map_or(0, BTreeSet::len);
    let wrong = conflicts
        .iter()
        .map(|(ahead, behind)| match count(ahead) >= count(behind) {
            true => ahead.clone(),
            false => behind.clone(),
        });
    wrong.collect()
}

/// The time by which a message is sorted. `parents` are those of the messages that it comes after.
pub fn time(claimed: i64, is_trusted: bool, parents: impl Iterator<Item = i64>) -> i64 {
    let least = parents.max().map_or(0, |t| t.saturating_add(1));
    match is_trusted {
        true => claimed.max(least),
        false => least,
    }
}

pub fn conflicts(nodes: &[Node]) -> BTreeSet<Conflict> {
    let claimed: HashMap<&Id, i64> = nodes.iter().map(|n| (&n.id, n.claimed)).collect();
    let mut all = BTreeSet::new();
    for node in nodes {
        for parent in node.after.iter().filter(|p| can_follow(&node.id, p)) {
            if let Some(time) = claimed.get(parent) {
                all.extend(conflict(&node.id, node.claimed, parent, *time));
            }
        }
    }
    all
}

/// The times by which all messages of a conversation are sorted, in the order of `nodes`. Those with the same time are
/// sorted by their IDs.
pub fn arrange(nodes: &[Node]) -> Vec<i64> {
    let distrusted = distrusted(&conflicts(nodes));
    let places: HashMap<&Id, usize> = nodes.iter().enumerate().map(|(i, n)| (&n.id, i)).collect();
    let parents = nodes.iter().map(|node| {
        let known = node.after.iter().filter(|p| can_follow(&node.id, p));
        known.filter_map(|p| places.get(p).copied()).collect()
    });
    let parents: Vec<Vec<usize>> = parents.collect();
    let mut children = vec![Vec::new(); nodes.len()];
    let mut missing: Vec<usize> = parents.iter().map(Vec::len).collect();
    for (i, all) in parents.iter().enumerate() {
        for parent in all {
            children[*parent].push(i);
        }
    }

    let mut times: Vec<Option<i64>> = vec![None; nodes.len()];
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|i| missing[*i] == 0).collect();
    // Only for circles, which nobody makes by accident. They are opened at the lowest ID, so in the same place everywhere.
    let mut by_id: Vec<usize> = (0..nodes.len()).collect();
    by_id.sort_by(|a, b| nodes[*a].id.cmp(&nodes[*b].id));
    let mut by_id = by_id.into_iter();
    loop {
        let next = ready.pop().or_else(|| by_id.find(|i| times[*i].is_none()));
        let Some(i) = next else { break };
        if times[i].is_some() {
            continue;
        }
        let node = &nodes[i];
        let known = parents[i].iter().filter_map(|p| times[*p]);
        times[i] = Some(time(
            node.claimed,
            !distrusted.contains(&node.id.device),
            known,
        ));
        for child in &children[i] {
            missing[*child] = missing[*child].saturating_sub(1);
            if missing[*child] == 0 && times[*child].is_none() {
                ready.push(*child);
            }
        }
    }
    times.into_iter().map(Option::unwrap_or_default).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn node(id: &str, claimed: i64, after: &[&str]) -> Node {
        Node {
            id: id.parse().unwrap(),
            claimed,
            after: after.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    fn sorted(nodes: &[Node]) -> Vec<String> {
        let times = arrange(nodes);
        let mut all: Vec<_> = times.into_iter().zip(nodes.iter().map(|n| &n.id)).collect();
        all.sort();
        all.into_iter().map(|(_, id)| id.to_string()).collect()
    }

    #[test]
    fn by_time_without_knowing_of_each_other() {
        let nodes = [
            node("b-1", 20, &[]),
            node("a-1", 30, &[]),
            node("c-1", 20, &[]),
        ];
        assert_eq!(sorted(&nodes), ["b-1", "c-1", "a-1"]);
    }

    #[test]
    fn an_answer_is_after_the_question() {
        let nodes = [node("a-1", 1000, &[]), node("b-1", 400, &["a-1"])];
        assert_eq!(sorted(&nodes), ["a-1", "b-1"]);
    }

    #[test]
    fn a_clock_in_the_future() {
        let far = 3000 * HOUR;
        let nodes = [
            node("a-1", HOUR, &[]),
            node("b-1", far, &["a-1"]),
            node("a-2", 2 * HOUR, &["b-1"]),
            node("c-1", 3 * HOUR, &["a-1"]),
        ];
        // Without `a-2`, nobody knows that it is wrong. Then it is only at the end.
        assert_eq!(
            sorted(&[nodes[0].clone(), nodes[1].clone(), nodes[3].clone()])[2],
            "b-1"
        );
        assert_eq!(sorted(&nodes), ["a-1", "b-1", "a-2", "c-1"]);
        assert!(arrange(&nodes).iter().all(|t| *t <= 3 * HOUR));
    }

    #[test]
    fn a_clock_in_the_past() {
        let nodes = [
            node("a-1", 100 * HOUR, &[]),
            node("c-1", 101 * HOUR, &["a-1"]),
            node("b-1", 0, &["c-1", "a-1"]),
            node("a-2", 102 * HOUR, &["b-1"]),
        ];
        assert_eq!(sorted(&nodes), ["a-1", "c-1", "b-1", "a-2"]);
        // Two of them contradict it, so it is the one that is wrong.
        let wrong = distrusted(&conflicts(&nodes));
        assert_eq!(wrong.into_iter().collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn circles_end() {
        let nodes = [
            node("a-1", 1, &["b-1"]),
            node("b-1", 2, &["a-1"]),
            node("c-1", 3, &["b-1"]),
            // It can't know its own future.
            node("d-1", 4, &["d-2"]),
            node("d-2", 5, &[]),
        ];
        let expected = sorted(&nodes);
        assert_eq!(expected.len(), 5);
        let mut other = nodes.to_vec();
        other.reverse();
        assert_eq!(sorted(&other), expected);
    }
}
