//! How to get from one list of children to another one, with as few changes as it takes. Taking a native one out and putting it back would
//! end what someone does with it.

/// Something to do with a list. Each counts on those before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<T> {
    Remove(usize),
    Insert(usize, T),
    Move(usize, usize),
}

/// What has to go first. It may be wanted in another list.
pub fn leaving<T: PartialEq>(now: &mut Vec<T>, wanted: &[T]) -> Vec<usize> {
    let gone: Vec<usize> = (0..now.len())
        .rev()
        .filter(|i| !wanted.contains(&now[*i]))
        .collect();
    for at in &gone {
        now.remove(*at);
    }
    gone
}

pub fn steps<T: PartialEq + Copy>(now: &[T], wanted: &[T]) -> Vec<Step<T>> {
    let mut list = now.to_vec();
    let gone = leaving(&mut list, wanted);
    let mut steps: Vec<Step<T>> = gone.into_iter().map(Step::Remove).collect();
    for (at, item) in wanted.iter().enumerate() {
        if list.get(at) == Some(item) {
            continue;
        }
        match list.iter().skip(at).position(|other| other == item) {
            Some(further) => {
                let from = at + further;
                list.remove(from);
                steps.push(Step::Move(from, at));
            }
            None => steps.push(Step::Insert(at, *item)),
        }
        list.insert(at, *item);
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(now: &[u8], steps: &[Step<u8>]) -> Vec<u8> {
        let mut list = now.to_vec();
        for step in steps {
            match *step {
                Step::Remove(at) => {
                    list.remove(at);
                }
                Step::Insert(at, item) => list.insert(at, item),
                Step::Move(from, to) => {
                    let item = list.remove(from);
                    list.insert(to, item);
                }
            }
        }
        list
    }

    #[test]
    fn every_list_can_become_every_other_one() {
        let lists: [&[u8]; 7] = [
            &[],
            &[1],
            &[1, 2, 3],
            &[3, 2, 1],
            &[2, 4, 1, 5],
            &[5, 3],
            &[3, 1, 2, 4],
        ];
        for now in lists {
            for wanted in lists {
                let steps = steps(now, wanted);
                assert_eq!(done(now, &steps), wanted, "{now:?} {steps:?}");
            }
        }
    }

    #[test]
    fn what_stays_is_left_alone() {
        assert!(steps(&[1, 2], &[1, 2]).is_empty());
        assert_eq!(steps(&[1, 2, 3], &[1, 3]), [Step::Remove(1)]);
        assert_eq!(steps(&[1, 3], &[1, 2, 3]), [Step::Insert(1, 2)]);
    }
}
