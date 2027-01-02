//! Writes pictures of wallpapers and screen savers as PPM files, to look at them:
//!
//! ```sh
//! cargo run -p byo-scenes --example scenes -- <folder> wall 640x400 [light|dark] [id…]
//! cargo run -p byo-scenes --example scenes -- <folder> saver 640x400 [seconds,seconds…] [id…]
//! ```

use std::fs::File;
use std::io::{BufWriter, Write};

use byo_scenes::draw::Sheet;
use byo_scenes::{savers, walls};

fn write(path: String, (width, height): (u32, u32), rgba: &[u8]) {
    let mut file = BufWriter::new(File::create(path).expect("the folder is there"));
    writeln!(file, "P6 {width} {height} 255").unwrap();
    let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    file.write_all(&rgb).unwrap();
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [folder, what, size, more @ ..] = &args[..] else {
        panic!("<folder> wall|saver <size> [light|dark|seconds] [id…]");
    };
    let size = size.split_once('x').expect("a size such as 640x400");
    let size = (size.0.parse().unwrap(), size.1.parse().unwrap());
    if what == "wall" {
        let is_light = more.first().is_none_or(|m| m != "dark");
        for wall in walls::all().filter(|w| more.len() < 2 || more[1..].iter().any(|m| m == w.id)) {
            let from = std::time::Instant::now();
            let all = wall.draw(size, is_light);
            eprintln!("{}: {:?}", wall.id, from.elapsed());
            write(format!("{folder}/{}.ppm", wall.id), size, &all);
        }
    }
    if what == "saver" {
        let times = more.first().map_or("4,8", |m| m.as_str()).split(',');
        let times: Vec<f32> = times.map(|t| t.parse().expect("seconds")).collect();
        let long = times.iter().copied().fold(0.0, f32::max);
        for about in savers::all().filter(|a| more.len() < 2 || more[1..].iter().any(|m| m == a.id))
        {
            let ask = savers::Ask::new(size, 7);
            let mut saver = about.make(&ask);
            let mut sheet = Sheet::new(size.0, size.1);
            let frames = (long * 30.0) as usize;
            let from = std::time::Instant::now();
            for i in 0..=frames {
                let now = savers::Now {
                    time: i as f32 / 30.0,
                    step: 1.0 / 30.0,
                    clock: "20:47".to_owned(),
                    date: "Friday, 1 January".to_owned(),
                };
                saver.draw(&mut sheet, &now);
                for time in times.iter().filter(|t| (**t * 30.0) as usize == i) {
                    let path = format!("{folder}/{}-{time:06.2}.ppm", about.id);
                    write(path, size, sheet.map.data());
                }
            }
            eprintln!(
                "{}: {:?} each",
                about.id,
                from.elapsed() / (frames as u32 + 1)
            );
        }
    }
}
