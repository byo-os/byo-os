//! What the index knows, after all that can happen to files

mod common;

use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use byo_search::indexer::Choice;
use byo_search::rules::Excluded;
use byo_search::watching::Hint;
use common::{Folder, Indexed, age};

#[test]
fn names_and_words() {
    let folder = Folder::new();
    folder.write(
        "Documents/invoice 2026.txt",
        "Dear Ana, that is 12 euros for the bicycle.",
    );
    folder.write("notes.md", "# Bicycle\nThe chain needs oil.");
    folder.write("src/bicycle.rs", "fn main() {}");
    let indexed = Indexed::new(&folder);
    assert!(indexed.live.is_complete());
    let names = indexed.names("bicycle");
    assert_eq!(names[0], "bicycle.rs");
    assert_eq!(names.len(), 3);
    // The last word doesn't have to be finished, and all of them have to be there.
    assert_eq!(indexed.names("bicycle eur"), ["invoice 2026.txt"]);
    assert_eq!(indexed.names("chain euros"), [""; 0]);
    assert_eq!(indexed.names("invoice kind:folder"), [""; 0]);
    let found = indexed.find("chain");
    assert!(
        found[0].snippet.contains("needs oil"),
        "{:?}",
        found[0].snippet
    );
}

#[test]
fn changed_without_looking_like_it() {
    let folder = Folder::new();
    let path = folder.write("a.txt", "apples and pears");
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let mut indexed = Indexed::new(&folder);
    assert_eq!(indexed.names("pears"), ["a.txt"]);
    // As large as before, and with the old time. Clocks of disks aren't always fine enough to tell otherwise.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "apples and plums").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    indexed.indexer.skew += 700;
    indexed.scan();
    assert_eq!(indexed.names("plums"), ["a.txt"]);
    assert_eq!(indexed.names("pears"), [""; 0]);
    // Only looked at, but not changed
    let reads = indexed.indexer.reads;
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now())
        .unwrap();
    indexed.indexer.skew += 700;
    indexed.scan();
    assert_eq!(indexed.indexer.reads, reads);
}

#[test]
fn moved_folders_are_not_read_again() {
    let folder = Folder::new();
    for n in 0..20 {
        folder.write(&format!("old/deep/{n}.txt"), &format!("number{n} walnut"));
    }
    let mut indexed = Indexed::new(&folder);
    let reads = indexed.indexer.reads;
    assert_eq!(reads, 20);
    let (from, to) = (folder.home().join("old"), folder.home().join("new"));
    fs::rename(&from, &to).unwrap();
    indexed
        .indexer
        .hint(Hint::Moved {
            from,
            to: to.clone(),
        })
        .unwrap();
    indexed.indexer.finish().unwrap();
    indexed.scan();
    assert_eq!(indexed.indexer.reads, reads);
    let found = indexed.find("number7");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, to.join("deep/7.txt"));
}

#[test]
fn deleted_and_replaced() {
    let folder = Folder::new();
    folder.write("a/hazelnut.txt", "x");
    folder.write("b", "hazelnut");
    let mut indexed = Indexed::new(&folder);
    fs::remove_dir_all(folder.home().join("a")).unwrap();
    fs::remove_file(folder.home().join("b")).unwrap();
    fs::create_dir(folder.home().join("b")).unwrap();
    indexed.scan();
    assert_eq!(indexed.names("hazelnut"), [""; 0]);
    assert_eq!(indexed.names("b"), ["b"]);
}

#[test]
fn a_home_folder_that_is_not_there_yet() {
    let folder = Folder::new();
    folder.write("walnut.txt", "x");
    let mut indexed = Indexed::new(&folder);
    let away = folder.0.join("away");
    fs::rename(folder.home(), &away).unwrap();
    fs::create_dir(folder.home()).unwrap();
    indexed.scan();
    fs::remove_dir(folder.home()).unwrap();
    indexed.scan();
    fs::rename(&away, folder.home()).unwrap();
    assert_eq!(indexed.names("walnut"), ["walnut.txt"]);
}

#[test]
fn a_file_that_is_saved_all_the_time() {
    let folder = Folder::new();
    let path = folder.write("log.txt", "0");
    let mut indexed = Indexed::new(&folder);
    assert_eq!(indexed.indexer.reads, 1);
    for n in 0..25 {
        fs::write(&path, format!("walnut {n}")).unwrap();
        indexed.indexer.skew += 20;
        indexed.scan();
    }
    assert_eq!(indexed.indexer.reads, 1);
    indexed.indexer.skew += 200;
    indexed.scan();
    assert_eq!(indexed.indexer.reads, 2);
    assert_eq!(indexed.names("walnut"), ["log.txt"]);
}

fn has(folder: &Path, word: &str) -> bool {
    let files = fs::read_dir(folder).unwrap().flatten();
    let mut all = files.map(|f| fs::read(f.path()).unwrap_or_default());
    all.any(|data| data.windows(word.len()).any(|w| w == word.as_bytes()))
}

#[test]
fn nothing_stays_of_what_is_excluded() {
    let folder = Folder::new();
    folder.write("private/zebrafish.txt", "quicksilver");
    folder.write("other.txt", "something else");
    let mut indexed = Indexed::new(&folder);
    assert!(has(&folder.index(), "quicksilver"));
    let excluded = Excluded::parse("~/private", &folder.home());
    indexed
        .indexer
        .choose(Choice {
            excluded,
            reads_content: true,
        })
        .unwrap();
    indexed.indexer.finish().unwrap();
    assert_eq!(indexed.names("quicksilver"), [""; 0]);
    assert!(!has(&folder.index(), "quicksilver"));
    assert!(!has(&folder.index(), "zebrafish"));
    assert_eq!(indexed.names("something"), ["other.txt"]);
    // The same if only names are wanted
    let choice = Choice {
        reads_content: false,
        ..indexed.indexer.choice.clone()
    };
    indexed.indexer.choose(choice).unwrap();
    indexed.indexer.finish().unwrap();
    assert!(!has(&folder.index(), "something"));
    assert_eq!(indexed.names("other"), ["other.txt"]);
}

#[test]
fn chosen_while_we_were_not_there() {
    let folder = Folder::new();
    folder.write("private/zebrafish.txt", "quicksilver");
    drop(Indexed::new(&folder));
    let excluded = Excluded::parse("~/private", &folder.home());
    let indexed = Indexed::with(
        &folder,
        Choice {
            excluded,
            reads_content: true,
        },
    );
    assert_eq!(indexed.names("zebrafish"), [""; 0]);
    assert!(!has(&folder.index(), "quicksilver"));
}

#[test]
fn what_is_never_read() {
    let folder = Folder::new();
    for name in [
        "safe.kdbx",
        "id_ed25519",
        "key.pem",
        ".hidden.txt",
        "node_modules/a.js",
    ] {
        folder.write(name, "walnut");
    }
    folder.write("package.json", "{}");
    folder.write("closed/.noindex", "");
    folder.write("closed/inside.txt", "walnut");
    let indexed = Indexed::new(&folder);
    assert_eq!(indexed.names("walnut"), [""; 0]);
    assert_eq!(indexed.names("inside"), [""; 0]);
    // Their names can be found.
    assert_eq!(indexed.names("safe"), ["safe.kdbx"]);
}

#[test]
#[cfg(target_os = "linux")]
fn odd_names() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = Folder::new();
    let names = [
        &b"walnut \xff.txt"[..],
        b"walnut\nnew.txt",
        "walnut Ä 京都.txt".as_bytes(),
    ];
    for name in names {
        fs::write(folder.home().join(OsStr::from_bytes(name)), "x").unwrap();
    }
    let indexed = Indexed::new(&folder);
    let mut found: Vec<Vec<u8>> = Vec::new();
    for hit in indexed.find("walnut") {
        assert!(hit.path.exists());
        found.push(hit.path.file_name().unwrap().as_bytes().to_vec());
    }
    found.sort();
    let mut names = names.map(<[u8]>::to_vec);
    names.sort();
    assert_eq!(found, names);
}

#[test]
fn starting_again() {
    let folder = Folder::new();
    folder.write("a.txt", "walnut");
    drop(Indexed::new(&folder));
    let mut indexed = Indexed::new(&folder);
    assert_eq!(indexed.indexer.reads, 0);
    assert_eq!(indexed.names("walnut"), ["a.txt"]);
    indexed.indexer.rebuild().unwrap();
    assert!(!indexed.live.is_complete());
    indexed.indexer.finish().unwrap();
    assert_eq!(indexed.indexer.reads, 1);
    assert_eq!(indexed.names("walnut"), ["a.txt"]);
}

/// Random changes, of which some are heard of, lead to the same as looking at everything again.
#[test]
fn random_histories() {
    let mut state = 7u64;
    let mut random = |most: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % most
    };
    let folder = Folder::new();
    let mut indexed = Indexed::new(&folder);
    let home = folder.home();
    for _ in 0..150 {
        let place = |n: u64| home.join(["a", "a/b", "c", ""][(n % 4) as usize]);
        let path = place(random(4)).join(format!("walnut{}.txt", random(6)));
        match random(4) {
            0 | 1 => {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, format!("word{}", random(9))).unwrap();
                age(&path);
            }
            2 => drop(fs::remove_file(&path)),
            _ => {
                let to = home.join(format!("moved{}", random(3)));
                if fs::rename(home.join("a"), &to).is_ok() {
                    indexed
                        .indexer
                        .hint(Hint::Moved {
                            from: home.join("a"),
                            to,
                        })
                        .unwrap();
                }
            }
        }
        if random(2) == 0 {
            indexed.indexer.hint(Hint::Entry(path)).unwrap();
        }
        indexed.indexer.finish().unwrap();
    }
    indexed.indexer.skew += 2000;
    indexed.scan();
    let mut there = Vec::new();
    let mut left = vec![home.clone()];
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            match entry.path().is_dir() {
                true => left.push(entry.path()),
                false => there.push(entry.path()),
            }
        }
    }
    let mut found: Vec<_> = indexed.find("walnut").into_iter().map(|h| h.path).collect();
    found.sort();
    there.sort();
    assert_eq!(found, there);
    for path in &there {
        let word = fs::read_to_string(path).unwrap();
        let hits = indexed.find(&word);
        assert!(
            hits.iter().any(|h| h.path == *path),
            "{word} is in {}",
            path.display()
        );
    }
}
