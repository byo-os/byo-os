//! Writes pictures of screen savers as PNG files, with the cards and emoji that they have in the desktop:
//!
//! ```sh
//! cargo run -p byo-kit --features scenes --example savers -- <folder> 640x400 4,8 <id> [speed=2…]
//! ```
//!
//! `LANGUAGE=ja` has them in Japanese.

use byo_kit::icons::Picture;
use byo_scenes::draw::Sheet;
use byo_scenes::savers::{self, Ask, Now, Values};

fn main() {
    if let Ok(language) = std::env::var("LANGUAGE") {
        byo_kit::localized::set(&[language]);
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [folder, size, times, id, values @ ..] = &args[..] else {
        panic!("<folder> <size> <seconds,…> <id> [name=value…]");
    };
    let size = size.split_once('x').expect("a size such as 640x400");
    let size = (size.0.parse().unwrap(), size.1.parse().unwrap());
    let times = times.split(',').map(|t| t.parse().expect("seconds"));
    let times: Vec<f32> = times.collect();
    let about = savers::find(id).expect("there is no such screen saver");
    let mut ask = Ask::new(size, 7);
    byo_kit::scenes::furnish(&mut ask);
    ask.values = Values::parse(&values.join("\n"));
    let (mut saver, mut sheet) = (about.make(&ask), Sheet::new(size.0, size.1));
    let frames = (times.iter().copied().fold(0.0, f32::max) * 30.0) as usize;
    let from = std::time::Instant::now();
    for i in 0..=frames {
        let now = Now {
            time: i as f32 / 30.0,
            step: 1.0 / 30.0,
            clock: "20:47".to_owned(),
            date: "Friday, 1 January".to_owned(),
        };
        saver.draw(&mut sheet, &now);
        for time in times.iter().filter(|t| (**t * 30.0) as usize == i) {
            let picture = Picture {
                width: size.0,
                height: size.1,
                rgba: sheet.map.data().to_vec(),
            };
            let path = format!("{folder}/{id}-{time:06.2}.png");
            std::fs::write(path, picture.to_png().unwrap()).unwrap();
        }
    }
    eprintln!("{id}: {:?} each", from.elapsed() / (frames as u32 + 1));
}
