use std::process::{Command, Stdio};

use super::*;

fn folder(name: &str) -> PathBuf {
    let name = format!("byo-passwords-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn change(fields: &[(&str, &str)], group: Option<&str>) -> Change {
    let value = |v: &str| Some(Zeroizing::new(v.to_owned()));
    Change {
        fields: (fields.iter())
            .map(|(name, v)| ((*name).to_owned(), value(v), false))
            .collect(),
        group: group.map(str::to_owned),
        tags: None,
    }
}

/// Run KeePassXC with a password. `None` if it isn't there.
fn keepassxc(password: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new("keepassxc-cli");
    let command = command.args(args).stdin(Stdio::piped());
    let mut child = (command.stdout(Stdio::piped()).stderr(Stdio::piped()))
        .spawn()
        .ok()?;
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{password}").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {error}");
    Some(String::from_utf8(out.stdout).unwrap())
}

#[test]
fn entries_and_their_history() {
    let folder = folder("entries");
    let path = folder.join("a.kdbx");
    let mut vault = Vault::create(&path, "Mine", Key::new("geheim", None)).unwrap();
    let mail = [
        ("title", "Mail <&> \"Post\""),
        ("username", "ana"),
        ("password", "aaa"),
        ("Recovery", "one\r\ntwo"),
    ];
    let mail = Change {
        tags: Some("work;mail".into()),
        ..change(&mail, None)
    };
    let mail = vault.put(None, &mail).unwrap();
    let secret = "otpauth://totp/x:ana?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8";
    let bank = [("title", "Bank"), ("password", "aaa"), ("otp", secret)];
    let bank = vault.put(None, &change(&bank, Some("Money/Home"))).unwrap();

    let mut again = Vault::open(&path, Key::new("geheim", None)).unwrap();
    assert_eq!(again.label(), "Mine");
    assert_eq!(again.groups(), ["Money", "Money/Home"]);
    let all = again.entries();
    assert_eq!((all.len(), &all[0].id, &all[1].id), (2, &mail, &bank));
    assert_eq!(all[0].title, "Mail <&> \"Post\"");
    assert_eq!((&*all[0].tags, all[0].issue), ("work;mail", "reused"));
    assert_eq!((&*all[1].group, all[1].has_code), ("Money/Home", true));
    assert!((all[1].modified - now()).abs() < 5);
    assert_eq!(*again.get(&mail, "Recovery").unwrap(), "one\r\ntwo");
    // From RFC 6238
    assert_eq!(again.code(&bank, 59), Some(("94287082".into(), 1, 30)));
    let old = again.code(&bank, 1_111_111_111).unwrap();
    assert_eq!(old.0, "14050471");

    // What is in the file isn't readable.
    let xml = |vault: &Vault| {
        let bytes = std::fs::read(&vault.path).unwrap();
        let (_, xml, _) = Container::read(&bytes, &vault.key, None).unwrap();
        String::from_utf8(xml.to_vec()).unwrap()
    };
    assert!(!xml(&again).contains("aaa") && !xml(&again).contains("GEZDG"));

    // Something that others have written stays.
    let entry = again.file.child_mut("Root").child_mut("Group");
    entry.children.push(Node::with_text("FromElsewhere", "ü"));
    for i in 0..12 {
        let password = format!("correct horse {i}");
        let password = change(&[("password", &password)], None);
        again.put(Some(&mail), &password).unwrap();
    }
    let mut gone = change(&[], Some("Work"));
    gone.fields.push(("Recovery".into(), None, false));
    again.put(Some(&mail), &gone).unwrap();
    // The other one notices.
    assert!(vault.update().unwrap() && !vault.update().unwrap());
    assert!(xml(&vault).contains("<FromElsewhere>ü</FromElsewhere>"));
    assert_eq!(*vault.get(&mail, "password").unwrap(), "correct horse 11");
    assert_eq!(vault.get(&mail, "Recovery"), None);
    let history = vault.entry(&mail).unwrap().child("History").unwrap();
    assert_eq!(history.children.len(), 10);
    assert_eq!(vault.entries().last().unwrap().group, "Work");
    assert_eq!(vault.entries()[0].issue, "weak");

    assert!(vault.restore(&mail).is_err(), "it is still there");
    assert!(!vault.remove(&mail).unwrap());
    let all = vault.entries();
    assert!(all.iter().any(|e| e.id == mail && e.is_removed));
    assert!(!vault.groups().contains(&"Recycle Bin".to_owned()));
    // It comes back to its group, and to the top if nobody knows that any more.
    vault.restore(&mail).unwrap();
    let group = |vault: &Vault| {
        let all = vault.entries().into_iter();
        let mut here = all.filter(|e| e.id == mail && !e.is_removed);
        here.next().unwrap().group
    };
    assert_eq!(group(&vault), "Work");
    vault.remove(&mail).unwrap();
    vault.removed_from.clear();
    vault.restore(&mail).unwrap();
    assert_eq!(group(&vault), "");
    vault.remove(&mail).unwrap();
    assert!(vault.remove(&mail).unwrap());
    assert!(!vault.has(&mail) && vault.remove(&mail).is_err());

    // A new password
    vault.set_key(Key::new("neu", None)).unwrap();
    assert!(Vault::open(&path, Key::new("geheim", None)).is_err());
    assert_eq!(
        Vault::open(&path, Key::new("neu", None))
            .unwrap()
            .entries()
            .len(),
        1
    );
    assert!(Vault::create(&path, "Mine", Key::new("x", None)).is_err());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn nothing_changes_if_it_cant_be_written() {
    let folder = folder("unwritable");
    let path = folder.join("a.kdbx");
    let mut vault = Vault::create(&path, "Mine", Key::new("x", None)).unwrap();
    std::fs::create_dir(folder.join(".a.kdbx.new")).unwrap();
    assert!(vault.put(None, &change(&[("title", "a")], None)).is_err());
    assert!(vault.entries().is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn keepassxc_understands_us_and_we_understand_it() {
    let folder = folder("keepassxc");
    let path = folder.join("a.kdbx");
    let file = path.to_str().unwrap();
    let mut vault = Vault::create(&path, "Mine", Key::new("geheim", None)).unwrap();
    let entry = [
        ("title", "Bank"),
        ("username", "ana"),
        ("password", "s3cr€t"),
        ("otp", "otpauth://totp/x?secret=GEZDGNBV"),
    ];
    let id = vault.put(None, &change(&entry, Some("Money"))).unwrap();
    let show = [
        "show",
        "-q",
        "-a",
        "UserName",
        "-a",
        "Password",
        file,
        "Money/Bank",
    ];
    let Some(shown) = keepassxc("geheim", &show) else {
        eprintln!("KeePassXC isn’t there");
        return;
    };
    assert_eq!(shown, "ana\ns3cr€t\n");
    keepassxc(
        "geheim",
        &["add", "-q", "-u", "bo", "-g", "-L", "30", file, "Shop"],
    );
    keepassxc("geheim", &["edit", "-q", "-u", "bea", file, "Money/Bank"]);
    assert!(vault.update().unwrap());
    let all = vault.entries();
    assert_eq!(all.len(), 2);
    let shop = all.iter().find(|e| e.title == "Shop").unwrap();
    assert_eq!((&*shop.username, shop.issue), ("bo", ""));
    assert_eq!(*vault.get(&id, "username").unwrap(), "bea");
    assert_eq!(vault.get(&shop.id, "password").unwrap().len(), 30);
    // There may be another one just now.
    let code = || vault.code(&id, now() as u64).unwrap().0;
    let before = code();
    let theirs = keepassxc("geheim", &["show", "-q", "-t", file, "Money/Bank"]).unwrap();
    assert!([before, code()].contains(&theirs.trim().to_owned()));
    vault.remove(&id).unwrap();
    let list = keepassxc("geheim", &["ls", "-q", "-R", file]).unwrap();
    assert!(list.contains("Recycle Bin/\n  Bank"), "{list}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn old_files() {
    let folder = folder("old");
    let path = folder.join("a.kdbx");
    let file = path.to_str().unwrap();
    // It still makes KDBX 3.
    let password = "geheim\ngeheim";
    if keepassxc(password, &["db-create", "-q", "-p", file]).is_none() {
        return;
    }
    keepassxc(
        "geheim\ns€cret",
        &["add", "-q", "-p", "-u", "bo", file, "Shop"],
    );
    let attached = folder.join("note.txt");
    std::fs::write(&attached, "hello").unwrap();
    let attached = attached.to_str().unwrap();
    let import = [
        "attachment-import",
        "-q",
        file,
        "Shop",
        "note.txt",
        attached,
    ];
    keepassxc("geheim", &import);
    assert_eq!(std::fs::read(&path).unwrap()[10], 3);
    let wrong = Vault::open(&path, Key::new("falsch", None));
    assert!(matches!(wrong, Err(Failure::File(Error::WrongKey))));
    let mut vault = Vault::open(&path, Key::new("geheim", None)).unwrap();
    let shop = vault.entries().remove(0);
    assert_eq!((&*shop.title, &*shop.username), ("Shop", "bo"));
    assert!((shop.modified - now()).abs() < 60, "{shop:?}");
    assert_eq!(*vault.get(&shop.id, "password").unwrap(), "s€cret");

    vault.put(None, &change(&[("title", "New")], None)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap()[10], 4);
    let show = ["show", "-q", "-a", "Password", file, "Shop"];
    assert_eq!(keepassxc("geheim", &show).unwrap(), "s€cret\n");
    let export = [
        "attachment-export",
        "-q",
        "--stdout",
        file,
        "Shop",
        "note.txt",
    ];
    assert_eq!(keepassxc("geheim", &export).unwrap(), "hello");
    std::fs::remove_dir_all(folder).unwrap();
}
