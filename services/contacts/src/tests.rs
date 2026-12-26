use byo_kit::out::test_out;

use super::*;

struct Test {
    contacts: Contacts,
    take: Box<dyn Fn() -> String>,
    root: std::path::PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Test {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("byo-contacts-m-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (out, take) = test_out();
        let mut contacts = Contacts::new(out, Store::new(root.clone()));
        contacts.start();
        let out = take();
        assert!(
            out.contains("+address-book in-personal label=Personal"),
            "{out}"
        );
        Self {
            contacts,
            take: Box::new(take),
            root,
        }
    }

    fn send(&mut self, text: &str) -> String {
        let commands = byo::parser::parse(text).unwrap();
        commands.into_iter().for_each(|c| self.contacts.command(c));
        (self.take)()
    }

    /// Returns the ID.
    fn add(&mut self, props: &str) -> String {
        let out = self.send(&format!("?put 0 all {props}"));
        let id = out.split("id=").last().unwrap();
        let id: String = id.chars().take_while(|c| !c.is_whitespace()).collect();
        assert!(!out.contains("error"), "{out}");
        id
    }
}

#[test]
fn making_and_finding() {
    let mut t = Test::new("find");
    let ana = t.add(
        "given=Ana family=Silva emails=\"home=ana%40x.org\nwork=a.s%40work.org\" \
         phones=\"mobile=%2B351%20912%20345\" birthday=1985-04-12 groups=\"Work\"",
    );
    let bo = t.add(
        "given=Bo family=Lund birthday=\"--02-29\" addresses=\"home=;;Gata%201%0AHus;Lund;;;\"",
    );
    let out = t.send("?contacts 1 all");
    assert!(
        out.contains("count=2") && out.contains("names=\"Bo Lund\\nAna Silva\""),
        "{out}"
    );
    assert!(out.contains("groups=Work"), "{out}");
    assert!(
        t.send("?contacts 2 all sort=given")
            .contains("names=\"Ana Silva\\nBo Lund\"")
    );
    for (text, id) in [
        ("silva", &ana),
        ("912 345", &ana),
        ("a.s@work", &ana),
        ("gata", &bo),
    ] {
        let out = t.send(&format!("?contacts 3 all text=\"{text}\""));
        assert!(out.contains(&format!("ids={id}")), "{text}: {out}");
    }
    assert!(t.send("?contacts 4 all group=Work").contains("count=1"));

    let out = t.send(&format!("?contact 5 all id={bo}"));
    assert!(
        out.contains("home=%3B%3BGata%25201%2520Hus%3BLund"),
        "{out}"
    );
    let out = t.send("?complete 6 all text=an");
    assert!(out.contains("values=\"ana@x.org\\na.s@work.org\""), "{out}");
    assert!(
        t.send("?complete 7 all text=ana kind=phone")
            .contains("+351 912 345")
    );

    let out = t.send("?birthdays 8 all from=2026-02-01 to=2026-05-01");
    assert!(
        out.contains("dates=\"2026-02-28\\n2026-04-12\"") && out.contains("ages=\"\\n41\""),
        "{out}"
    );
    assert!(t.send("?birthdays 9 all from=soon").contains("error"));
    assert!(t.send("?photo 10 all id=x").contains("error"));
    assert!(t.send("?contacts 11 other").contains("error=unhandled"));
}

#[test]
fn changing_and_undoing() {
    let mut t = Test::new("change");
    let ana = t.add("given=Ana notes=\"One\nTwo\"");
    let id = t.add("given=Ana family=Silva phones=\"mobile=1\"");
    let out = t.send(&format!("?put 1 all id={id} job=Cook"));
    assert!(out.contains("version="), "{out}");
    let out = t.send(&format!("?contact 2 all id={id}"));
    assert!(
        out.contains("job=Cook") && out.contains("phones=\"mobile=1\""),
        "{out}"
    );
    assert!(
        t.send(&format!("?put 3 all id={id} birthday=soon"))
            .contains("error")
    );

    t.send(&format!("?merge 4 all ids=\"{id}\n{ana}\""));
    let out = t.send("?contacts 5 all");
    assert!(
        out.contains("count=1") && out.contains(&format!("ids={id}")),
        "{out}"
    );
    t.send("?undo 6 all");
    assert!(t.send("?contacts 7 all").contains("count=2"));
    t.send(&format!("?remove 8 all ids=\"{id}\n{ana}\""));
    assert!(t.send("?contacts 9 all").contains("count=0"));
    t.send("?undo 10 all");
    let out = t.send("?export 11 all");
    assert_eq!(out.matches("BEGIN:VCARD").count(), 2, "{out}");
    t.send("?redo 12 all");
    assert!(t.send("?contacts 13 all").contains("count=0"));
    let out = t.send(".set in-personal label=Mine");
    assert!(
        out.contains("+address-book in-personal label=Mine"),
        "{out}"
    );
}
