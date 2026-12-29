//! With a real restic. Without it, these only say so.

use super::*;
use crate::testing::Folder;

fn engine(folder: &Folder) -> Option<Engine> {
    let program = std::env::var_os("BYO_TEST_RESTIC")
        .map(PathBuf::from)
        .or_else(find);
    let engine = program.and_then(|p| Engine::new(p, &folder.path().join("cache")).ok());
    if engine.is_none() {
        eprintln!("restic isn't installed, so this isn't tested");
    }
    engine
}

fn repo(folder: &Folder, name: &str) -> Repo {
    Repo {
        at: Where::Folder(folder.path().join(name)),
        password: Password::new().unwrap(),
        is_fresh: false,
        is_read_only: false,
    }
}

#[test]
fn stopped_at_any_moment() {
    let folder = Folder::new("stopped");
    let Some(engine) = engine(&folder) else {
        return;
    };
    let repo = repo(&folder, "repo");
    let stop = unstoppable();
    engine.init(&repo, &stop).unwrap();
    let home = folder.path().join("home");
    fs::create_dir(&home).unwrap();
    for i in 0..30 {
        let mut data = vec![0; 1_000_000];
        getrandom::fill(&mut data).unwrap();
        fs::write(home.join(i.to_string()), data).unwrap();
    }
    let paths = [home];
    let backup = Backup {
        host: "dev1",
        paths: &paths,
        exclude: &[],
        parent: None,
        is_partial: false,
        is_forced: false,
        folder: folder.path(),
    };
    for pause in [400, 700, 900, 1100] {
        let stop = unstoppable();
        let later = stop.clone();
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(pause));
            later.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let result = engine.backup(&repo, &backup, &stop, |_| ());
        // A fast computer may be done before.
        assert!(
            matches!(result, Ok(_) | Err(Trouble::Stopped)),
            "{result:?}"
        );
        assert!(start.elapsed() < Duration::from_secs(15));
        thread.join().unwrap();
    }
    engine.unlock(&repo, &stop).unwrap();
    let mut last = Progress::default();
    let summary = engine
        .backup(&repo, &backup, &stop, |now| last = now)
        .unwrap();
    assert_eq!((summary.files, summary.bytes), (30, 30_000_000));
    engine.check(&repo, true, &stop).unwrap();
}

#[test]
fn what_goes_wrong() {
    let folder = Folder::new("wrong");
    let Some(engine) = engine(&folder) else {
        return;
    };
    let stop = unstoppable();
    let none = repo(&folder, "none");
    assert_eq!(engine.snapshots(&none, &stop), Err(Trouble::NoRepository));
    assert!(!folder.path().join("none").exists());
    let mine = repo(&folder, "repo");
    let id = engine.init(&mine, &stop).unwrap();
    assert_eq!(engine.id(&mine, &stop).unwrap(), id);
    assert!(engine.snapshots(&mine, &stop).unwrap().is_empty());
    let other = Repo {
        password: Password::new().unwrap(),
        ..mine.clone()
    };
    assert_eq!(engine.id(&other, &stop), Err(Trouble::WrongPassword));
    // A file that can't be read is no failure. Root can read anything.
    let home = folder.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(home.join("a"), "a").unwrap();
    let gone = folder.path().join("gone");
    let paths = [home, gone];
    let backup = Backup {
        host: "dev1",
        paths: &paths,
        exclude: &[],
        parent: None,
        is_partial: true,
        is_forced: false,
        folder: folder.path(),
    };
    let summary = engine.backup(&mine, &backup, &stop, |_| ()).unwrap();
    assert_eq!(summary.files, 1);
    assert!(engine.snapshots(&mine, &stop).unwrap()[0].is_partial);
    // Nothing of ours is left there.
    assert!(!folder.path().join("paths").exists());
    let missing = Engine::new("/no/restic".into(), &folder.path().join("cache"));
    assert!(matches!(missing, Err(Trouble::Missing)));
}

#[test]
fn nothing_secret_in_arguments() {
    let folder = Folder::new("secret");
    // Writes down what it gets.
    let script = folder.path().join("restic");
    let text = format!(
        "#!/bin/sh\nif [ \"$1\" = version ]; then echo 'restic 0.20.0 x'; exit 0; fi\n\
         (echo \"$@\"; env) >> '{}'\ncat > /dev/null\n",
        folder.path().join("log").display()
    );
    fs::write(&script, text).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    // For a moment, another test that starts a program can still have the file open.
    let new = || Engine::new(script.clone(), &folder.path().join("cache"));
    let mut tries = (0..100).map(|_| {
        thread::sleep(Duration::from_millis(20));
        new()
    });
    let engine = tries.find_map(Result::ok).unwrap();
    let mut repo = repo(&folder, "repo");
    repo.at = Where::Socket("/run/a.sock".into());
    assert!(engine.unlock(&repo, &unstoppable()).is_ok());
    let log = fs::read_to_string(folder.path().join("log")).unwrap();
    assert!(log.contains("rest:http+unix:///run/a.sock:/"), "{log}");
    assert!(!log.contains(repo.password.text()));
    assert!(!log.contains("CARGO"), "{log}");
}
