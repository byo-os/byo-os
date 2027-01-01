use super::*;

fn node(rect: Rect, children: &[Id]) -> Node {
    let own = [0.0, 0.0, rect[2], rect[3]];
    Node {
        children: children.to_vec(),
        rect,
        transform: None,
        opacity: 1.0,
        clips: [false; 2],
        inner: Rounded::new(own, [0.0; 4]),
        below: Some(own),
        above: None,
        base: None,
        is_native: false,
        takes_pointers: false,
        is_inert: false,
    }
}

fn native(rect: Rect) -> Node {
    Node {
        is_native: true,
        takes_pointers: true,
        ..node(rect, &[])
    }
}

fn split(nodes: impl IntoIterator<Item = (Id, Node)>) -> Plan {
    plan(&nodes.into_iter().collect(), 1, [400.0, 300.0])
}

/// The items of runs, and frames as negative numbers
fn parts(frame: &Frame) -> Vec<Vec<i64>> {
    let part = |part: &Part| match part {
        Part::Run(run) => run.items.iter().map(|i| i.id as i64).collect(),
        Part::Frame(id) => vec![-(*id as i64)],
    };
    frame.parts.iter().map(part).collect()
}

#[test]
fn without_native_ones_all_is_one_run() {
    let plan = split([
        (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3])),
        (2, node([10.0, 10.0, 50.0, 50.0], &[4])),
        (3, node([10.0, 80.0, 50.0, 50.0], &[])),
        (4, node([40.0, 0.0, 50.0, 10.0], &[])),
    ]);
    assert_eq!(plan.frames.len(), 1);
    let [frame] = &plan.frames[..] else { panic!() };
    assert_eq!(parts(frame), [vec![2, 3]]);
    assert_eq!(frame.below.items.len(), 1);
    let Part::Run(run) = &frame.parts[0] else {
        panic!()
    };
    // What is in it reaches beyond it.
    assert_eq!(run.items[0].extent, [10.0, 10.0, 90.0, 50.0]);
    assert!(run.plates.is_empty());
}

#[test]
fn runs_keep_their_order_around_native_ones() {
    let plan = split([
        (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4, 5])),
        (2, node([0.0, 0.0, 50.0, 50.0], &[])),
        (3, node([100.0, 20.0, 100.0, 100.0], &[6])),
        (4, node([0.0, 200.0, 50.0, 50.0], &[])),
        (5, node([0.0, 250.0, 50.0, 50.0], &[])),
        (6, native([10.0, 10.0, 80.0, 32.0])),
    ]);
    let ids: Vec<Id> = plan.frames.iter().map(|f| f.id).collect();
    assert_eq!(ids, [1, 3, 6]);
    assert_eq!(parts(&plan.frames[0]), [vec![2], vec![-3], vec![4, 5]]);
    assert_eq!(parts(&plan.frames[1]), [vec![-6]]);
    let button = &plan.frames[2];
    assert!(button.is_native && button.below.is_empty());
    assert_eq!((button.to_window.x, button.to_window.y), (110.0, 30.0));
    assert_eq!(button.visible, [-110.0, -30.0, 400.0, 300.0]);
}

#[test]
fn what_scrolls_is_a_frame() {
    let scroller = |height| {
        split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2])),
            (
                2,
                Node {
                    clips: [false, true],
                    ..node([0.0, 50.0, 400.0, 100.0], &[3])
                },
            ),
            (3, node([0.0, -20.0, 400.0, height], &[])),
        ])
    };
    let plan = scroller(1000.0);
    assert_eq!(plan.frames.len(), 2);
    let frame = &plan.frames[1];
    assert_eq!(parts(frame), [vec![3]]);
    let clip = frame.clip.unwrap();
    assert_eq!(clip.edges, [-FAR, 0.0, FAR, 100.0]);
    assert_eq!(frame.visible_inside, [0.0, 0.0, 400.0, 100.0]);
    let fits = split([
        (1, node([0.0, 0.0, 400.0, 300.0], &[2])),
        (
            2,
            Node {
                clips: [true; 2],
                ..node([0.0, 50.0, 400.0, 100.0], &[3])
            },
        ),
        (3, node([0.0, 0.0, 400.0, 100.0], &[])),
    ]);
    assert_eq!(fits.frames.len(), 1);
}

#[test]
fn rows_keep_pointers_from_what_is_behind_them() {
    let row = Node {
        takes_pointers: false,
        ..native([20.0, 0.0, 100.0, 32.0])
    };
    let plan = split([
        (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4])),
        (2, native([10.0, 10.0, 80.0, 32.0])),
        (3, row.clone()),
        (4, node([100.0, 0.0, 10.0, 10.0], &[])),
    ]);
    assert_eq!(plan.frames[2].below.plates, [row.own()]);
    // Nothing has to be kept from the row itself.
    let Part::Run(run) = &plan.frames[0].parts[2] else {
        panic!()
    };
    assert!(run.plates.is_empty());
}

#[test]
fn what_is_above_a_native_one_keeps_pointers_from_it() {
    let inert = Node {
        is_inert: true,
        ..node([0.0, 0.0, 400.0, 300.0], &[5])
    };
    let plan = split([
        (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4])),
        (
            2,
            Node {
                children: vec![6],
                ..native([10.0, 10.0, 80.0, 32.0])
            },
        ),
        (3, node([200.0, 0.0, 50.0, 50.0], &[])),
        (4, inert),
        (5, node([20.0, 20.0, 50.0, 50.0], &[])),
        // A part of the button
        (6, node([0.0, 0.0, 16.0, 16.0], &[])),
    ]);
    let Part::Run(run) = &plan.frames[0].parts[1] else {
        panic!()
    };
    assert_eq!(run.plates, [[20.0, 20.0, 50.0, 50.0]]);
    let Part::Run(run) = &plan.frames[1].parts[0] else {
        panic!()
    };
    assert!(run.plates.is_empty());
}

#[test]
fn the_color_of_the_window_is_left_out_where_nothing_is_behind_it() {
    let base = |rect: Rect, children: &[Id]| Node {
        base: Some(None),
        ..node(rect, children)
    };
    let plan = split([
        (1, base([0.0, 0.0, 400.0, 300.0], &[2, 3, 4, 5])),
        (2, base([0.0, 0.0, 100.0, 300.0], &[])),
        // A card, and something on it
        (3, node([120.0, 0.0, 100.0, 100.0], &[6])),
        // It lies on the card.
        (4, base([200.0, 50.0, 100.0, 100.0], &[])),
        (
            5,
            Node {
                opacity: 0.5,
                ..base([0.0, 200.0, 50.0, 50.0], &[])
            },
        ),
        (6, base([10.0, 10.0, 10.0, 10.0], &[])),
    ]);
    assert_eq!(plan.clear, HashSet::from([1, 2]));
    assert!(plan.frames[0].below.is_empty());
    assert_eq!(parts(&plan.frames[0]), [vec![3, 4, 5]]);
}

#[test]
fn what_is_missing_is_left_out() {
    assert!(split([]).frames.is_empty());
    let plan = split([(1, node([0.0, 0.0, 400.0, 300.0], &[7]))]);
    assert!(plan.frames[0].parts.is_empty());
}

#[test]
fn nothing_is_drawn_of_what_is_invisible() {
    let hidden = Node {
        opacity: 0.0,
        ..node([0.0, 0.0, 50.0, 50.0], &[])
    };
    let plan = split([(1, node([0.0, 0.0, 400.0, 300.0], &[2])), (2, hidden)]);
    assert!(plan.frames[0].parts.is_empty());
}
