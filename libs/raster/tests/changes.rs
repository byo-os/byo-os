//! Only drawing what has changed has to give the same picture as drawing everything.

use std::sync::Arc;

use byo_raster::*;
use glam::{Affine2, UVec2, Vec2, Vec4, vec2};

/// Numbers that are the same each time
struct Random(u64);

impl Random {
    fn below(&mut self, most: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % most.max(1)
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }
}

const SIZE: UVec2 = UVec2::new(200, 160);

/// Something like a box in a window
#[derive(Clone)]
struct Thing {
    key: u64,
    at: Vec2,
    size: Vec2,
    kind: u32,
    color: Vec4,
    scrolls: bool,
    clip: Option<Clip>,
}

fn thing(random: &mut Random, key: u64) -> Thing {
    let mut v = |most| random.below(most) as f32;
    let (at, size) = (vec2(v(180), v(150)), vec2(8.0 + v(150), 8.0 + v(90)));
    let color = Vec4::new(v(255) / 255.0, v(255) / 255.0, v(255) / 255.0, 1.0);
    let kind = random.below(11);
    let color = match random.chance(40) {
        true => color.truncate().extend(0.5),
        false => color,
    };
    let clip = match random.below(4) {
        0 => Some(Clip {
            rect: IRect::new(20, 20, 150, 120),
            shapes: Vec::new(),
        }),
        1 => Some(Clip {
            rect: IRect::new(20, 20, 150, 120),
            shapes: vec![ClipShape {
                to_local: Affine2::from_translation(vec2(-20.0, -20.0)),
                shape: RoundBox::new(vec2(130.0, 100.0), Corners::all(14.0)),
            }],
        }),
        _ => None,
    };
    Thing {
        key,
        at,
        size,
        kind,
        color,
        scrolls: random.chance(60),
        clip,
    }
}

fn item(thing: &Thing) -> Item {
    let shape = RoundBox::new(thing.size, Corners::all((thing.key % 3) as f32 * 6.0));
    let color = thing.color;
    let look = match thing.kind {
        0..=2 => Look::Fill(Fill {
            shape,
            color,
            is_inverted: false,
        }),
        3 => Look::Border(Border {
            shape,
            widths: Vec4::splat(2.0),
            colors: [color; 4],
        }),
        4 => Look::Shadow(Shadow {
            shape,
            blur: 4.0,
            color,
        }),
        5 => Look::Gradient(Gradient {
            shape,
            way: Way::Linear {
                start: Vec2::ZERO,
                direction: Vec2::Y,
            },
            ramp: Arc::new(Ramp::new(
                vec![(0.0, color), (thing.size.y, Vec4::ONE)],
                Mix::Oklab,
            )),
        }),
        9 => Look::Invert(shape),
        // Only lines that invert, which can be removed by drawing them again
        10 => Look::Edges(Edges {
            shape,
            border: Vec4::ZERO,
            rings: vec![(color, color, thing.key % 2 == 0); 2],
            inverted: 0b11,
            lines: Vec::new(),
            checks: None,
            direction: Vec2::Y,
            width: 1.0,
            shift: 0.0,
            is_plain: true,
            pace: 1.0,
        }),
        // Dots, and lines that invert what is behind them
        6 | 7 => Look::Edges(Edges {
            shape,
            border: Vec4::ZERO,
            rings: vec![(color, color, thing.kind == 6); 2],
            inverted: 0b10,
            lines: Vec::new(),
            checks: None,
            direction: Vec2::Y,
            width: 1.0,
            shift: 0.0,
            is_plain: true,
            pace: 1.0,
        }),
        _ => Look::Glyphs(Arc::new(Glyphs(vec![Glyph {
            contrast: 0.0,
            mask: Arc::new(Mask::Alpha {
                width: 5,
                alpha: (0..35).map(|i| (i * 37 % 256) as u8).collect(),
            }),
            at: vec2(2.0, 3.0),
            color,
        }]))),
    };
    let clip = thing.clip.clone().unwrap_or_else(Clip::all);
    Item::new(
        (thing.key, 0),
        Affine2::from_translation(thing.at),
        clip,
        look,
    )
}

/// Some panes of glass in front of some of the things, which move, too
fn with_glass(items: Vec<Item>, step: u32, seed: u64) -> Vec<Item> {
    let part = IRect::new(0, 0, 190, 150);
    let capture = Capture {
        to: vec![(5, 3.0), (6, 1.0)],
    };
    let pane = |i: u64| {
        let size = vec2(24.0, 18.0);
        let steps = if i == 1 { step as f32 } else { 0.0 };
        let at = vec2(20.0 + 50.0 * i as f32, 90.0 - 30.0 * i as f32 + 4.0 * steps);
        let glass = Group {
            cross: 0.0,
            tilt: None,
            size,
            content: None,
            opaque: Opaque::default(),
            to_node: Affine2::from_translation(-size / 2.0),
            node: RoundBox {
                min: -size / 2.0,
                max: size / 2.0,
                corners: Corners::all(6.0),
            },
            opacity: 1.0,
            clips_corners: false,
            emerge: 1.0,
            is_emerge_flat: false,
            curl: None,
            backdrop: Some(Backdrop {
                image: 5,
                at: (-at, vec2(190.0, 150.0)),
                saturate: 1.2,
                is_inverted: false,
                refraction: 4.0,
                bevel: 5.0,
                ripple: 0.0,
                mirroring: None,
                glass: None,
            }),
            shadow: None,
            outer: (Vec4::ZERO, 0.0),
            inner: (Vec4::ZERO, 0.0),
            is_light: true,
            unit: 1.0,
        };
        let place = Affine2::from_translation(at);
        let look = Look::Group(Box::new(glass));
        Item::new((2000 + i, 0), place, Clip::all(), look)
    };
    let mut new = items;
    let at = new.len() * (seed as usize % 3) / 2;
    new.insert(at, Item::capture((2000, 0), part, capture));
    (0..3).for_each(|i| new.insert(at + 1 + i, pane(i as u64)));
    new
}

fn all(items: &[Item], options: &Options) -> Pixmap {
    let mut target = Pixmap::new(SIZE);
    let damage = Region::from(target.rect());
    paint(items, &damage, &mut target, &mut Surfaces::new(), options);
    target
}

#[test]
fn what_changes_is_enough() {
    let options = Options {
        clear: 0xff20_2020,
        ..Options::default()
    };
    let (mut copied, mut flipped) = (0, 0);
    for seed in 1..240 {
        let random = &mut Random(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        let mut next = 0;
        let mut add = |random: &mut Random| {
            next += 1;
            thing(random, next)
        };
        let count = 4 + random.below(14);
        let mut things: Vec<Thing> = (0..count).map(|_| add(random)).collect();
        let drawn = |things: &[Thing], step: u32| {
            let items: Vec<Item> = things.iter().map(item).collect();
            match seed % 2 {
                0 => with_glass(items, step, seed),
                _ => items,
            }
        };
        let mut old = drawn(&things, 0);
        let mut picture = all(&old, &options);
        for step in 0..12_u32 {
            if random.chance(70) {
                let by = vec2(0.0, random.below(21) as f32 - 10.0);
                let scrolled = things.iter_mut().filter(|t| t.scrolls);
                scrolled.for_each(|t| t.at += by);
            }
            if random.chance(20) {
                let at = random.below(things.len() as u32) as usize;
                things[at].color = Vec4::new(0.9, 0.2, 0.1, 1.0);
            }
            if random.chance(15) && things.len() > 2 {
                things.remove(random.below(things.len() as u32) as usize);
            }
            if random.chance(15) {
                let at = random.below(things.len() as u32) as usize;
                things.insert(at, add(random));
            }
            if random.chance(10) {
                let last = things.len() - 1;
                things.swap(0, last);
            }
            let new = drawn(&things, step + 1);
            let change = changes(&old, &new, picture.rect(), true);
            flipped += change.flips.len();
            if let Some((to, by)) = &change.shift {
                copied += 1;
                picture.shift(to, *by);
            }
            flip(&change.flips, &mut picture);
            paint(
                &new,
                &change.damage,
                &mut picture,
                &mut Surfaces::new(),
                &options,
            );
            let right = all(&new, &options);
            let wrong = right.pixels.iter().zip(&picture.pixels);
            let wrong = wrong.enumerate().find(|(_, (a, b))| a != b);
            if let Some((i, (a, b))) = wrong {
                let place = (i as u32 % SIZE.x, i as u32 / SIZE.x);
                panic!("{seed}/{step} at {place:?}: {b:08x}, not {a:08x}");
            }
            old = new;
        }
    }
    assert!(copied > 50 && flipped > 50, "{copied} {flipped}");
}

#[test]
fn threads_draw_the_same() {
    let random = &mut Random(77);
    let things: Vec<Item> = (1..40).map(|i| item(&thing(random, i))).collect();
    let one = all(&things, &Options::default());
    let four = Options {
        threads: 4,
        ..Options::default()
    };
    // More pixels than one thread would do on its own
    let many: Vec<Item> = (0..12)
        .flat_map(|round| {
            things.iter().cloned().map(move |mut t| {
                t.key.1 = round;
                t
            })
        })
        .collect();
    assert_eq!(all(&things, &four), one);
    assert_eq!(all(&many, &four), all(&many, &Options::default()));
}

#[test]
fn glass_sees_what_is_behind_it() {
    let back = Thing {
        key: 1,
        at: Vec2::ZERO,
        size: vec2(100.0, 160.0),
        kind: 0,
        color: Vec4::ONE,
        scrolls: false,
        clip: None,
    };
    let front = Thing {
        key: 9,
        at: vec2(60.0, 60.0),
        size: vec2(20.0, 20.0),
        color: Vec4::new(1.0, 0.0, 0.0, 1.0),
        ..back.clone()
    };
    let part = IRect::new(30, 40, 170, 120);
    let capture = Capture { to: vec![(5, 6.0)] };
    let glass = Group {
        cross: 0.0,
        tilt: None,
        size: vec2(100.0, 50.0),
        content: None,
        opaque: Opaque::default(),
        to_node: Affine2::from_translation(vec2(-50.0, -25.0)),
        node: RoundBox {
            min: vec2(-50.0, -25.0),
            max: vec2(50.0, 25.0),
            corners: Corners::all(8.0),
        },
        opacity: 1.0,
        clips_corners: false,
        emerge: 1.0,
        is_emerge_flat: false,
        curl: None,
        backdrop: Some(Backdrop {
            image: 5,
            at: (vec2(-20.0, -15.0), vec2(140.0, 80.0)),
            saturate: 1.0,
            is_inverted: false,
            refraction: 0.0,
            bevel: 16.0,
            ripple: 0.0,
            mirroring: None,
            glass: None,
        }),
        shadow: None,
        outer: (Vec4::ZERO, 0.0),
        inner: (Vec4::ZERO, 0.0),
        is_light: true,
        unit: 1.0,
    };
    let place = Affine2::from_translation(vec2(50.0, 55.0));
    let items = [
        item(&back),
        Item::capture((2, 0), part, capture),
        Item::new((3, 0), place, Clip::all(), Look::Group(Box::new(glass))),
        item(&front),
    ];
    let options = Options {
        clear: 0xff00_0000,
        ..Options::default()
    };
    let right = all(&items, &options);
    let at = |x, y| right.get(x, y).unwrap() & 0xff;
    assert_eq!(at(20, 80), 255);
    assert!(at(52, 90) > 250, "{}", at(52, 90));
    assert!(at(99, 90) > 100 && at(99, 90) < 240, "it is blurred");
    assert!(at(145, 90) < 5);
    assert_eq!(right.get(70, 70), Some(0xffff_0000));
    // Drawing only a bit of it again changes nothing.
    let mut picture = right.clone();
    let damage = Region::from(IRect::new(65, 65, 68, 68));
    let drawn = paint(
        &items,
        &damage,
        &mut picture,
        &mut Surfaces::new(),
        &options,
    );
    assert!(drawn.contains(&IRect::new(47, 52, 153, 108)));
    assert_eq!(picture, right);
}

/// A window with a border, which is in front of a list that scrolls in it, and a button that always has another color
#[test]
fn scrolling_draws_little() {
    let clip = Clip {
        rect: IRect::new(10, 20, 190, 150),
        shapes: Vec::new(),
    };
    let one = |key, at: Vec2, size: Vec2, kind, clip: Option<&Clip>, color| {
        item(&Thing {
            key,
            at,
            size,
            kind,
            color,
            scrolls: false,
            clip: clip.cloned(),
        })
    };
    let (gray, blue) = (Vec4::new(0.2, 0.2, 0.2, 1.0), Vec4::new(0.1, 0.2, 0.9, 1.0));
    let drawn = |y: f32| {
        let mut items = vec![one(3, vec2(5.0, 5.0), vec2(190.0, 150.0), 0, None, gray)];
        for i in 0..20_u64 {
            let at = vec2(20.0, 20.0 + 12.0 * i as f32 - y);
            items.push(one(10 + i, at, vec2(70.0, 10.0), 5, Some(&clip), blue));
        }
        let color = Vec4::new(y / 100.0, 0.5, 0.5, 1.0);
        items.push(one(60, vec2(100.0, 60.0), vec2(20.0, 10.0), 0, None, color));
        items.push(one(90, vec2(5.0, 5.0), vec2(190.0, 150.0), 3, None, blue));
        items
    };
    let change = changes(&drawn(20.0), &drawn(24.0), IRect::new(0, 0, 200, 160), true);
    let (to, by) = change.shift.expect("nothing has moved");
    assert_eq!(by, glam::IVec2::new(0, -4));
    assert!(to.area() > 6000, "{}", to.area());
    assert!(change.damage.area() < 1500, "{}", change.damage.area());
}

#[test]
fn corners_that_are_cut_off_show_what_is_behind() {
    let size = vec2(100.0, 50.0);
    let group = |clips_corners| Group {
        tilt: None,
        size,
        content: Some((7, Vec2::ZERO, size)),
        opaque: Opaque(vec![(Vec2::ZERO, size)]),
        to_node: Affine2::from_translation(-size / 2.0),
        node: RoundBox {
            min: -size / 2.0,
            max: size / 2.0,
            corners: Corners::all(10.0),
        },
        cross: 0.0,
        opacity: 1.0,
        clips_corners,
        emerge: 1.0,
        is_emerge_flat: false,
        curl: None,
        backdrop: None,
        shadow: None,
        outer: (Vec4::ZERO, 0.0),
        inner: (Vec4::ZERO, 0.0),
        is_light: true,
        unit: 1.0,
    };
    let covered = |clips| {
        let place = Affine2::from_translation(vec2(20.0, 30.0));
        let look = Look::Group(Box::new(group(clips)));
        let mut region = Region::default();
        let all = Item::new((1, 0), place, Clip::all(), look).covers();
        all.into_iter().for_each(|r| region.add(r));
        region
    };
    let whole = IRect::new(20, 30, 120, 80);
    assert_eq!(covered(false).area(), whole.area());
    let cut = covered(true);
    assert!(cut.area() > whole.area() * 9 / 10, "{}", cut.area());
    for (x, y) in [(20, 30), (118, 30), (20, 78), (118, 78)] {
        let corner = IRect::new(x, y, x + 2, y + 2);
        assert!(cut.rects().iter().all(|r| r.intersect(&corner).is_empty()));
    }
}
