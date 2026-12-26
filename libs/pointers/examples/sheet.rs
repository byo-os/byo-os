//! All shapes in one picture: `cargo run -p byo-pointers --example sheet pointers.png`

use resvg::tiny_skia::{Color, IntSize, Pixmap, PixmapPaint, Transform};

fn main() {
    let path = std::env::args().nth(1).unwrap_or("pointers.png".into());
    let (scale, columns) = (2.0, 9);
    let cell = (40.0 * scale) as u32;
    let rows = (byo_pointers::NAMES.len() as u32).div_ceil(columns);
    let mut sheet = Pixmap::new(cell * columns, cell * rows * 2).expect("it has a size");
    sheet.fill(Color::from_rgba8(235, 235, 240, 255));
    let half = Pixmap::new(cell * columns, cell * rows).map(|mut p| {
        p.fill(Color::from_rgba8(40, 40, 60, 255));
        p
    });
    let paint = PixmapPaint::default();
    let below = (cell * rows) as i32;
    sheet.draw_pixmap(
        0,
        below,
        half.expect("it has a size").as_ref(),
        &paint,
        Transform::identity(),
        None,
    );
    for (i, name) in byo_pointers::NAMES.iter().enumerate() {
        let picture =
            byo_pointers::draw(name, scale, &Default::default(), 0.1).expect("it is there");
        let size = IntSize::from_wh(picture.width, picture.height).expect("it has a size");
        let picture = Pixmap::from_vec(picture.pixels, size).expect("it fits");
        let (x, y) = (i as u32 % columns * cell + 8, i as u32 / columns * cell + 8);
        for y in [y as i32, y as i32 + below] {
            sheet.draw_pixmap(
                x as i32,
                y,
                picture.as_ref(),
                &paint,
                Transform::identity(),
                None,
            );
        }
    }
    sheet.save_png(path).expect("can't write it");
}
