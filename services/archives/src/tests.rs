//! Everything as `byo-files` sees it, with archives that are made here, also such as nobody wants.

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};

use byo::Prop;
use byo_kit::out::{flag, test_out, val};
use sevenz_rust2::encoder_options::AesEncoderOptions;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};
use zip::write::SimpleFileOptions;
use zip::{AesMode, ZipWriter};

use crate::service::{Service, Watch};
use crate::store::Store;

struct Test {
    folder: PathBuf,
    service: Service,
    said: Box<dyn Fn() -> String>,
    _watch: Receiver<Watch>,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Test {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("byo-archives-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        let (out, said) = test_out();
        let (watch, told) = channel();
        let store = Store::new(folder.join("cache"));
        Self {
            service: Service::new(store, out, watch),
            said: Box::new(said),
            folder,
            _watch: told,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn place(&self, name: &str) -> String {
        format!("archive:{}", self.path(name).display())
    }

    fn ask(&self, kind: &str, props: &[Prop]) -> String {
        (self.said)();
        let job = self.service.job(props);
        self.service.answer(kind, 7, props, job);
        (self.said)()
    }

    fn list(&self, place: &str) -> String {
        let place = [val("place", self.place(place))];
        self.ask("list", &place)
    }

    /// An empty folder with a name, and what came of extracting places into it
    fn read(&self, places: &[&str], to: &str) -> String {
        let to = self.path(to);
        let _ = fs::remove_dir_all(&to);
        fs::create_dir(&to).unwrap();
        self.ask("read", &[self.places(places), path("to", &to)])
    }

    fn places(&self, places: &[&str]) -> Prop {
        let places: Vec<_> = places.iter().map(|p| self.place(p)).collect();
        val("places", places.join("\n"))
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// The names of all that is in a folder, sorted
    fn names(&self, folder: &str) -> Vec<String> {
        let names = fs::read_dir(self.path(folder)).unwrap();
        let mut names: Vec<_> = names
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn path(name: &str, path: &Path) -> Prop {
    val(name, path.to_string_lossy())
}

fn zip(path: &Path, files: &[(&str, &str)]) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    for (name, text) in files {
        let options = SimpleFileOptions::default().unix_permissions(0o644);
        match name.strip_suffix('/') {
            Some(folder) => writer.add_directory(folder, options).unwrap(),
            None => {
                writer.start_file(name, options).unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
        }
    }
    writer.finish().unwrap();
}

struct Tar(tar::Builder<Vec<u8>>);

impl Tar {
    fn new() -> Self {
        Self(tar::Builder::new(Vec::new()))
    }

    /// The name is written as it is, which the crate wouldn't do for some.
    fn add(&mut self, kind: tar::EntryType, name: &str, target: &str, text: &str) -> &mut Self {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
        header.set_entry_type(kind);
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(1_766_660_000);
        header.set_cksum();
        self.0.append(&header, text.as_bytes()).unwrap();
        self
    }

    fn file(&mut self, name: &str, text: &str) -> &mut Self {
        self.add(tar::EntryType::Regular, name, "", text)
    }

    fn data(self) -> Vec<u8> {
        self.0.into_inner().unwrap()
    }
}

#[test]
fn looking_into_a_zip() {
    let test = Test::new();
    zip(
        &test.path("a.zip"),
        &[("docs/b c.txt", "hello"), ("d.txt", "1"), ("empty/", "")],
    );
    let list = test.list("a.zip");
    assert!(list.contains(".list 7"), "{list}");
    assert!(list.contains("d - - docs\\n"), "{list}");
    assert!(list.contains("f 1 ") && list.contains(" d.txt"), "{list}");
    assert!(list.contains("empty"), "{list}");
    assert!(test.list("a.zip/docs").contains(" b%20c.txt"));
    let info = test.ask("info", &[test.places(&["a.zip"])]);
    assert!(info.contains("size=6 files=2"), "{info}");
    for place in ["a.zip/nothing", "nothing.zip", "a.zip/docs/../d.txt"] {
        let answer = test.list(place);
        assert!(answer.contains("error=gone"), "{place}: {answer}");
    }

    // Only what is wanted, with its own name
    let answer = test.read(&["a.zip/docs", "a.zip/d.txt"], "out");
    assert!(!answer.contains("error"), "{answer}");
    assert_eq!(test.names("out"), ["d.txt", "docs"]);
    assert_eq!(test.text("out/docs/b c.txt"), "hello");
    // Everything
    test.read(&["a.zip"], "out");
    assert_eq!(test.names("out/a.zip"), ["d.txt", "docs", "empty"]);
}

#[test]
fn long_lists() {
    let test = Test::new();
    let names: Vec<_> = (0..3000).map(|i| format!("file number {i}")).collect();
    let files: Vec<_> = names.iter().map(|n| (&**n, "")).collect();
    zip(&test.path("a.zip"), &files);
    let list = test.list("a.zip");
    assert!(list.contains("path="), "{list}");
    let path = list.split('"').nth(1).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap().lines().count(), 3000);
}

#[test]
fn names_that_lead_out_of_the_folder() {
    let test = Test::new();
    let mut tar = Tar::new();
    tar.file("../evil.txt", "1")
        .file("a/../../evil.txt", "2")
        .file("/evil.txt", "3")
        .file("good.txt", "4")
        .add(tar::EntryType::Char, "null", "", "")
        .add(tar::EntryType::Fifo, "pipe", "", "");
    fs::write(test.path("a.tar"), tar.data()).unwrap();
    let answer = test.read(&["a.tar"], "deep");
    assert!(answer.contains("left-out=4"), "{answer}");
    assert_eq!(test.names("deep"), ["a.tar"]);
    // An absolute one is only from the archive on.
    assert_eq!(test.names("deep/a.tar"), ["evil.txt", "good.txt"]);
    assert!(!test.path("evil.txt").exists());

    zip(
        &test.path("b.zip"),
        &[("../evil.txt", "1"), ("a/b.txt", "2"), ("c.txt", "3")],
    );
    let answer = test.read(&["b.zip"], "deep");
    assert!(answer.contains("left-out=1"), "{answer}");
    assert_eq!(test.names("deep/b.zip"), ["a", "c.txt"]);
    assert!(!test.path("evil.txt").exists() && !test.path("deep/evil.txt").exists());
}

#[test]
fn links_that_lead_out_of_the_folder() {
    let test = Test::new();
    fs::create_dir(test.path("victim")).unwrap();
    let victim = test.path("victim").to_string_lossy().into_owned();
    let link = tar::EntryType::Symlink;
    let mut tar = Tar::new();
    tar.add(link, "absolute", "/etc", "")
        .add(link, "up", "../..", "")
        // Writing through a link that was made before
        .add(link, "door", &victim, "")
        .file("door/evil.txt", "1")
        .add(link, "folder/fine", "../good.txt", "")
        .add(link, "folder/around", "a/../../../x", "")
        .file("good.txt", "2")
        .add(tar::EntryType::Link, "same.txt", "good.txt", "")
        .add(tar::EntryType::Link, "passwd", "/etc/passwd", "");
    fs::write(test.path("a.tar"), tar.data()).unwrap();
    let answer = test.read(&["a.tar"], "out");
    // Two that lead away, one in a path, what should be in the door, the door, and passwd
    assert!(answer.contains("left-out=6"), "{answer}");
    assert_eq!(test.names("out/a.tar"), ["folder", "good.txt", "same.txt"]);
    assert_eq!(test.names("out/a.tar/folder"), ["fine"]);
    assert_eq!(test.text("out/a.tar/folder/fine"), "2");
    assert_eq!(test.text("out/a.tar/same.txt"), "2");
    assert!(test.names("victim").is_empty());

    // If there is only one folder, it is moved on its own, so nothing may lead out of that.
    let mut tar = Tar::new();
    tar.add(link, "top/up", "../x", "")
        .add(link, "top/in/up", "../x", "")
        .file("top/x", "");
    fs::write(test.path("b.tar"), tar.data()).unwrap();
    let answer = test.read(&["b.tar"], "out");
    assert!(answer.contains("left-out=1"), "{answer}");
    assert_eq!(test.names("out/b.tar/top"), ["in", "x"]);
}

#[test]
fn programs_and_times() {
    let test = Test::new();
    let mut writer = ZipWriter::new(File::create(test.path("a.zip")).unwrap());
    let options = crate::create::options(0o755, 1_766_660_000, 0).unwrap();
    writer.start_file("run", options).unwrap();
    writer.write_all(b"#!/bin/sh\n").unwrap();
    writer.finish().unwrap();
    test.read(&["a.zip/run"], "out");
    let info = test.path("out/run").metadata().unwrap();
    assert_eq!(info.permissions().mode() & 0o700, 0o700);
    let time = info.modified().unwrap();
    let time = time.duration_since(std::time::UNIX_EPOCH).unwrap();
    assert_eq!(time.as_secs(), 1_766_660_000);
    // Nobody else's rights come out of an archive.
    let mut tar = Tar::new();
    tar.file("a", "");
    let mut header = tar::Header::new_gnu();
    header.set_size(0);
    header.set_mode(0o4755);
    let builder = &mut tar.0;
    builder.append_data(&mut header, "root", &b""[..]).unwrap();
    fs::write(test.path("b.tar"), tar.data()).unwrap();
    test.read(&["b.tar/root"], "out");
    let mode = test
        .path("out/root")
        .metadata()
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7000, 0);
}

#[test]
fn names_that_only_differ_in_case() {
    let test = Test::new();
    zip(&test.path("a.zip"), &[("A.txt", "1"), ("a.txt", "2")]);
    test.read(&["a.zip"], "out");
    // Which names there are depends on the disk, but nothing is lost.
    let names = test.names("out/a.zip");
    let mut texts: Vec<_> = names
        .iter()
        .map(|n| test.text(&format!("out/a.zip/{n}")))
        .collect();
    texts.sort();
    assert_eq!(texts, ["1", "2"]);
}

#[test]
fn archives_that_fill_the_disk() {
    let test = Test::new();
    let zeros = "\0".repeat(4 << 20);
    zip(&test.path("a.zip"), &[("zeros", &zeros)]);
    let answer = test.read(&["a.zip"], "out");
    assert!(
        answer.contains("error=ask") && answer.contains("4.2 MB"),
        "{answer}"
    );
    assert!(test.names("out").is_empty());
    let props = [
        test.places(&["a.zip"]),
        path("to", &test.path("out")),
        flag("sure"),
    ];
    assert!(!test.ask("read", &props).contains("error"));
    assert_eq!(test.text("out/a.zip/zeros").len(), 4 << 20);

    // This kind doesn't say how much it is.
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(zeros.as_bytes()).unwrap();
    fs::write(test.path("b.gz"), packed.finish().unwrap()).unwrap();
    assert!(test.read(&["b.gz"], "out").contains("error=ask"));
    assert!(test.names("out").is_empty());
}

#[test]
fn all_kinds_of_tar() {
    let test = Test::new();
    let mut tar = Tar::new();
    tar.file("docs/a.txt", "hello");
    let tar = tar.data();
    let level = flate2::Compression::default();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), level);
    gzip.write_all(&tar).unwrap();
    let mut bzip2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bzip2.write_all(&tar).unwrap();
    let options = lzma_rust2::XzOptions::with_preset(1);
    let mut xz = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    xz.write_all(&tar).unwrap();
    // In two parts
    let level = || ruzstd::encoding::CompressionLevel::Fastest;
    let (first, second) = tar.split_at(700);
    let mut zstd = ruzstd::encoding::compress_to_vec(first, level());
    zstd.extend(ruzstd::encoding::compress_to_vec(second, level()));
    let all = [
        ("a.tar", tar.clone()),
        ("a.tar.gz", gzip.finish().unwrap()),
        ("a.tar.bz2", bzip2.finish().unwrap()),
        ("a.tar.xz", xz.finish().unwrap()),
        ("a.tar.zst", zstd),
    ];
    for (name, data) in all {
        fs::write(test.path(name), &data).unwrap();
        let list = test.list(&format!("{name}/docs"));
        assert!(list.contains("f 5 1766660000 a.txt"), "{name}: {list}");
        test.read(&[&format!("{name}/docs/a.txt")], "out");
        assert_eq!(test.text("out/a.txt"), "hello", "{name}");
        // Half of it
        fs::write(test.path(name), &data[..data.len() / 3]).unwrap();
        let answer = test.read(&[name], "out");
        assert!(answer.contains("error="), "{name}: {answer}");
        assert!(test.names("out").is_empty(), "{name}");
    }
}

#[test]
fn a_single_file() {
    let test = Test::new();
    let level = flate2::Compression::default();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), level);
    gzip.write_all(b"hello").unwrap();
    fs::write(test.path("notes.txt.gz"), gzip.finish().unwrap()).unwrap();
    let list = test.list("notes.txt.gz");
    assert!(
        list.contains("f - ") && list.contains(" notes.txt"),
        "{list}"
    );
    test.read(&["notes.txt.gz"], "out");
    assert_eq!(test.text("out/notes.txt.gz/notes.txt"), "hello");
    fs::write(test.path("b.zip"), "nothing of the kind").unwrap();
    assert!(test.list("b.zip").contains("error=unsupported"));
}

#[test]
fn passwords() {
    let test = Test::new();
    let mut writer = ZipWriter::new(File::create(test.path("a.zip")).unwrap());
    let options = SimpleFileOptions::default().with_aes_encryption(AesMode::Aes256, "secret");
    writer.start_file("a.txt", options).unwrap();
    writer.write_all(b"hello").unwrap();
    writer.finish().unwrap();

    let mut writer = ArchiveWriter::create(test.path("b.7z")).unwrap();
    writer.set_content_methods(vec![
        AesEncoderOptions::new("secret".into()).into(),
        EncoderMethod::LZMA2.into(),
    ]);
    let entry = ArchiveEntry::new_file("a.txt");
    let data = Cursor::new(b"hello");
    writer.push_archive_entry(entry, Some(data)).unwrap();
    // The names are locked, too.
    writer.set_encrypt_header(true);
    writer.finish().unwrap();

    assert!(test.list("a.zip").contains("a.txt"));
    let answer = test.list("b.7z");
    assert!(answer.contains("error=login asks=password"), "{answer}");
    for name in ["a.zip", "b.7z"] {
        let answer = test.read(&[name], "out");
        assert!(answer.contains("error=login"), "{name}: {answer}");
        let log_in = |password: &str| {
            let place = val("place", test.place(&format!("{name}/a.txt")));
            test.ask("login", &[place, val("password", password)])
        };
        let answer = log_in("wrong");
        assert!(answer.contains("error=login"), "{name}: {answer}");
        let answer = log_in("secret");
        assert!(!answer.contains("error"), "{name}: {answer}");
        let answer = test.read(&[name], "out");
        assert!(!answer.contains("error"), "{name}: {answer}");
        assert_eq!(test.text(&format!("out/{name}/a.txt")), "hello");
        assert!(test.list(name).contains("a.txt"));
    }
}

#[test]
fn archives_in_archives() {
    let test = Test::new();
    zip(&test.path("inner.zip"), &[("a.txt", "1"), ("b.txt", "2")]);
    let file = File::create(test.path("outer.zip")).unwrap();
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    writer.start_file("docs/inner.zip", options).unwrap();
    let inner = fs::read(test.path("inner.zip")).unwrap();
    writer.write_all(&inner).unwrap();
    writer.finish().unwrap();

    let list = test.list("outer.zip/docs/inner.zip");
    assert!(list.contains("a.txt") && list.contains("b.txt"), "{list}");
    test.read(&["outer.zip/docs/inner.zip/a.txt"], "out");
    assert_eq!(test.text("out/a.txt"), "1");
    // The archive as a file, and what is in it
    test.read(&["outer.zip/docs/inner.zip"], "out");
    assert_eq!(fs::read(test.path("out/inner.zip")).unwrap(), inner);
    test.read(&["outer.zip/docs/inner.zip/"], "out");
    assert_eq!(test.names("out/inner.zip"), ["a.txt", "b.txt"]);
    // There is no way to write to it.
    let place = test.place("outer.zip/docs/inner.zip/c");
    let answer = test.ask("make", &[val("place", place)]);
    assert!(answer.contains("error=read-only"), "{answer}");

    // Both are shown, one in the other.
    let place = val("places", test.place("outer.zip/docs/inner.zip"));
    test.service.show(&[place]);
    test.service.show_mounts();
    let said = (test.said)();
    assert_eq!(said.matches("+file-mount").count(), 2, "{said}");
    test.service.show(&[]);
    test.service.show_mounts();
    assert_eq!((test.said)().matches("-file-mount").count(), 2);
}

#[test]
fn changing_a_zip() {
    let test = Test::new();
    zip(
        &test.path("a.zip"),
        &[("docs/a.txt", "1"), ("docs/b.txt", "2"), ("c.txt", "3")],
    );
    let ask = |kind: &str, props: &[Prop]| {
        let answer = test.ask(kind, props);
        assert!(!answer.contains("error"), "{kind}: {answer}");
    };
    fs::create_dir(test.path("new")).unwrap();
    fs::write(test.path("new/d.txt"), "4").unwrap();
    symlink("d.txt", test.path("new/link")).unwrap();
    ask(
        "write",
        &[
            path("paths", &test.path("new")),
            val("names", "newer"),
            val("to", test.place("a.zip/docs")),
        ],
    );
    ask("make", &[val("place", test.place("a.zip/empty"))]);
    ask(
        "move",
        &[
            test.places(&["a.zip/c.txt"]),
            val("names", "e.txt"),
            val("to", test.place("a.zip/docs")),
        ],
    );
    ask("remove", &[test.places(&["a.zip/docs/a.txt"])]);
    test.read(&["a.zip"], "out");
    assert_eq!(test.names("out/a.zip"), ["docs", "empty"]);
    let docs = "out/a.zip/docs";
    assert_eq!(test.names(docs), ["b.txt", "e.txt", "newer"]);
    assert_eq!(test.text("out/a.zip/docs/e.txt"), "3");
    assert_eq!(test.text("out/a.zip/docs/newer/link"), "4");

    // The archive itself can't be in it, which whoever moves that folder has to know.
    let around = [
        path("paths", &test.path("")),
        val("names", "all"),
        val("to", test.place("a.zip")),
    ];
    let answer = test.ask("write", &around);
    assert!(answer.contains("left-out="), "{answer}");
    ask("remove", &[test.places(&["a.zip/all"])]);

    // A folder stays when nothing is in it any more.
    ask("remove", &[test.places(&["a.zip/docs/newer/link"])]);
    ask("remove", &[test.places(&["a.zip/docs/newer/d.txt"])]);
    assert!(test.list("a.zip/docs").contains(" newer"));

    // Nothing is replaced, and nothing is left behind.
    let taken = [
        path("paths", &test.path("new/d.txt")),
        val("names", "e.txt"),
        val("to", test.place("a.zip/docs")),
    ];
    assert!(test.ask("write", &taken).contains("error=exists"));
    let into_itself = [
        test.places(&["a.zip/docs"]),
        val("names", "docs"),
        val("to", test.place("a.zip/docs")),
    ];
    assert!(test.ask("move", &into_itself).contains("error="));
    assert_eq!(test.names(""), ["a.zip", "new", "out"]);
}

#[test]
fn what_cannot_be_changed() {
    let test = Test::new();
    let mut tar = Tar::new();
    tar.file("a.txt", "1");
    fs::write(test.path("a.tar"), tar.data()).unwrap();
    // A program that extracts itself
    zip(&test.path("b.zip"), &[("a.txt", "1")]);
    let zip = fs::read(test.path("b.zip")).unwrap();
    fs::write(test.path("b.exe"), [&b"MZ a program"[..], &zip].concat()).unwrap();
    for name in ["a.tar", "b.exe"] {
        assert!(test.list(name).contains("a.txt"), "{name}");
        let places = test.places(&[&format!("{name}/a.txt")]);
        let answer = test.ask("remove", &[places]);
        assert!(answer.contains("error=read-only"), "{name}: {answer}");
    }
}

#[test]
fn making_archives() {
    let test = Test::new();
    fs::create_dir_all(test.path("docs/empty")).unwrap();
    fs::write(test.path("docs/ü.txt"), "hello").unwrap();
    symlink("ü.txt", test.path("docs/link")).unwrap();
    fs::write(test.path("run"), "#!/bin/sh").unwrap();
    let rights = fs::Permissions::from_mode(0o755);
    fs::set_permissions(test.path("run"), rights).unwrap();
    let paths = [test.path("docs"), test.path("run")];
    let paths = paths.map(|p| p.to_string_lossy().into_owned()).join("\n");
    for (name, kind) in [
        ("a.zip", "application/zip"),
        ("a.tar.gz", "application/x-compressed-tar"),
    ] {
        let props = [
            val("paths", &*paths),
            path("to", &test.path(name)),
            val("type", kind),
        ];
        let answer = test.ask("create", &props);
        assert!(!answer.contains("error"), "{name}: {answer}");
        let answer = test.read(&[name], "out");
        assert!(!answer.contains("left-out"), "{name}: {answer}");
        let docs = format!("out/{name}/docs");
        assert_eq!(test.names(&docs), ["empty", "link", "ü.txt"]);
        assert_eq!(test.text(&format!("{docs}/link")), "hello");
        let run = test.path(&format!("out/{name}/run")).metadata().unwrap();
        assert_eq!(run.permissions().mode() & 0o100, 0o100);
        // Never over something else
        assert!(test.ask("create", &props).contains("error="));
        assert!(test.path(name).exists());
    }
}

#[test]
fn stopping() {
    let test = Test::new();
    zip(&test.path("a.zip"), &[("a.txt", "hello")]);
    fs::create_dir(test.path("out")).unwrap();
    let props = [
        test.places(&["a.zip"]),
        path("to", &test.path("out")),
        val("work", "5"),
    ];
    let job = test.service.job(&props);
    test.service.cancel(&[val("work", "5")]);
    test.service.answer("read", 7, &props, job);
    let said = (test.said)();
    assert!(said.contains(".read 7 error=cancelled"), "{said}");
    assert!(test.names("out").is_empty());
}
