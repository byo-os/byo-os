//! How fast pixels of each kind are, with one thread: `cargo run --release -p byo-raster --example speed [part of a name]`

use std::sync::Arc;
use std::time::Instant;

use byo_raster::*;
use glam::{Affine2, UVec2, Vec2, Vec4, vec2};

const SIZE: UVec2 = UVec2::new(1024, 768);

/// Something between a photo and a screen, with `alpha` from 0 to 255 in the middle of it if it isn't opaque
fn noise(size: UVec2, is_opaque: bool) -> Pixmap {
    let mut new = Pixmap::new(size);
    let mut state = 1_u32;
    for (i, pixel) in new.pixels.iter_mut().enumerate() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let (x, y) = (i as u32 % size.x, i as u32 / size.x);
        let part = |v: u32, size: u32| (v * 200 / size + state % 40) & 0xff;
        let (r, g, b) = (
            part(x, size.x),
            part(y, size.y),
            part(x + y, size.x + size.y),
        );
        let alpha = if is_opaque { 255 } else { x * 255 / size.x };
        let by = |v: u32| v * alpha / 255;
        *pixel = alpha << 24 | by(r) << 16 | by(g) << 8 | by(b);
    }
    new
}

/// The best of some tries, in nanoseconds for each pixel
fn best(mut work: impl FnMut()) -> f64 {
    let times = (0..12).map(|_| {
        let start = Instant::now();
        work();
        start.elapsed().as_secs_f64()
    });
    times.fold(f64::MAX, f64::min) * 1e9 / f64::from(SIZE.element_product())
}

fn main() {
    let wanted = std::env::args().nth(1).unwrap_or_default();
    let all = SIZE.as_vec2();
    let whole = |round: f32| RoundBox::new(all, Corners([Vec2::splat(round); 4]));
    let color = |alpha: f32| Vec4::new(0.2, 0.4, 0.7, alpha);
    let fill = |alpha, round| {
        Look::Fill(Fill {
            shape: whole(round),
            color: color(alpha),
            is_inverted: false,
        })
    };
    let gradient = |direction: Vec2| {
        let stops = vec![(0.0, color(1.0)), (700.0, Vec4::new(0.9, 0.1, 0.1, 1.0))];
        Look::Gradient(Gradient {
            shape: whole(0.0),
            way: Way::Linear {
                start: Vec2::ZERO,
                direction,
            },
            ramp: Arc::new(Ramp::new(stops, Mix::Oklab)),
        })
    };
    let photo = Arc::new(noise(SIZE, true));
    let clear = Arc::new(noise(SIZE, false));
    let large = Arc::new(noise(SIZE * 3, true));
    let picture = |image: &Arc<Pixmap>, by: f32, alpha: f32, round: f32| {
        Look::Picture(Picture {
            shape: whole(round),
            image: image.clone(),
            to: (Vec2::ZERO, all),
            from: (Vec2::ZERO, all * by),
            tint: Vec4::new(1.0, 1.0, 1.0, alpha),
            is_sharp: false,
            is_opaque: !Arc::ptr_eq(image, &clear),
        })
    };
    // Letters of 8 × 14, as many as fit
    let alpha = (0..112)
        .map(|i| [0, 0, 90, 255, 255, 160, 20, 0][i % 8])
        .collect();
    let mask = Arc::new(Mask::Alpha { width: 8, alpha });
    let text = |color: Vec4| {
        let places = (0..SIZE.y / 16).flat_map(|y| (0..SIZE.x / 8).map(move |x| (x, y)));
        let glyphs = places.map(|(x, y)| Glyph {
            contrast: 1.0,
            mask: mask.clone(),
            at: vec2(x as f32 * 8.0, y as f32 * 16.0),
            color,
        });
        Look::Glyphs(Arc::new(Glyphs(glyphs.collect())))
    };
    let group = |opacity: f32, tilt| {
        Look::Group(Box::new(Group {
            cross: 0.0,
            size: all,
            content: Some((1, Vec2::ZERO, all)),
            opaque: Opaque::default(),
            to_node: Affine2::from_translation(-all / 2.0),
            node: RoundBox {
                min: -all / 2.0,
                max: all / 2.0,
                corners: Corners::default(),
            },
            tilt,
            opacity,
            clips_corners: false,
            emerge: 1.0,
            is_emerge_flat: false,
            curl: None,
            backdrop: None,
            shadow: None,
            outer: (Vec4::ZERO, 0.0),
            inner: (Vec4::ZERO, 0.0),
            is_light: false,
            unit: 1.0,
        }))
    };
    let tilt = glam::Mat3::from_cols(
        glam::vec3(1.1, 0.1, 0.0002),
        glam::vec3(0.0, 1.05, 0.0),
        glam::vec3(0.0, 0.0, 1.0),
    );
    let shadow = Look::Shadow(Shadow {
        shape: whole(20.0),
        blur: 30.0,
        color: Vec4::new(0.0, 0.0, 0.0, 0.4),
    });
    let cases = [
        ("fill opaque", fill(1.0, 0.0)),
        ("fill translucent", fill(0.5, 0.0)),
        ("fill round", fill(1.0, 300.0)),
        ("gradient down", gradient(vec2(0.0, 1.0))),
        ("gradient across", gradient(vec2(1.0, 0.0))),
        ("gradient slanted", gradient(vec2(0.7, 0.7))),
        ("picture opaque", picture(&photo, 1.0, 1.0, 0.0)),
        ("picture translucent", picture(&clear, 1.0, 1.0, 0.0)),
        ("picture faint", picture(&photo, 1.0, 0.5, 0.0)),
        ("picture round", picture(&photo, 1.0, 1.0, 20.0)),
        ("picture scaled", picture(&photo, 0.7, 1.0, 0.0)),
        ("picture smaller", picture(&large, 3.0, 1.0, 0.0)),
        ("text", text(Vec4::W)),
        ("text pale", text(color(0.6))),
        ("group", group(1.0, None)),
        ("group faint", group(0.5, None)),
        ("group tilted", group(1.0, Some(tilt))),
        ("shadow", shadow),
    ];
    let count = SIZE.element_product() as usize;
    let plain = Pixmap::from_pixels(SIZE, vec![0xff80_a0c0; count]);
    let mut surfaces = Surfaces::default();
    surfaces.insert(1, noise(SIZE, false));
    let mut target = noise(SIZE, true);
    let print = |name: &str, time: f64| println!("{name:22} {time:7.2} ns");
    for (name, look) in cases {
        if !name.contains(&*wanted) {
            continue;
        }
        let items = [Item::new((1, 0), Affine2::IDENTITY, Clip::all(), look)];
        let damage = Region::from(target.rect());
        let options = Options {
            threads: 1,
            ..Options::default()
        };
        // Something behind it that isn't all the same
        let back = target.clone();
        let time = best(|| {
            target.pixels.copy_from_slice(&back.pixels);
            paint(&items, &damage, &mut target, &mut surfaces, &options);
        });
        print(name, time);
        target = back;
    }
    for blur_by in [3.0, 12.0, 24.0] {
        let name = format!("blur {blur_by}");
        if name.contains(&*wanted) {
            let time = best(|| {
                std::hint::black_box(blur(&photo, photo.rect(), blur_by, true));
            });
            print(&name, time);
        }
    }
    for ratio in [1.6, 0.5] {
        let name = format!("reduce {ratio}");
        if name.contains(&*wanted) {
            let time = best(|| {
                reduce(&photo, Vec2::ZERO, ratio, &mut target, photo.rect());
            });
            print(&name, time);
        }
    }
    for screen in [
        Screen::Mono,
        Screen::Gray(16),
        Screen::Inks(Inks::vga()),
        Screen::Indexed,
        Screen::Bits(5, 6, 5),
    ] {
        for (kind, from) in [("photo", &*photo), ("plain", &plain)] {
            let name = format!("paper {screen:?} {kind}");
            let name: String = name.replace("InkList", "").chars().take(22).collect();
            if name.contains(&*wanted) {
                let paper = Paper::new(screen);
                let time = best(|| {
                    paper.show(from, &mut target, from.rect(), &[]);
                });
                print(&name, time);
            }
        }
    }
}
