use byo_raster::Pixmap;

use super::painter::{Painter, draw};
use super::*;
use crate::frame::FrameRequests;
use crate::render::skip::{Drawn, NeedsFrame};
use crate::screens::MainCamera;
use crate::screenshot::ScreenshotRequests;
use crate::tests::{STACKS, app, send, wait_for_letters};

/// An app that draws into memory, in the size of its window
fn drawing(software: Software) -> App {
    let mut app = app();
    app.init_resource::<NeedsFrame>()
        .init_resource::<Drawn>()
        .init_resource::<FrameRequests>()
        .init_resource::<ScreenshotRequests>();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera>>();
    let camera = cameras.iter(world).next().expect("there is one");
    world.entity_mut(camera).insert(MainCamera);
    software.build(&mut app);
    app.update();
    app
}

fn main(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<MainCamera>>();
    cameras.single(world).expect("there is one")
}

/// What was drawn bit by bit
fn picture(app: &mut App) -> Pixmap {
    let main = main(app);
    let painter = app.world().non_send::<Painter>();
    painter.picture(main).expect("it was drawn").clone()
}

/// What one sees of that, which is the same if there are all colors
fn shown(app: &mut App) -> Pixmap {
    let shown = app.world().non_send::<Painter>().shown().cloned();
    shown.unwrap_or_else(|| picture(app))
}

/// Both from the start, by someone who knows nothing about what was before
fn whole(app: &mut App) -> [Pixmap; 2] {
    let software = app.world().resource::<Software>().clone();
    let world = app.world_mut();
    let old = world.remove_non_send::<Painter>();
    world.insert_non_send(Painter::new(&software));
    draw(world);
    let new = [picture(app), shown(app)];
    app.world_mut().insert_non_send(old.expect("it was there"));
    new
}

fn check(app: &mut App, what: &str) {
    let (own, new) = ([picture(app), shown(app)], whole(app));
    for (own, new) in own.iter().zip(&new) {
        assert_eq!(own.size(), new.size());
        let width = own.size().x as usize;
        let pairs = own.pixels.iter().zip(&new.pixels).enumerate();
        let other: Vec<_> = pairs.filter(|(_, (a, b))| a != b).collect();
        if let Some((i, (a, b))) = other.first() {
            let (x, y, count) = (i % width, i / width, other.len());
            panic!("{what}: {count} are others, such as {x}, {y}: {a:08x} instead of {b:08x}");
        }
    }
}

const STEPS: [&str; 15] = [
    "+view a class=\"absolute left-0 top-0 w-[600px] h-[500px] bg-white rounded-2xl shadow-lg p-4 flex flex-col\" {
       +view b class=\"w-40 h-20 bg-gradient-to-r from-red-500 to-blue-500 rounded-lg shrink-0\"
       +view list class=\"w-80 h-60 overflow-y-scroll flex flex-col bg-zinc-100 shrink-0\" {
         +view l1 class=\"w-full h-24 bg-green-500 border-2 border-black shrink-0\"
         +view l2 class=\"w-full h-24 bg-amber-500 shrink-0\"
         +view l3 class=\"w-full h-48 bg-sky-500 rounded-xl shrink-0\" } }",
    "+view g class=\"absolute left-[300px] top-[100px] w-60 h-60 rounded-3xl bg-white/20 backdrop-blur-lg\" {
       +view g1 class=\"w-10 h-10 m-4 bg-red-500 rotate-12\" }",
    "+view o class=\"absolute left-[500px] top-[300px] w-60 h-60 opacity-50 drop-shadow-lg flex flex-row\" {
       +view o1 class=\"w-32 h-32 bg-blue-500 rounded-full\" +view o2 class=\"w-32 h-32 bg-lime-500 -ml-10\" }",
    "@view b class=\"w-40 h-20 bg-black rounded-lg shrink-0\"",
    ".scroll-to list y=70",
    "@view g1 class=\"w-12 h-10 m-4 bg-red-500 rotate-45\"",
    "@view o1 class=\"w-32 h-32 bg-pink-500 rounded-full\"",
    "@view o class=\"absolute left-[420px] top-[280px] w-60 h-60 opacity-80 drop-shadow-lg flex flex-row\"",
    "@view o2 class=\"w-20 h-32 bg-lime-500 -ml-10\"",
    "@view a class=\"absolute left-[30px] top-[20px] w-[600px] h-[500px] bg-white rounded-2xl shadow-lg p-4 flex flex-col\"",
    "@view g hidden",
    "-view o",
    "+view i class=\"absolute left-[200px] top-[80px] w-60 h-40 backdrop-invert\" +view r class=\"absolute left-[100px] top-[50px] w-80 h-60\" edges=\"inverted, dotted inverted\"",
    "@view i class=\"absolute left-[230px] top-[90px] w-60 h-40 backdrop-invert\"",
    "@view r class=\"absolute left-[130px] top-[60px] w-60 h-60\" @view i class=\"absolute left-[230px] top-[90px] w-60 h-40 rounded-lg backdrop-invert\"",
];

#[test]
fn what_is_drawn_bit_by_bit_is_the_same() {
    let simple = Software {
        is_direct: true,
        is_simple: true,
        ..default()
    };
    let direct = Software {
        is_direct: true,
        ..default()
    };
    let plain = Software {
        is_plain: true,
        ..default()
    };
    for software in [Software::default(), plain, direct, simple] {
        let mut app = drawing(software.clone());
        for step in STEPS {
            send(&mut app, step);
            app.update();
            check(&mut app, &format!("{software:?}: {step}"));
        }
    }
}

#[test]
fn without_effects_both_ways_are_the_same() {
    let scene = STEPS[0];
    let pictures = [false, true].map(|is_direct| {
        let mut app = drawing(Software {
            is_direct,
            ..default()
        });
        send(&mut app, scene);
        app.update();
        picture(&mut app)
    });
    assert!(pictures[0] == pictures[1]);
    let colors = pictures[0]
        .pixels
        .iter()
        .collect::<std::collections::HashSet<_>>();
    assert!(colors.len() > 50, "only {}", colors.len());
}

#[test]
fn what_is_only_cut_off_at_two_sides_is_there_if_it_is_scaled() {
    for (side, scale) in [("x", 90), ("y", 90), ("x", 50)] {
        let mut app = drawing(Software::default());
        let scene = format!(
            "+view a class=\"absolute left-0 top-0 w-40 h-40 scale-{scale}\" {{
               +view b class=\"w-20 h-20 overflow-{side}-hidden\" {{ +view c class=\"w-40 h-40 bg-white shrink-0\" }} }}"
        );
        send(&mut app, &scene);
        app.update();
        let picture = picture(&mut app);
        let white = picture.pixels.iter().filter(|p| **p == 0xffff_ffff).count();
        // At least what isn't cut off in any case, without its edges
        let least = (78 * scale / 100) * (78 * scale / 100);
        assert!(white >= least, "{side} {scale}: {white} instead of {least}");
    }
}

#[test]
fn what_is_inverted() {
    let direct = Software {
        is_direct: true,
        ..default()
    };
    for software in [Software::default(), direct] {
        let mut app = drawing(software);
        let at = |app: &mut App, x: u32| {
            let picture = picture(app);
            picture.pixels[(20 * picture.size().x + x) as usize]
        };
        let scene = "+view a class=\"absolute left-0 top-0 w-40 h-10 bg-[#008080]\" +view c class=\"absolute left-40 top-0 w-40 h-10 bg-[#c0c0c0]\"
             +view i class=\"absolute left-20 top-0 w-40 h-10 backdrop-invert\" { +view t class=\"w-5 h-10 bg-white\" }";
        send(&mut app, scene);
        app.update();
        let found = [10, 90, 120, 180, 300].map(|x| at(&mut app, x));
        let right = [
            0xff00_8080,
            0xffff_ffff,
            0xffff_7f7f,
            0xff3f_3f3f,
            0xffc0_c0c0,
        ];
        assert_eq!(found, right);
        send(&mut app, "@view i class=\"hidden\"");
        app.update();
        let found = [90, 120, 180].map(|x| at(&mut app, x));
        assert_eq!(found, [0xff00_8080, 0xff00_8080, 0xffc0_c0c0]);
    }
}

#[test]
fn letters_of_whole_pixels_are_even() {
    use bevy::text::hard::HardCx;
    for name in ["Inter", "JetBrainsMono", "LiberationSans-Regular"] {
        let path = format!(
            "{}/../../assets/fonts/{name}.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).unwrap();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let mut hard = HardCx::default();
        for size in 11..=24 {
            // How many pixels wide each upright stroke is that the lower half of these has
            let mut strokes = |c: char| {
                let id = face.glyph_index(c).unwrap().0;
                let glyph = hard.glyph((&data, 1, 0), size as f32, &[], id).unwrap();
                let width = glyph.width as usize;
                let row = (-glyph.top - size / 4) as usize;
                let row = &glyph.pixels[row * width..][..width];
                let all = row.split(|is_on| !is_on).map(<[bool]>::len);
                all.filter(|length| *length > 0).collect::<Vec<_>>()
            };
            let usual = strokes('H')[0];
            for (c, count) in [('H', 2), ('n', 2), ('h', 2), ('m', 3), ('I', 1), ('p', 2)] {
                // Those have serifs, or are narrower.
                if name == "JetBrainsMono" && matches!(c, 'I' | 'm') {
                    continue;
                }
                assert_eq!(strokes(c), vec![usual; count], "{name} {size} {c}");
            }
        }
    }
}

/// The corners of a large bold B are where its stem is, and nothing sticks out of round letters.
#[test]
fn large_letters_have_straight_edges() {
    use bevy::text::{hard::HardCx, tuned::Tuned};
    for name in ["Inter", "LiberationSans-Bold"] {
        let data = font(name);
        let mut face = ttf_parser::Face::parse(&data, 0).unwrap();
        face.set_variation(ttf_parser::Tag::from_bytes(b"wght"), 700.0);
        let coords = face.variation_coordinates().iter().map(|c| c.get());
        let coords: Vec<i16> = coords.collect();
        let mut hard = HardCx::default();
        hard.tuned = std::sync::Arc::new(Tuned::new(crate::font::folders_of_tuned()));
        for size in 18..=40 {
            let mut rows = |c: char| -> Vec<Vec<bool>> {
                let id = face.glyph_index(c).unwrap().0;
                let glyph = hard.glyph((&data, 1, 0), size as f32, &coords, id).unwrap();
                let rows = glyph.pixels.chunks_exact(glyph.width as usize);
                rows.filter(|row| row.contains(&true))
                    .map(<[bool]>::to_vec)
                    .collect()
            };
            for c in "BDEFHKLPR".chars() {
                let rows = rows(c);
                let first = |row: &Vec<bool>| row.iter().position(|is_on| *is_on);
                let is_straight = rows.iter().all(|row| first(row) == first(&rows[0]));
                assert!(is_straight, "{name} {size} {c}: {rows:?}");
            }
            for c in "OSaeos".chars() {
                let rows = rows(c);
                for row in [&rows[0], &rows[rows.len() - 1]] {
                    let count = row.iter().filter(|is_on| **is_on).count();
                    assert!(count >= 3, "{name} {size} {c}: {rows:?}");
                }
            }
        }
    }
}

#[test]
fn letters_of_whole_pixels_have_no_holes() {
    use bevy::text::hard::HardCx;
    for name in ["Inter", "JetBrainsMono", "LiberationSans-Regular"] {
        let path = format!(
            "{}/../../assets/fonts/{name}.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).unwrap();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        // Regular and bold, as far as the font has that
        let axes: Vec<_> = face.variation_axes().into_iter().collect();
        let bold = axes.iter().map(
            |axis| match axis.tag == ttf_parser::Tag::from_bytes(b"wght") {
                true => 1 << 13,
                false => 0,
            },
        );
        let bold: Vec<i16> = bold.collect();
        for (id, coords) in [(1, &[][..]), (2, &bold[..])] {
            let mut hard = HardCx::default();
            for size in 11..=24 {
                for c in "ABCDEFGHKLMNOPRSTUVWXYZabcdefghklmnopqrstuvwxyz0123456789".chars() {
                    let glyph = face.glyph_index(c).unwrap().0;
                    let glyph = hard
                        .glyph((&data, id, 0), size as f32, coords, glyph)
                        .unwrap();
                    // The zero of that one has a line in it.
                    if (name, c) != ("JetBrainsMono", '0') {
                        assert_eq!(parts(&glyph), 1, "{name} {coords:?} {size} {c}");
                    }
                    // Where slanted strokes of one pixel meet, there are no lumps. That font
                    // is too narrow for a W without them.
                    if coords.is_empty()
                        && size < 17
                        && name != "JetBrainsMono"
                        && "NVWvw".contains(c)
                    {
                        let width = glyph.width as usize;
                        let has = |i: usize| glyph.pixels.get(i).is_some_and(|is_on| *is_on);
                        let is_lump = |i| [i, i + 1, i + width, i + width + 1].into_iter().all(has);
                        let found = (0..glyph.pixels.len()).any(is_lump);
                        assert!(!found, "{name} {size} {c}");
                    }
                }
            }
        }
    }
}

/// A font of ours
fn font(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../../assets/fonts/{name}.ttf",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

#[test]
fn letters_with_equal_halves_lose_nothing() {
    for name in ["Inter", "SourceSerif4", "LiberationMono-Regular"] {
        let data = font(name);
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let mut hard = bevy::text::hard::HardCx::default();
        for (size, c) in (11..=24).flat_map(|size| "T+AVIo".chars().map(move |c| (size, c))) {
            let id = face.glyph_index(c).unwrap().0;
            let glyph = hard.glyph((&data, 1, 0), size as f32, &[], id).unwrap();
            let rows = glyph.pixels.chunks_exact(glyph.width as usize);
            let rows: Vec<_> = rows.map(|row| row.contains(&true)).collect();
            let inner = rows.iter().skip_while(|is_on| !**is_on);
            let count = inner.take_while(|is_on| **is_on).count();
            let all = rows.iter().filter(|is_on| **is_on).count();
            assert!(count == all && count > 3, "{name} {size} {c}");
        }
    }
}

#[test]
fn letters_of_whole_pixels_do_not_touch() {
    use bevy::text::tuned::Tuned;
    use parley::WholeAdvances;
    let ours = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/tuned");
    let tuned = std::sync::Arc::new(Tuned::new(vec![ours.into()]));
    let mut hard = bevy::text::hard::HardCx::default();
    hard.tuned = tuned.clone();
    let text: Vec<char> = "mnrnlmillwvWMAVxsxyoTtfi".chars().collect();
    for name in ["LiberationSans-Bold", "SourceSerif4", "LiberationMono-Bold"] {
        let data = font(name);
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let font = parley::FontData::new(data.clone().into(), 0);
        let glyphs: Vec<u16> = text
            .iter()
            .map(|c| face.glyph_index(*c).unwrap().0)
            .collect();
        let ids: Vec<u32> = glyphs.iter().map(|id| u32::from(*id)).collect();
        for size in 11..=16 {
            let usual = |id: &u16| {
                let wide = face.glyph_hor_advance(ttf_parser::GlyphId(*id)).unwrap();
                (f32::from(wide) * size as f32 / f32::from(face.units_per_em())).round()
            };
            let before: Vec<f32> = glyphs.iter().map(usual).collect();
            let mut advances = before.clone();
            tuned.change(&font, size as f32, &[], &ids, &mut advances);
            if name.contains("Mono") {
                assert_eq!(advances, before);
                continue;
            }
            // All in one picture have as many parts as by themselves.
            let (mut x, mut parts) = (0, 0);
            let (wide, high) = (600, 40);
            let mut all = vec![false; wide * high];
            for (id, advance) in glyphs.iter().zip(&advances) {
                let glyph = hard
                    .glyph((&data, font.data.id(), 0), size as f32, &[], *id)
                    .unwrap();
                parts += glyph.parts(true);
                let on = glyph.pixels.iter().enumerate().filter(|(_, is_on)| **is_on);
                for (i, _) in on {
                    let at = (i % glyph.width as usize, i / glyph.width as usize);
                    let column = (x + 5 + glyph.left) as usize + at.0;
                    all[(glyph.top + 25) as usize * wide + at.1 * wide + column] = true;
                }
                x += *advance as i32;
            }
            let mut picture = hard
                .glyph((&data, font.data.id(), 0), 11.0, &[], glyphs[0])
                .unwrap();
            (picture.width, picture.height, picture.pixels) = (wide as u32, high as u32, all);
            assert_eq!(picture.parts(true), parts, "{name} {size}");
        }
    }
}

/// Chinese, Japanese and Korean get letters from a font that is made for the size, whatever theirs is.
#[test]
fn fonts_of_pixels_stand_in_for_others() {
    use bevy::text::hard::{HardCx, HardGlyph};
    use bevy::text::tuned::Tuned;
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/tuned");
    let tuned = std::sync::Arc::new(Tuned::new(vec![folder.into()]));
    let mut ids = 0;
    let mut glyph = |is_tuned: bool, font: &str, size: f32| -> HardGlyph {
        let data = std::fs::read(format!("{folder}/pixels/ByoPixel{font}.otf")).unwrap();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let id = face.glyph_index('電').unwrap().0;
        let mut cx = HardCx::default();
        if is_tuned {
            cx.tuned = tuned.clone();
        }
        ids += 1;
        cx.glyph((&data, ids, 0), size, &[], id).unwrap()
    };
    // At 16 pixels, this one is right itself.
    assert_eq!(glyph(true, "JP-16", 16.0), glyph(false, "JP-16", 16.0));
    // It isn't at 12, and looks like one that is made for that.
    let small = glyph(true, "JP-16", 12.0);
    // Without what is empty around it
    let pixels = |g: &HardGlyph| {
        let all = (0..).zip(&g.pixels).filter(|(_, is_on)| **is_on);
        let all: Vec<(u32, u32)> = all.map(|(i, _)| (i % g.width, i / g.width)).collect();
        let left = all.iter().map(|at| at.0).min().unwrap();
        let top = all.iter().map(|at| at.1).min().unwrap();
        let all = all.into_iter().map(|(x, y)| (x - left, y - top));
        all.collect::<Vec<_>>()
    };
    let right = ["JP-12", "SC-12", "TC-12"].map(|font| pixels(&glyph(false, font, 12.0)));
    assert!(right.contains(&pixels(&small)));
    assert_ne!(pixels(&small), pixels(&glyph(false, "JP-16", 12.0)));
}

#[test]
fn letters_drawn_by_hand_are_right() {
    let ours = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/tuned");
    assert_eq!(bevy::text::tuned::mistakes(ours.as_ref()), [""; 0]);
}

#[test]
fn no_letter_loses_its_accent() {
    use bevy::text::{hard::HardCx, tuned::Tuned};
    let mut hard = HardCx::default();
    hard.tuned = std::sync::Arc::new(Tuned::new(crate::font::folders_of_tuned()));
    let fonts = ["Inter", "LiberationSans-Regular", "LiberationMono-Regular"];
    for (i, name) in fonts.into_iter().enumerate() {
        let data = font(name);
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        for size in [11.0, 12.0, 13.0, 14.0, 16.0] {
            for (base, accented) in ["dď", "lľ", "tť", "LĽ", "eé", "cç", "aą"].map(|p| {
                let mut all = p.chars();
                (all.next().unwrap(), all.next().unwrap())
            }) {
                let mut glyph = |c| {
                    let id = face.glyph_index(c).unwrap().0;
                    hard.glyph((&data, i as u64, 0), size, &[], id).unwrap()
                };
                let (own, other) = (glyph(base), glyph(accented));
                assert_ne!(own.pixels, other.pixels, "{name} {size}: {accented}");
            }
        }
    }
}

#[test]
fn letters_can_be_drawn_by_hand() {
    use bevy::text::{hard::HardCx, tuned::Tuned};
    use parley::WholeAdvances;
    let folder = std::env::temp_dir().join(format!("byo-tuned-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = "u+0065:\n    @@@@\n    @@@@\n\n    left-bearing: 1\n    right-bearing: 9\n\
        \n'T':\n    @@@\n    .@.\n\n    left-bearing: 0\n    right-kerning:\n        'o' -3\n\
        \nu+0301:\n    @\n    @\n\n    shift-up: 1\n\
        \n'l':\n"
        .to_owned()
        + &"    @@\n".repeat(9)
        + "\n    left-bearing: 1\n";
    std::fs::write(folder.join("Inter-400-13.yaff"), file).unwrap();
    std::fs::write(folder.join("Inter.strokes"), "Inter 400 20 =4 # thick\n").unwrap();
    assert_eq!(bevy::text::tuned::mistakes(&folder), [""; 0]);
    let tuned = std::sync::Arc::new(Tuned::new(vec![folder.clone()]));
    let mut hard = HardCx::default();
    hard.tuned = tuned.clone();
    let data = font("Inter");
    let face = ttf_parser::Face::parse(&data, 0).unwrap();
    let id = |c| face.glyph_index(c).unwrap().0;
    let font = parley::FontData::new(data.clone().into(), 0);
    let mut glyph = |c, size| {
        let key = (&data[..], font.data.id(), 0);
        hard.glyph(key, size, &[], id(c)).unwrap()
    };
    assert_eq!(glyph('e', 13.0).pixels, [true; 8]);
    // The accent is above the new letter, with a row between them.
    let accented = glyph('é', 13.0);
    assert_eq!((accented.left, accented.top, accented.height), (1, -5, 5));
    let first: Vec<_> = accented
        .pixels
        .chunks(4)
        .map(|row| row.iter().filter(|p| **p).count())
        .collect();
    assert_eq!(first, [1, 1, 0, 4, 4]);
    // That of these is next to the letter.
    let (l, with_caron) = (glyph('l', 13.0), glyph('ľ', 13.0));
    assert_eq!((l.width, l.height), (2, 9));
    assert!(with_caron.width > l.width && with_caron.left == l.left);
    // Another size stays as it is, and strokes follow the rule.
    assert_ne!(glyph('e', 14.0).pixels.len(), 8);
    let thick = glyph('I', 20.0);
    let row = thick.pixels.chunks(thick.width as usize).nth(6).unwrap();
    assert_eq!(row.iter().filter(|is_on| **is_on).count(), 4);
    let glyphs = ['e', 'é', 'T', 'ó', 'x'].map(|c| u32::from(id(c)));
    let usual = |c| {
        let wide = f32::from(face.glyph_hor_advance(ttf_parser::GlyphId(id(c))).unwrap());
        (wide * 13.0 / f32::from(face.units_per_em())).round()
    };
    let mut advances = ['e', 'é', 'T', 'ó', 'x'].map(usual);
    tuned.change(&font, 13.0, &[], &glyphs, &mut advances);
    assert_eq!(
        advances,
        [14.0, 14.0, usual('T') - 3.0, usual('ó'), usual('x')]
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// How many parts of a letter don't touch each other, not even at a corner
fn parts(glyph: &bevy::text::hard::HardGlyph) -> usize {
    let (width, height) = (glyph.width as i32, glyph.height as i32);
    let mut left = glyph.pixels.clone();
    let mut count = 0;
    while let Some(first) = left.iter().position(|is_on| *is_on) {
        count += 1;
        left[first] = false;
        let mut next = vec![first as i32];
        while let Some(at) = next.pop() {
            let (x, y) = (at % width, at / width);
            for (x, y) in (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y))) {
                let is_there = x >= 0 && y >= 0 && x < width && y < height;
                if is_there && std::mem::take(&mut left[(y * width + x) as usize]) {
                    next.push(y * width + x);
                }
            }
        }
    }
    count
}

#[test]
fn flags() {
    let parse = |flags: &str, has_gpu: bool| {
        let args: Vec<String> = flags.split_whitespace().map(str::to_owned).collect();
        Software::from_args(&args, || has_gpu)
    };
    match cfg!(feature = "gpu") {
        true => {
            assert_eq!(parse("--headless", true), Ok(None));
            assert_eq!(parse("--gpu", false), Ok(None));
        }
        false => {
            assert_eq!(parse("--headless", true), Ok(Some(Software::default())));
            assert!(parse("--gpu", true).is_err());
        }
    }
    assert_eq!(parse("", false), Ok(Some(Software::default())));
    assert_eq!(parse("--software", true), Ok(Some(Software::default())));
    let found = parse("--eink=mono --fullscreen", true).unwrap().unwrap();
    assert!(found.is_direct && found.is_simple && found.paper == Some(Screen::Mono));
    assert!(parse("--software=plain", true).unwrap().unwrap().is_plain);
    assert!(parse("--software=fast", true).is_err());
    assert!(parse("--eink=pink", true).is_err());
    let colors = |flags| parse(flags, true).map(|s| s.and_then(|s| s.paper));
    assert_eq!(colors("--colors=565"), Ok(Some(Screen::Bits(5, 6, 5))));
    assert_eq!(colors("--colors=256"), Ok(Some(Screen::Indexed)));
    assert_eq!(colors("--colors=all"), Ok(None));
    assert!(colors("--colors=many").is_err() && colors("--colors").is_err());
    let Ok(Some(Screen::Inks(inks))) = colors("--eink=inks:black,white,orange") else {
        panic!("there are inks");
    };
    assert_eq!(inks.all().len(), 3);
    let fast = parse("--software=direct --colors=mono", true);
    assert!(fast.is_ok_and(|s| s.is_some_and(|s| s.is_direct && !s.is_eink && !s.is_simple)));
}

#[test]
fn shadows_are_crisp_with_few_colors() {
    let mut app = drawing(Software {
        paper: Some(Screen::Mono),
        ..default()
    });
    let view = |shadow: &str| {
        format!(
            "+view w class=\"absolute left-0 top-0 w-full h-full bg-white\"
             +view a class=\"absolute left-10 top-10 w-20 h-20 bg-white\" box-shadow=\"{shadow}\""
        )
    };
    // The box ends at 120, 120, and its shadow so many pixels after that.
    for (shadow, wide) in [
        ("0 22px 70px rgba(0,0,0,0.8)", 4),
        ("0 10px 30px rgba(0,0,0,0.5)", 2),
        ("0 1px 3px rgba(0,0,0,0.8)", 0),
    ] {
        send(&mut app, &view(shadow));
        app.update();
        let picture = picture(&mut app);
        let is_black = |x: u32, y: u32| picture.row(y)[x as usize] == 0xff00_0000;
        for y in [70, 71] {
            let found: Vec<u32> = (100..140).filter(|x| is_black(*x, y)).collect();
            assert_eq!(found.len(), wide / 2, "{shadow}: {found:?}");
            assert!(found.iter().all(|x| (120..120 + wide as u32).contains(x)));
        }
        assert!(!(0..40).any(|x| is_black(x, 70)), "nothing at the left");
        check(&mut app, shadow);
    }
}

#[test]
fn bubbles_have_a_line_below() {
    bubbles_have_a_line(true);
    bubbles_have_a_line(false);
}

fn bubbles_have_a_line(is_plain: bool) {
    let mut app = drawing(Software {
        paper: Some(Screen::Mono),
        is_plain,
        ..default()
    });
    let view = |class: &str| {
        format!(
            "+view w class=\"absolute left-0 top-0 w-full h-full bg-white\"
             +view a class=\"absolute left-10 top-10 w-20 h-20 bg-white {class}\""
        )
    };
    for (class, line) in [("bubble", 2), ("bubble-0", 0)] {
        send(&mut app, &view(class));
        app.update();
        let picture = picture(&mut app);
        let black = |at: [(u32, u32); 2]| {
            let found = at.map(|(x, y)| picture.row(y)[x as usize] == 0xff00_0000);
            found.into_iter().filter(|is_black| *is_black).count()
        };
        // The box ends at 120, 120.
        assert_eq!(black([(120, 80), (120, 81)]), line, "{class}: right");
        assert_eq!(black([(80, 120), (81, 120)]), line, "{class}: below");
        assert_eq!(black([(121, 80), (121, 81)]), 0, "{class}: farther right");
        assert_eq!(black([(39, 80), (39, 81)]), 0, "{class}: left");
        check(&mut app, class);
    }
}

/// What is behind a dock or menu would only be dots between its letters, also if it is a layer.
#[test]
fn glass_is_solid_with_few_colors() {
    for paper in ["mono", "16"] {
        for (scheme, object) in [
            ("light", "view"),
            ("dark", "view"),
            ("light", "layer"),
            ("dark", "layer"),
        ] {
            let mut app = drawing(Software {
                paper: screen(paper).expect("it is known"),
                is_plain: true,
                ..default()
            });
            send(
                &mut app,
                &format!(
                    "+appearance a color-scheme={scheme}
                     +view w class=\"absolute left-0 top-0 w-full h-full bg-linear-to-r from-red-500 to-blue-300\" {{
                       +{object} a class=\"absolute left-10 top-10 w-40 h-20 skin-dock\" {{ +view b class=\"w-20 h-10\" }}
                     }}"
                ),
            );
            app.update();
            app.update();
            let picture = picture(&mut app);
            let first = picture.row(80)[100];
            for y in 60..100 {
                let row = &picture.row(y)[60..180];
                let is_solid = row.iter().all(|pixel| *pixel == first);
                assert!(is_solid, "{paper} {scheme} {object}: {y} {row:x?}");
            }
        }
    }
}

/// With more colors, edges are smooth, and the line is only a bit darker than what is there, also next to those of glass.
#[test]
fn bubbles_have_a_faint_line_with_more_colors() {
    for paper in [Screen::Indexed, Screen::Bits(5, 6, 5), Screen::Gray(16)] {
        for class in ["bubble", "bubble mirror-160 film-60 bg-control/50"] {
            let mut app = drawing(Software {
                paper: Some(paper.clone()),
                ..default()
            });
            send(
                &mut app,
                &format!(
                    "+appearance a color-scheme=light
                     +view w class=\"absolute left-0 top-0 w-full h-full bg-white\"
                     +view a class=\"absolute left-10 top-10 w-20 h-20 rounded-full {class}\""
                ),
            );
            app.update();
            let picture = picture(&mut app);
            let light = |at: [(u32, u32); 4]| {
                let green = at.map(|(x, y)| picture.row(y)[x as usize] >> 8 & 0xff);
                green.iter().sum::<u32>() / 4
            };
            let right = light([(120, 78), (120, 79), (120, 80), (120, 81)]);
            let farther = light([(122, 78), (122, 79), (122, 80), (122, 81)]);
            assert!((120..240).contains(&right), "{paper:?} {class}: {right}");
            assert!(farther >= 248, "{paper:?} {class}: {farther} farther right");
        }
    }
}

/// From the middle of a round one, there is only its outline and then the line, without a gap anywhere.
#[test]
fn lines_of_bubbles_touch_them() {
    for size in [20, 27, 28, 33, 44, 80] {
        let mut app = drawing(Software {
            paper: Some(Screen::Mono),
            ..default()
        });
        send(
            &mut app,
            &format!(
                "+appearance a color-scheme=light
                 +view w class=\"absolute left-0 top-0 w-full h-full bg-white\"
                 +view a class=\"absolute left-[20px] top-[20px] w-[{size}px] h-[{size}px] rounded-full bg-white border border-black bubble\""
            ),
        );
        app.update();
        let picture = picture(&mut app);
        let is_black = |x: u32, y: u32| picture.row(y)[x as usize] == 0xff00_0000;
        let middle = 20 + size / 2;
        for at in middle..20 + size {
            let row: Vec<bool> = (middle..120).map(|x| is_black(x, at)).collect();
            let column: Vec<bool> = (middle..120).map(|y| is_black(at, y)).collect();
            for line in [row, column] {
                let first = line.iter().position(|b| *b).expect("an outline");
                let last = line.iter().rposition(|b| *b).unwrap();
                let is_whole = line[first..=last].iter().all(|b| *b);
                assert!(is_whole, "{size} at {at}: {line:?}");
                assert!(last > first, "{size} at {at} has no line");
            }
        }
    }
}

/// Letters have colored edges where that makes them sharper, which are only there if a pixel is one of the display.
#[test]
fn letters_use_the_strips_of_pixels() {
    let mut app = drawing(Software::default());
    send(
        &mut app,
        "+view v class=\"w-full h-full bg-white p-4\" { +text t content=\"Willow\" class=\"text-black text-sm\" }",
    );
    app.update();
    // How many pixels have a color
    let seen = |app: &mut App, smoothing: &str| {
        let scheme = "color-scheme=light";
        send(app, &format!("+appearance a {scheme} {smoothing}"));
        app.update();
        check(app, smoothing);
        let picture = picture(app);
        let colored = picture.pixels.iter().filter(|p| {
            let [b, g, r, _] = p.to_le_bytes();
            r.abs_diff(b).max(r.abs_diff(g)) > 8
        });
        (colored.count(), picture)
    };
    let (none, _) = seen(&mut app, "");
    let (some, _) = seen(&mut app, "text-smoothing=subpixel");
    let (other, _) = seen(&mut app, "text-smoothing=subpixel-bgr");
    assert!(
        none == 0 && some > 40 && other > 40,
        "{none} {some} {other}"
    );
    // As dark as before, and the other way around for the other order. Without contrast, as that isn't the same for a pixel
    // and its parts.
    let (_, gray) = seen(&mut app, "text-contrast=0");
    let (_, rgb) = seen(&mut app, "text-contrast=0 text-smoothing=subpixel");
    let (_, bgr) = seen(&mut app, "text-contrast=0 text-smoothing=subpixel-bgr");
    let sum = |picture: &Pixmap, by: u32| -> f64 {
        let light = |p: &u32| f64::from(byo_raster::from_srgb((p >> by & 0xff) as f32 / 255.0));
        picture.pixels.iter().map(|p| 1.0 - light(p)).sum()
    };
    for by in [0, 8, 16] {
        let (gray, rgb, bgr) = (sum(&gray, by), sum(&rgb, by), sum(&bgr, 16 - by));
        assert!((rgb / gray - 1.0).abs() < 0.03, "{by}: {rgb} {gray}");
        assert!((bgr / rgb - 1.0).abs() < 0.001, "{by}: {bgr} {rgb}");
    }
    send(
        &mut app,
        "+display-settings d scale=1.25 rendering=composited",
    );
    app.update();
    assert_eq!(seen(&mut app, "text-smoothing=subpixel").0, 0);
}

/// Those that are shown larger than they were laid out are drawn in the same way, wherever they are.
#[test]
fn letters_that_are_zoomed_are_as_sharp() {
    let mut app = drawing(Software::default());
    send(
        &mut app,
        "+view v class=\"w-full h-full bg-white p-4\" { +view z class=\"w-[60px] h-[30px]\" scale=2 { +text t content=\"lllll\" class=\"text-black text-sm\" } }",
    );
    wait_for_letters(&mut app);
    // How dark each stroke is at most, and how many pixels have a color
    let seen = |app: &mut App, smoothing: &str, x: &str| {
        send(
            app,
            &format!(
                "+appearance a color-scheme=light {smoothing} @view z translate-x={x} translate-y=40"
            ),
        );
        (0..6).for_each(|_| app.update());
        check(app, smoothing);
        let picture = picture(app);
        let dark = |x: u32, y: u32| 255 - (picture.row(y)[x as usize] >> 8 & 0xff);
        let sum = |y: &u32| (0..200).map(|x| dark(x, *y)).sum::<u32>();
        let middle = (0..120).max_by_key(sum).unwrap();
        let row: Vec<u32> = (0..200).map(|x| dark(x, middle)).collect();
        let strokes = row.split(|d| *d < 8).filter(|s| !s.is_empty());
        let strokes: Vec<u32> = strokes.map(|s| *s.iter().max().unwrap()).collect();
        let colored = picture.pixels.iter().filter(|p| {
            let [b, g, r, _] = p.to_le_bytes();
            r.abs_diff(b).max(r.abs_diff(g)) > 8
        });
        (strokes, colored.count())
    };
    for x in ["40", "40.25", "40.5", "40.8"] {
        let (strokes, colored) = seen(&mut app, "", x);
        assert!(
            strokes.len() == 5 && colored == 0,
            "{x}: {strokes:?} {colored}"
        );
        assert!(strokes.iter().all(|s| *s > 240), "{x}: {strokes:?}");
        let (_, colored) = seen(&mut app, "text-smoothing=subpixel", x);
        assert!(colored > 40, "{x}: {colored}");
    }
}

/// A letter isn't blurred because of where it is, and dark ones aren't faint.
#[test]
fn letters_are_sharp_and_strong() {
    let mut app = drawing(Software::default());
    // The same letter at many parts of a pixel
    send(
        &mut app,
        "+view v class=\"w-full h-full bg-white p-4\" { +text t content=\"llllllllllllllllllllllll\" class=\"text-black text-sm\" }",
    );
    // How dark the darkest pixel of each stroke is, and in how many rows there is something
    let seen = |app: &mut App, props: &str| {
        send(app, &format!("+appearance a color-scheme=light {props}"));
        app.update();
        check(app, props);
        let picture = picture(app);
        let dark = |x: u32, y: u32| 255 - (picture.row(y)[x as usize] & 0xff);
        let middle = (0..60).max_by_key(|y| (0..200).map(|x| dark(x, *y)).sum::<u32>());
        let row: Vec<u32> = (0..200).map(|x| dark(x, middle.unwrap())).collect();
        let strokes: Vec<u32> = row
            .split(|d| *d < 8)
            .filter(|s| !s.is_empty())
            .map(|s| *s.iter().max().unwrap())
            .collect();
        let sum: u32 = row.iter().sum();
        (strokes, sum)
    };
    let (strong, usual) = seen(&mut app, "");
    assert_eq!(strong.len(), 24, "{strong:?}");
    assert!(strong.iter().all(|s| *s >= 130), "{strong:?}");
    let (_, faint) = seen(&mut app, "text-contrast=0");
    let (_, most) = seen(&mut app, "text-contrast=2");
    assert!(faint < usual && usual < most, "{faint} {usual} {most}");
    // What makes no sense is as if it wasn't there.
    assert_eq!(seen(&mut app, "text-contrast=NaN").1, usual);
}

/// The GPU and we give letters the same contrast.
#[cfg(feature = "gpu")]
#[test]
fn letters_have_the_same_contrast_with_a_gpu() {
    let letters = bevy::ui_render::Letters {
        contrast: 1.5,
        has_strips: false,
    };
    for [r, g, b] in [
        [0.0; 3],
        [1.0; 3],
        [0.2; 3],
        [0.9, 0.1, 0.0],
        [0.0, 0.2, 0.8],
    ] {
        let there = letters.of(LinearRgba::new(r, g, b, 1.0));
        let here = byo_raster::letter_light(Vec4::new(r, g, b, 1.0), 1.5);
        let here = here.map_or([0.0, 1.0, 0.0], |(own, behind, contrast)| {
            [own, behind, contrast]
        });
        let differ = (0..3).any(|i| (there[i] - here[i]).abs() > 1e-4);
        assert!(!differ, "{r} {g} {b}: {there:?} {here:?}");
    }
}

/// Put the main camera where it sees planes as with a GPU.
fn look_at_planes(app: &mut App) {
    // As in `setup` and `frame_layers`
    let fov = crate::CAMERA_3D_FOV;
    let away = 720.0 * crate::WORLD_SCALE / 2.0 / (fov / 2.0).tan();
    let place = Transform::from_xyz(0.0, 0.0, away);
    let camera = main(app);
    let projection = PerspectiveProjection { fov, ..default() };
    app.world_mut().entity_mut(camera).insert((
        Projection::from(projection),
        place,
        GlobalTransform::from(place),
    ));
}

/// What has a higher order is in front, also if that changes later.
#[test]
fn planes_are_stacked_by_where_they_are() {
    for is_direct in [false, true] {
        let mut app = drawing(Software {
            is_direct,
            ..default()
        });
        look_at_planes(&mut app);
        for (step, order) in STACKS {
            send(&mut app, step);
            // Bevy's own system for this needs a window.
            let world = app.world_mut();
            let mut cameras = world.query_filtered::<&mut Camera, Without<MainCamera>>();
            for mut camera in cameras.iter_mut(world) {
                camera.computed.target_info = Some(bevy::camera::RenderTargetInfo {
                    physical_size: UVec2::new(900, 500),
                    scale_factor: 1.0,
                });
            }
            send(&mut app, "");
            app.update();
            let seen = picture(&mut app);
            let pixel = seen.row(seen.size().y / 2)[seen.size().x as usize / 2];
            let [_, red, green, blue] = pixel.to_be_bytes();
            let front = match red.max(green).max(blue) {
                most if most == red => "back",
                most if most == green => "a",
                _ => "c",
            };
            assert_eq!(front, order[2], "{is_direct}: {step}: {pixel:08x}");
            check(&mut app, step);
        }
    }
}

/// The side that is farther away is smaller, also without pictures of groups, and what changes in it is drawn again.
#[test]
fn tilted_layers_have_perspective() {
    for is_direct in [false, true] {
        let mut app = drawing(Software {
            is_direct,
            ..default()
        });
        look_at_planes(&mut app);
        send(
            &mut app,
            "+layer a width=400 height=300 rotate-y=50 {
               +view av class=\"w-full h-full bg-white p-20\" { +view r class=\"w-20 h-20 bg-red-500\" }
             }",
        );
        // Bevy's own system for this needs a window.
        let world = app.world_mut();
        let mut cameras = world.query_filtered::<&mut Camera, Without<MainCamera>>();
        for mut camera in cameras.iter_mut(world) {
            camera.computed.target_info = Some(bevy::camera::RenderTargetInfo {
                physical_size: UVec2::new(400, 300),
                scale_factor: 1.0,
            });
        }
        send(&mut app, "@view av class=\"w-full h-full bg-white p-16\"");
        app.update();
        let high = |picture: &Pixmap, x: u32| {
            let is_white = |y: &u32| picture.row(*y)[x as usize] & 0xff > 0x80;
            (0..picture.size().y).filter(is_white).count()
        };
        let seen = picture(&mut app);
        let middle = seen.size().x / 2;
        let (left, right) = (high(&seen, middle - 120), high(&seen, middle + 120));
        assert!(left > 300 && right < 290, "{is_direct}: {left} {right}");
        check(&mut app, "tilted");
        for step in [
            "@view r class=\"w-20 h-32 bg-blue-500\"",
            "@layer a rotate-y=-20 rotate-x=30",
            "@layer a rotate-y=0 rotate-x=0",
            "@layer a rotate-x=89",
        ] {
            send(&mut app, step);
            app.update();
            check(&mut app, step);
        }
    }
}

/// A faint outline would be a few dots, or nothing.
#[test]
fn dark_bubbles_have_an_outline() {
    let mut app = drawing(Software {
        paper: Some(Screen::Mono),
        ..default()
    });
    send(
        &mut app,
        "+appearance look color-scheme=dark
         +view w class=\"absolute left-0 top-0 w-full h-full bg-black\"
         +view a class=\"absolute left-10 top-10 w-20 h-20 bg-zinc-900 border border-white/5 bubble\"",
    );
    app.update();
    app.update();
    let picture = picture(&mut app);
    let is_white = |x: u32, y: u32| picture.row(y)[x as usize] == 0xffff_ffff;
    let along = (50..110).filter(|y| is_white(40, *y)).count();
    assert!(along >= 30, "{along}");
    let inside = (45..115).flat_map(|y| (45..115).map(move |x| (x, y)));
    assert_eq!(inside.filter(|(x, y)| is_white(*x, *y)).count(), 0);
}

#[test]
fn bit_by_bit_is_the_same_with_few_colors() {
    for screen in [
        Screen::Mono,
        Screen::Bits(5, 6, 5),
        Screen::Inks(byo_raster::Inks::vga()),
    ] {
        let mut app = drawing(Software {
            paper: Some(screen),
            ..default()
        });
        for step in STEPS {
            send(&mut app, step);
            app.update();
            check(&mut app, &format!("{screen:?}: {step}"));
        }
    }
}

/// A list with grays that need dots, whose rows are in it at places that no pattern fits
const LIST: &str =
    "+view a class=\"absolute left-[7px] top-[5px] w-[300px] h-[240px] bg-[#cfcfcf] p-3\" {
     +view list class=\"w-60 h-40 overflow-y-scroll flex flex-col\" {
       +view l1 class=\"w-full h-[93px] bg-[#8a8a8a] shrink-0\"
       +view l2 class=\"w-full h-[71px] shrink-0\"
       +view l3 class=\"w-40 h-[300px] ml-5 bg-gradient-to-r from-black to-white shrink-0\" } }";

/// The dots of what is scrolled move with it, and they are those that someone else would draw.
#[test]
fn dots_move_with_what_is_scrolled() {
    // The last one is drawn on its own, and then composited.
    let effect = LIST.replace("p-3", "p-3 opacity-90 drop-shadow-lg");
    for (is_direct, scene) in [(false, LIST), (true, LIST), (false, effect.as_str())] {
        for screen in [
            Screen::Mono,
            Screen::Gray(4),
            Screen::Bits(5, 6, 5),
            Screen::Inks(byo_raster::Inks::vga()),
        ] {
            let mut app = drawing(Software {
                paper: Some(screen),
                is_direct,
                ..default()
            });
            send(&mut app, scene);
            app.update();
            let mut before = shown(&mut app);
            for (from, to) in [(0, 1), (1, 8), (8, 47), (47, 30), (30, 120)] {
                send(&mut app, &format!(".scroll-to list y={to}"));
                app.update();
                let what = format!("{screen:?} {is_direct} {from} {to}");
                check(&mut app, &what);
                let after = shown(&mut app);
                let by = to - from;
                // All rows of the list that one sees in both
                for y in 20..170 {
                    if !(20..170).contains(&(y + by)) {
                        continue;
                    }
                    let row = |p: &Pixmap, y: i32| p.row(y as u32)[20..250].to_vec();
                    assert!(row(&after, y) == row(&before, y + by), "{what}: {y}");
                }
                before = after;
            }
        }
    }
}

/// A picture of something that is shown smaller has more pixels, several of which become one.
#[test]
fn letters_in_smaller_pictures_have_no_strips() {
    let mut app = drawing(Software::default());
    send(
        &mut app,
        "+appearance a color-scheme=light text-smoothing=subpixel",
    );
    let mut colored = |class: &str, scale: f32| {
        send(
            &mut app,
            &format!(
                "+view w class=\"absolute left-0 top-0 w-full h-full bg-white\" {{
                   +view v class=\"absolute left-10 top-10 w-80 h-20 bg-white {class}\" scale={scale} {{
                     +text t content=\"Illuminating the hillside\" class=\"text-black text-sm\"
                   }}
                 }}"
            ),
        );
        app.update();
        app.update();
        let picture = picture(&mut app);
        let is_colored = |p: &&u32| {
            let [b, g, r, _] = p.to_le_bytes();
            r.abs_diff(b).max(r.abs_diff(g)) > 8
        };
        let is_dark = |p: &&u32| **p & 0xff < 0x80;
        assert!(
            picture.pixels.iter().any(|p| is_dark(&p)),
            "{class} {scale}"
        );
        picture.pixels.iter().filter(is_colored).count()
    };
    for class in ["", "opacity-90", "overflow-clip rounded-lg"] {
        // The size changes back and forth, as letters are kept.
        for scale in [0.5, 1.0, 0.6, 0.72] {
            let count = colored(class, scale);
            match scale {
                1.0 => assert!(count > 40, "{class}: {count}"),
                _ => assert_eq!(count, 0, "{class} {scale}"),
            }
        }
    }
}

/// What is drawn at a whole scale is made smaller for the window, also without a GPU.
#[test]
fn what_is_drawn_larger_is_made_smaller_again() {
    let mut app = drawing(Software::default());
    for (rendering, scale, density) in [
        ("composited", 1.25, Some(2.0)),
        ("composited", 1.0, None),
        ("mixed", 1.25, None),
    ] {
        send(
            &mut app,
            &format!("+display-settings d scale={scale} rendering={rendering}"),
        );
        app.update();
        let screens = app.world().resource::<crate::screens::Screens>();
        let plane = screens.plane().map(|p| p.density);
        assert_eq!(plane, density, "{rendering} {scale}");
    }
}

/// Fonts that are made of pixels are only used where each of theirs is one or more whole ones of the display.
#[test]
fn fonts_of_pixels_have_whole_ones() {
    let mut app = drawing(Software::default());
    send(
        &mut app,
        "+palette p pixel-font=\"BYO Pixel Sans\" +appearance a color-scheme=light pixel-fonts=always",
    );
    let mut wrong = Vec::new();
    let mut count = 0;
    for rendering in ["mixed", "composited"] {
        for scale in [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0] {
            send(
                &mut app,
                &format!("+display-settings d scale={scale} rendering={rendering}"),
            );
            for size in [9, 11, 12, 13, 14, 16, 20, 30] {
                for family in ["", " font-family=\"BYO Pixel Sans\""] {
                    send(
                        &mut app,
                        &format!(
                            "+view v class=\"w-full h-full bg-white p-4\" {{
                               +text t content=\"Hamburgefonstiv 123\" class=\"text-black\" font-size={size}{family} }}"
                        ),
                    );
                    app.update();
                    // There is no window that Bevy would have that from.
                    let drawn = app.world().resource::<crate::scale::Scale>().drawn;
                    let camera = main(&mut app);
                    let mut camera = app.world_mut().get_mut::<Camera>(camera).unwrap();
                    if let Some(info) = &mut camera.computed.target_info {
                        info.scale_factor = drawn;
                    }
                    app.update();
                    app.update();
                    let world = app.world_mut();
                    let font = world.query::<&TextFont>().iter(world).next().unwrap();
                    let used = format!("{:?}", font.font_size);
                    if !format!("{:?}", font.font).contains("Pixel") {
                        continue;
                    }
                    count += 1;
                    // Nothing that is made smaller for the display has whole ones in the end.
                    let real = *app.world().resource::<crate::scale::Scale>();
                    assert!(!family.is_empty() || real.drawn == real.shown, "{real:?}");
                    let picture = shown(&mut app);
                    let gray = picture
                        .pixels
                        .iter()
                        .filter(|p| !matches!(*p & 0xff, 0 | 255));
                    let gray = gray.count();
                    if gray > 0 {
                        wrong.push(format!("{rendering} {scale} {size}{family} {used}: {gray}"));
                    }
                }
            }
        }
    }
    assert!(count > 80, "{count}");
    assert!(wrong.is_empty(), "{} of {count}: {wrong:#?}", wrong.len());
}
