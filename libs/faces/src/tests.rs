use super::*;

/// With `BYO_FACE_MODELS`, the folder of the models, and `BYO_FACES`, one with pictures whose names begin with who it is, such as
/// `ana-1.jpg`, or with `fake-` for pictures of pictures. Nobody's face is in this repository, so this does nothing otherwise.
#[test]
fn who_is_who() {
    let folder = |name| std::env::var_os(name).map(std::path::PathBuf::from);
    let (Some(models), Some(pictures)) = (folder("BYO_FACE_MODELS"), folder("BYO_FACES")) else {
        return;
    };
    let models = Models::load(&models).unwrap();
    let mut all = Vec::new();
    let mut paths: Vec<_> = pictures
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let picture = image::open(&path).unwrap().into_rgb8();
        let (w, h) = picture.dimensions();
        let picture = Picture::new(picture.into_raw(), (w as usize, h as usize)).unwrap();
        let started = std::time::Instant::now();
        let faces = models.find(&picture).unwrap();
        let Some(face) = faces.first() else {
            // It isn't always found in a picture of a picture, which is just as good.
            assert!(name.starts_with("fake"), "no face in {name}");
            continue;
        };
        let print = models.print(&picture, face).unwrap();
        let real = models.realness(&picture, face).unwrap();
        println!(
            "{name}: {} {face:?} real {real:.3} in {:?}",
            faces.len(),
            started.elapsed()
        );
        println!("  print {:?}", &print.numbers()[..4]);
        all.push((name, print, real));
    }
    for (i, (name, print, real)) in all.iter().enumerate() {
        let who = name.split('-').next().unwrap();
        if who == "fake" {
            assert!(*real < REAL, "{name} isn't real");
            continue;
        }
        for (other, second, _) in all[..i].iter().filter(|o| !o.0.starts_with("fake")) {
            let likeness = print.likeness(second);
            println!("{name} {other} {likeness:.3}");
            let is_same = other.split('-').next().unwrap() == who;
            assert!(is_same || likeness < SAME, "{name} isn't {other}");
        }
    }
}

#[test]
fn prints() {
    let print = |f: fn(usize) -> f32| Print::new((0..128).map(f).collect());
    let one = print(|i| i as f32).unwrap();
    assert!((one.likeness(&one) - 1.0).abs() < 1e-4);
    assert!((one.likeness(&print(|i| -(i as f32)).unwrap()) + 1.0).abs() < 1e-4);
    assert!(print(|_| 0.0).is_none() && print(|_| f32::NAN).is_none());
    assert!(Print::new(vec![1.0; 127]).is_none());
}

#[test]
fn parts_of_pictures() {
    assert!(Picture::new(vec![0; 5], (1, 2)).is_none());
    // Brighter to the right, and greener to the bottom
    let rgb = (0..100).flat_map(|i| [(i % 10 * 20) as u8, (i / 10 * 20) as u8, 7]);
    let picture = Picture::new(rgb.collect(), (10, 10)).unwrap();
    assert_eq!(picture.sampled((10, 10), |x, y| (x, y)), picture);
    let face = Face {
        x: 4.0,
        y: 4.0,
        width: 2.0,
        height: 2.0,
        points: [[0.0; 2]; 5],
        score: 1.0,
    };
    // It can't be larger than the picture, and is as far as it can be.
    let around = picture.around(&face, 100.0, 2);
    assert_eq!((around.width, around.height), (2, 2));
    let planes = around.planes([2, 0, 1]);
    assert_eq!(planes[..4], [7.0; 4]);
    assert!(
        planes[4] < planes[5] && planes[4] == planes[6],
        "{planes:?}"
    );
    assert!(
        planes[8] == planes[9] && planes[8] < planes[10],
        "{planes:?}"
    );
}

#[test]
fn turning_a_face() {
    // Twice as large, turned to the right by a quarter, and somewhere else
    let from = PLACES.map(|[x, y]| [-2.0 * y + 300.0, 2.0 * x + 5.0]);
    let placing = picture::placing(&from, &PLACES).unwrap();
    let (x, y) = placing.back(10.0, 20.0);
    assert!(
        (x - 260.0).abs() < 0.01 && (y - 25.0).abs() < 0.01,
        "{x} {y}"
    );
    assert!(picture::placing(&[[3.0; 2]; 5], &PLACES).is_none());
}
