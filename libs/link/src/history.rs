//! Signed operations of several authors, each with the hashes of those before it, and which of them count.
//!
//! Some operations *strike* others: whoever removes a device takes back what it did in the meantime. As two can strike each other, and
//! authors only are authors because of other operations, that has to be worked out. The result only depends on which operations there are,
//! never on their order.
//!
//! 1. A strike that nobody could possibly undo counts. One that is undone by those that count doesn't.
//! 2. If only strikes in a circle are left, all of them count: if two remove each other, both are gone, as either could be a thief. But if one
//!    of them is only there because of something that another one strikes, such as a device that a thief has added, that one doesn't.
//!
//! What an author was allowed to do is up to whoever uses this, and is decided once from what was before an operation.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use crate::OpHash;
use crate::bits::Bits;

/// All that an author did is taken back, except for some.
#[derive(Clone, Debug)]
pub struct Strike<A> {
    pub author: A,
    pub keep: Bits,
}

pub struct Node<A, B> {
    pub hash: OpHash,
    pub bytes: Vec<u8>,
    pub author: A,
    pub body: B,
    /// All operations that its author knew, without itself.
    pub before: Bits,
    /// The operations that made its author one. One of them has to count.
    pub made_by: Vec<usize>,
    pub strikes: Vec<Strike<A>>,
    also: Option<Also<A>>,
    /// `made_by`, and those that made the authors of these, and so on.
    roots: Bits,
}

pub struct History<A, B> {
    /// Each comes after all that is before it.
    nodes: Vec<Arc<Node<A, B>>>,
    index: HashMap<OpHash, usize>,
    by: HashMap<A, Bits>,
    /// Those with strikes.
    strikes: Bits,
}

impl<A: Clone, B> Clone for History<A, B> {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            index: self.index.clone(),
            by: self.by.clone(),
            strikes: self.strikes.clone(),
        }
    }
}

impl<A, B> Default for History<A, B> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            index: HashMap::new(),
            by: HashMap::new(),
            strikes: Bits::default(),
        }
    }
}

/// What is needed to add one.
pub struct New<A, B> {
    pub hash: OpHash,
    pub parents: Vec<OpHash>,
    pub bytes: Vec<u8>,
    pub author: A,
    pub body: B,
    pub made_by: Vec<usize>,
    pub strikes: Vec<Strike<A>>,
}

/// An operation can need a second thing besides its author: with this name, it can be struck as well, and one of these has to count, too.
pub struct Also<A> {
    pub author: A,
    pub made_by: Vec<usize>,
}

impl<A: Copy + Eq + Hash, B> History<A, B> {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn node(&self, at: usize) -> &Node<A, B> {
        &self.nodes[at]
    }

    pub fn find(&self, hash: &OpHash) -> Option<usize> {
        self.index.get(hash).copied()
    }

    pub fn all(&self) -> Bits {
        Bits::below(self.nodes.len())
    }

    /// Those of a set that nothing in it comes after, sorted.
    pub fn heads(&self, set: &Bits) -> Vec<OpHash> {
        let mut covered = Bits::default();
        let mut heads = Vec::new();
        for at in set.iter().collect::<Vec<_>>().into_iter().rev() {
            if !covered.has(at) {
                heads.push(self.nodes[at].hash);
                covered.add(&self.nodes[at].before);
            }
        }
        heads.sort();
        heads
    }

    /// An operation and all before it.
    pub fn up_to(&self, at: usize) -> Bits {
        let mut set = self.nodes[at].before.clone();
        set.put(at);
        set
    }

    /// These and all before them, or None if one isn't there.
    pub fn closure(&self, hashes: &[OpHash]) -> Option<Bits> {
        let mut set = Bits::default();
        for hash in hashes {
            let at = self.find(hash)?;
            set.add(&self.nodes[at].before);
            set.put(at);
        }
        Some(set)
    }

    /// What somebody with these doesn't have, oldest first. Hashes that we don't know don't help.
    pub fn since(&self, hashes: &[OpHash]) -> Vec<&[u8]> {
        let mut known = Bits::default();
        for at in hashes.iter().filter_map(|hash| self.find(hash)) {
            known.add(&self.nodes[at].before);
            known.put(at);
        }
        self.nodes
            .iter()
            .enumerate()
            .filter(|(at, _)| !known.has(*at))
            .map(|(_, node)| &node.bytes[..])
            .collect()
    }

    /// The newest one of an author among these.
    pub fn last_by(&self, author: &A, set: &Bits) -> Option<usize> {
        self.by.get(author)?.iter().filter(|at| set.has(*at)).last()
    }

    /// How many strikes of a set are by this author, and how many there are.
    pub fn strikes_in(&self, author: &A, set: &Bits) -> (usize, usize) {
        let all = || self.strikes.iter().filter(|at| set.has(*at));
        (
            all().filter(|at| self.nodes[*at].author == *author).count(),
            all().count(),
        )
    }

    fn roots(&self, made_by: &[usize]) -> Bits {
        let mut roots = Bits::default();
        for at in made_by {
            roots.add(&self.nodes[*at].roots);
            roots.put(*at);
        }
        roots
    }

    /// Whether these strikes would take back what made their author one, which would make no sense.
    pub fn undermines_itself(&self, made_by: &[usize], strikes: &[Strike<A>]) -> bool {
        let roots = self.roots(made_by);
        strikes.iter().any(|strike| {
            self.by
                .get(&strike.author)
                .is_some_and(|all| all.clone().without(&strike.keep).touches(&roots))
        })
    }

    /// Adds one whose parents are all there. None if it is there already, or they aren't.
    pub fn push(&mut self, new: New<A, B>) -> Option<usize> {
        self.push_also(new, None)
    }

    pub fn push_also(&mut self, new: New<A, B>, also: Option<Also<A>>) -> Option<usize> {
        let before = self.closure(&new.parents)?;
        if self.index.contains_key(&new.hash) {
            return None;
        }
        let at = self.nodes.len();
        self.index.insert(new.hash, at);
        self.by.entry(new.author).or_default().put(at);
        if !new.strikes.is_empty() {
            self.strikes.put(at);
        }
        let mut roots = self.roots(&new.made_by);
        if let Some(also) = &also {
            self.by.entry(also.author).or_default().put(at);
            roots.add(&self.roots(&also.made_by));
        }
        self.nodes.push(Arc::new(Node {
            hash: new.hash,
            bytes: new.bytes,
            author: new.author,
            body: new.body,
            before,
            made_by: new.made_by,
            strikes: new.strikes,
            also,
            roots,
        }));
        Some(at)
    }

    /// What an operation takes back of a set: never itself, and nothing that came after it.
    fn struck_by(&self, at: usize, set: &Bits) -> Bits {
        let mut struck = Bits::default();
        for strike in &self.nodes[at].strikes {
            let Some(all) = self.by.get(&strike.author) else {
                continue;
            };
            for one in all.clone().without(&strike.keep).iter() {
                if one != at && set.has(one) && !self.nodes[one].before.has(at) {
                    struck.put(one);
                }
            }
        }
        struck
    }

    /// What is left of a set. Those that are `forced` stay in any case.
    fn left(&self, set: &Bits, struck: &Bits, forced: &Bits) -> Bits {
        let mut left = Bits::default();
        for at in set.iter() {
            let is_one = |made_by: &[usize], left: &Bits| made_by.iter().any(|by| left.has(*by));
            let made = |left: &Bits| {
                let node = &self.nodes[at];
                is_one(&node.made_by, left)
                    && node
                        .also
                        .as_ref()
                        .is_none_or(|also| is_one(&also.made_by, left))
            };
            if forced.has(at) || (!struck.has(at) && made(&left)) {
                left.put(at);
            }
        }
        left
    }

    /// Which operations of a set count. `start` is the one with which it begins, and always does. The set has everything between that and
    /// each one in it.
    pub fn effective(&self, set: &Bits, start: usize) -> Bits {
        let mut open: Vec<(usize, Bits)> = set
            .iter()
            .filter(|at| self.strikes.has(*at))
            .map(|at| (at, self.struck_by(at, set)))
            .collect();
        let mut struck = Bits::default();
        let mut forced = Bits::default();
        forced.put(start);
        while !open.is_empty() {
            let count = open.len();
            let possible = self.left(set, &struck, &forced);
            open.retain(|(at, _)| possible.has(*at));
            let mut all = struck.clone();
            for (_, mask) in &open {
                all.add(mask);
            }
            let certain = self.left(set, &all, &forced);
            open.retain(|(at, mask)| {
                if certain.has(*at) {
                    struck.add(mask);
                }
                !certain.has(*at)
            });
            if open.len() == count {
                for at in self.circle(&open) {
                    forced.put(at);
                }
            }
        }
        self.left(set, &struck, &forced)
    }

    /// Of strikes that depend on each other, those that count: from a group that no other one has an influence on.
    fn circle(&self, open: &[(usize, Bits)]) -> Vec<usize> {
        let undermines =
            |one: usize, two: usize| open[one].1.touches(&self.nodes[open[two].0].roots);
        let count = open.len();
        // Who has an influence on whom, directly.
        let influences: Vec<Bits> = (0..count)
            .map(|two| {
                let mut from = Bits::default();
                for one in (0..count).filter(|one| *one != two) {
                    if open[one].1.has(open[two].0) || undermines(one, two) {
                        from.put(one);
                    }
                }
                from
            })
            .collect();
        // And over others.
        let all_influences = |start: usize| {
            let mut all = Bits::default();
            all.put(start);
            let mut next = vec![start];
            while let Some(one) = next.pop() {
                for from in influences[one].iter() {
                    if !all.has(from) {
                        all.put(from);
                        next.push(from);
                    }
                }
            }
            all
        };
        let mut at = 0;
        let mut circle = all_influences(at);
        // Each step goes to a group that this one doesn't have an influence on, so it ends.
        loop {
            let up = circle
                .iter()
                .map(|up| (up, all_influences(up)))
                .find(|(_, more)| !more.has(at));
            let Some(up) = up else { break };
            (at, circle) = up;
        }
        let firm: Vec<usize> = circle
            .iter()
            .filter(|two| {
                !circle
                    .iter()
                    .any(|one| one != *two && undermines(one, *two))
            })
            .collect();
        let chosen = if firm.is_empty() {
            circle.iter().collect()
        } else {
            firm
        };
        chosen.into_iter().map(|at| open[at].0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dice;

    type Letters = History<char, &'static str>;

    /// `after`: names of operations. `made`: which has made the author one. `takes`: whose operations are taken back, except for those up to
    /// some.
    fn put(
        log: &mut Letters,
        name: &'static str,
        author: char,
        after: &[&str],
        made: &str,
        takes: &[(char, &[&str])],
    ) {
        let strikes = takes
            .iter()
            .map(|(author, keep)| Strike {
                author: *author,
                keep: log.closure(&hashes(keep)).unwrap(),
            })
            .collect::<Vec<_>>();
        let made_by: Vec<usize> = log.find(&hash(made)).into_iter().collect();
        assert!(!log.undermines_itself(&made_by, &strikes));
        let new = New {
            hash: hash(name),
            parents: hashes(after),
            bytes: Vec::new(),
            author,
            body: name,
            made_by,
            strikes,
        };
        log.push(new).unwrap();
    }

    fn hash(name: &str) -> OpHash {
        OpHash(*blake3::hash(name.as_bytes()).as_bytes())
    }

    fn hashes(names: &[&str]) -> Vec<OpHash> {
        names.iter().map(|name| hash(name)).collect()
    }

    fn counting(log: &Letters) -> Vec<&'static str> {
        log.effective(&log.all(), 0)
            .iter()
            .map(|at| log.node(at).body)
            .collect()
    }

    fn start() -> Letters {
        let mut log = Letters::default();
        put(&mut log, "start", 'a', &[], "", &[]);
        put(&mut log, "add b", 'a', &["start"], "start", &[]);
        put(&mut log, "add c", 'a', &["add b"], "start", &[]);
        log
    }

    #[test]
    fn removing_beats_what_was_done_meanwhile() {
        let mut log = start();
        put(&mut log, "b before", 'b', &["add c"], "add b", &[]);
        put(&mut log, "b meanwhile", 'b', &["b before"], "add b", &[]);
        put(
            &mut log,
            "remove b",
            'a',
            &["b before"],
            "start",
            &[('b', &["b before"])],
        );
        assert_eq!(
            counting(&log),
            ["start", "add b", "add c", "b before", "remove b"]
        );
    }

    #[test]
    fn both_are_gone_if_they_remove_each_other() {
        let mut log = start();
        put(
            &mut log,
            "a removes b",
            'a',
            &["add c"],
            "start",
            &[('b', &["add c"])],
        );
        put(
            &mut log,
            "b removes a",
            'b',
            &["add c"],
            "add b",
            &[('a', &["add c"])],
        );
        put(&mut log, "a later", 'a', &["a removes b"], "start", &[]);
        put(&mut log, "b later", 'b', &["b removes a"], "add b", &[]);
        assert_eq!(
            counting(&log),
            ["start", "add b", "add c", "a removes b", "b removes a"]
        );
    }

    /// B adds a device while it is removed, and has that one remove A.
    #[test]
    fn whoever_was_added_by_a_removed_one_has_no_say() {
        let mut log = start();
        put(&mut log, "b adds d", 'b', &["add c"], "add b", &[]);
        put(
            &mut log,
            "d removes a",
            'd',
            &["b adds d"],
            "b adds d",
            &[('a', &["add c"])],
        );
        put(
            &mut log,
            "a removes b",
            'a',
            &["add c"],
            "start",
            &[('b', &["add c"])],
        );
        assert_eq!(counting(&log), ["start", "add b", "add c", "a removes b"]);
    }

    #[test]
    fn three_in_a_circle() {
        let mut log = start();
        put(
            &mut log,
            "a removes b",
            'a',
            &["add c"],
            "start",
            &[('b', &["add c"])],
        );
        put(
            &mut log,
            "b removes c",
            'b',
            &["add c"],
            "add b",
            &[('c', &["add c"])],
        );
        put(
            &mut log,
            "c removes a",
            'c',
            &["add c"],
            "add c",
            &[('a', &["add c"])],
        );
        assert_eq!(counting(&log).len(), 6);
        // In a row, the first one decides.
        let mut log = start();
        put(
            &mut log,
            "a removes b",
            'a',
            &["add c"],
            "start",
            &[('b', &["add c"])],
        );
        put(
            &mut log,
            "b removes c",
            'b',
            &["add c"],
            "add b",
            &[('c', &["add c"])],
        );
        put(&mut log, "c again", 'c', &["add c"], "add c", &[]);
        assert_eq!(
            counting(&log),
            ["start", "add b", "add c", "a removes b", "c again"]
        );
    }

    #[test]
    fn nobody_takes_back_their_own_beginning() {
        let log = start();
        let made_by = [log.find(&hash("add b")).unwrap()];
        let strike = Strike {
            author: 'a',
            keep: log.closure(&hashes(&["start"])).unwrap(),
        };
        assert!(log.undermines_itself(&made_by, &[strike]));
    }

    /// B needs both to be there and to have been given the right.
    #[test]
    fn two_things_are_needed() {
        let start = || {
            let mut log = start();
            put(&mut log, "a gives", 'a', &["add c"], "start", &[]);
            let made_by = vec![log.find(&hash("add b")).unwrap()];
            let also = Also {
                author: 'B',
                made_by: vec![log.find(&hash("a gives")).unwrap()],
            };
            let (name, parents) = ("b uses", hashes(&["a gives"]));
            let new = New {
                hash: hash(name),
                parents,
                bytes: Vec::new(),
                author: 'b',
                body: name,
                made_by,
                strikes: Vec::new(),
            };
            log.push_also(new, Some(also)).unwrap();
            log
        };
        let counts = |log: &Letters| counting(log).contains(&"b uses");
        assert!(counts(&start()));
        for taken in ['b', 'B'] {
            let mut log = start();
            put(
                &mut log,
                "strike",
                'a',
                &["a gives"],
                "start",
                &[(taken, &["a gives"])],
            );
            assert!(!counts(&log));
        }
        // The right was given by someone who had none.
        let mut log = start();
        put(
            &mut log,
            "strike",
            'c',
            &["add c"],
            "add c",
            &[('a', &["add c"])],
        );
        assert!(!counts(&log));
    }

    #[test]
    fn who_knows_what() {
        let mut log = start();
        put(&mut log, "one", 'b', &["add c"], "add b", &[]);
        put(&mut log, "two", 'c', &["add c"], "add c", &[]);
        let mut both = hashes(&["one", "two"]);
        both.sort();
        assert_eq!(log.heads(&log.all()), both);
        assert_eq!(
            log.heads(&log.up_to(log.find(&hash("one")).unwrap())),
            hashes(&["one"])
        );
        assert_eq!(log.since(&both).len(), 0);
        assert_eq!(log.since(&hashes(&["one", "unknown"])).len(), 1);
        assert_eq!(log.since(&[]).len(), 5);
        assert!(log.closure(&hashes(&["unknown"])).is_none());
    }

    struct Plan {
        hash: OpHash,
        author: usize,
        parents: Vec<OpHash>,
        /// What has made the author one.
        made: Option<OpHash>,
        takes: Option<(usize, Vec<OpHash>)>,
    }

    fn follow(log: &mut History<usize, ()>, plan: &Plan) -> bool {
        let made_by: Vec<usize> = plan
            .made
            .iter()
            .map(|made| log.find(made).unwrap())
            .collect();
        let strikes: Vec<_> = plan
            .takes
            .iter()
            .map(|(author, keep)| Strike {
                author: *author,
                keep: log.closure(keep).unwrap(),
            })
            .collect();
        if log.undermines_itself(&made_by, &strikes) {
            return false;
        }
        let (hash, parents, author) = (plan.hash, plan.parents.clone(), plan.author);
        log.push(New {
            hash,
            parents,
            bytes: Vec::new(),
            author,
            body: (),
            made_by,
            strikes,
        })
        .is_some()
    }

    fn result(log: &History<usize, ()>) -> Vec<OpHash> {
        let mut all: Vec<OpHash> = log
            .effective(&log.all(), 0)
            .iter()
            .map(|at| log.node(at).hash)
            .collect();
        all.sort();
        all
    }

    /// Random histories with many strikes come out the same in whatever order they arrive.
    #[test]
    fn order_does_not_matter() {
        let mut taken_back = 0;
        for seed in 0..300 {
            let mut dice = Dice::new(seed);
            let named = |number: usize| hash(&number.to_string());
            // What has made each author one, by an earlier author.
            let mut authors = vec![named(0)];
            let mut plans = vec![Plan {
                hash: named(0),
                author: 0,
                parents: Vec::new(),
                made: None,
                takes: None,
            }];
            let mut log = History::default();
            assert!(follow(&mut log, &plans[0]));
            for number in 1..30 {
                // Someone who only knows a part of it.
                let mut parents: Vec<OpHash> = (0..=dice.below(2))
                    .map(|_| dice.pick(&plans).hash)
                    .collect();
                parents.sort();
                parents.dedup();
                let known = log.closure(&parents).unwrap();
                let there: Vec<usize> = (0..authors.len())
                    .filter(|one| known.has(log.find(&authors[*one]).unwrap()))
                    .collect();
                let author = *dice.pick(&there);
                let mut plan = Plan {
                    hash: named(number),
                    author,
                    parents: parents.clone(),
                    made: Some(authors[author]),
                    takes: None,
                };
                let whom = *dice.pick(&there);
                if dice.chance(40) && whom != author {
                    // Not always all that is known: what a thief did can be older.
                    plan.takes = Some((
                        whom,
                        if dice.chance(70) {
                            parents
                        } else {
                            vec![named(0)]
                        },
                    ));
                }
                if !follow(&mut log, &plan) {
                    plan.takes = None;
                    assert!(follow(&mut log, &plan));
                }
                if plan.takes.is_none() && dice.chance(40) {
                    authors.push(plan.hash);
                }
                plans.push(plan);
            }
            let expected = result(&log);
            taken_back += usize::from(expected.len() < plans.len());
            for _ in 0..5 {
                let mut order: Vec<&Plan> = plans.iter().collect();
                dice.mix(&mut order);
                let mut other = History::default();
                while !order.is_empty() {
                    order.retain(|plan| {
                        let fits = plan
                            .parents
                            .iter()
                            .all(|parent| other.find(parent).is_some());
                        assert!(!fits || follow(&mut other, plan));
                        !fits
                    });
                }
                assert_eq!(result(&other), expected, "seed {seed}");
                assert_eq!(other.heads(&other.all()), log.heads(&log.all()));
            }
        }
        assert!(taken_back > 100, "there was something to take back");
    }
}
