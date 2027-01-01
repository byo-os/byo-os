use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const GERMAN: &str = r##"# Ours
msgid ""
msgstr ""
"Language: de\n"
"Plural-Forms: nplurals=2; plural=(n != 1);\n"

#. A menu
#: src/a.rs src/b.rs
msgid "Open"
msgstr "Öffnen"

msgid "Delete “{name}”?"
msgstr ""

msgid "{count} note"
msgid_plural "{count} notes"
msgstr[0] ""
msgstr[1] ""

#, fuzzy
#| msgid "Shut"
msgid "Close the folder"
msgstr "Verzeichnis zu"

#~ msgid "Old"
#~ msgstr "Alt"
"##;

const GLOSSARY: &str = "language = \"de\"\n[style]\nplural_forms = \"nplurals=2; plural=(n != 1);\"\n\
                        [[term]]\nen = \"Folder\"\nto = \"Ordner\"\n";

/// The writing tools, as the assistant has them
const TOOLS: &str = "+writing-tools assistant:writing available";

struct Test {
    app: App,
    inputs: Receiver<Input>,
    out: Box<dyn Fn() -> String>,
    folder: PathBuf,
    goes_on: bool,
}

impl Drop for Test {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.folder));
    }
}

impl Test {
    fn new(name: &str) -> Self {
        let name = format!("byo-translations-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        drop(std::fs::remove_dir_all(&folder));
        for inside in ["de", "glossary", "templates"] {
            std::fs::create_dir_all(folder.join(inside)).unwrap();
        }
        let folder = folder.canonicalize().unwrap();
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let mut app = App::new(out, "tr".into(), sender);
        app.open("");
        take();
        Self {
            app,
            inputs,
            out: Box::new(take),
            folder,
            goes_on: true,
        }
    }

    /// With a German file, and a glossary
    fn german(name: &str) -> Self {
        let mut t = Self::new(name);
        std::fs::write(t.folder.join("glossary/de.toml"), GLOSSARY).unwrap();
        let path = t.file("de/app.po", GERMAN);
        t.open(&path);
        t
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.goes_on = self.app.hear(Input::Commands(commands));
        (self.out)()
    }

    /// Wait for what is in the other files.
    fn memory(&mut self) -> String {
        let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
        self.app.hear(input);
        (self.out)()
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn open(&mut self, path: &Path) -> String {
        self.app.open_file(path, "");
        (self.out)()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.join(name)).unwrap()
    }

    fn entry(&self, i: usize) -> &Entry {
        self.app.doc.as_ref().unwrap().entry(i).unwrap()
    }

    fn act(&mut self, name: &str) -> String {
        self.app.act(name, "c:s");
        (self.out)()
    }
}

/// The number of the last request of a kind
fn seq(out: &str, kind: &str) -> u64 {
    let start = out
        .rfind(&format!("?{kind} "))
        .unwrap_or_else(|| panic!("{kind}: {out}"));
    let number = out[start..].split_whitespace().nth(1).unwrap();
    number.parse().unwrap()
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part} in {out}");
}

#[test]
fn a_file_is_shown_changed_and_saved() {
    let mut t = Test::new("open");
    let path = t.file("de/app.po", GERMAN);
    let out = t.open(&path);
    has(&out, "+navigation-view nav");
    has(&out, "count=4");
    has(&out, "+text-field text-0-0");
    has(&out, "lang=de");
    has(&out, ".set set-recent");
    let out = t.send("!select 0 list selected=1 current=1");
    has(&out, "+text-field text-1-0");
    has(&out, "label=\"{name}\"");
    let out = t.send("!input 1 text-1-0 value=\"Löschen?\"");
    has(&out, "{name} is missing.");
    has(&out, "app.po — Edited");
    let out = t.send("!input 2 text-1-0 value=\"„{name}“ löschen?\"");
    assert!(!out.contains("is missing."), "{out}");
    t.send("!input 3 note-1 value=\"Sure?\"");
    t.act("save");
    let expected = GERMAN.replace(
        "msgid \"Delete “{name}”?\"\nmsgstr \"\"",
        "# Sure?\nmsgid \"Delete “{name}”?\"\nmsgstr \"„{name}“ löschen?\"",
    );
    assert_eq!(t.read("de/app.po"), expected);
    assert!(!t.app.doc.as_ref().unwrap().is_changed());
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn arguments_go_where_the_caret_is() {
    let mut t = Test::german("insert");
    t.send("!select 0 list selected=1 current=1");
    t.send("!input 1 text-1-0 value=\"a b\"");
    t.send("!selection 0 text-1-0 from=2 to=2 caret=2");
    let out = t.send("!press 0 place-0");
    has(&out, ".replace text-1-0 ranges=2-2 text=\"{name}\"");
    let out = t.send("!select 1 list selected=3 current=3");
    has(&out, "Folder → Ordner");
    // “Verzeichnis” isn't what the glossary has.
    has(&out, "The glossary has “Ordner” for “Folder”.");
    has(&out, "Previous Original");
}

#[test]
fn what_is_in_the_list() {
    let mut t = Test::german("list");
    let out = t.send("!change 0 filter value=untranslated");
    has(&out, "count=2");
    // It stays while someone works on it.
    t.send("!select 0 list selected=0 current=0");
    t.send("!input 0 text-1-0 value=\"{name} weg?\"");
    assert_eq!(t.app.shown, [1, 2]);
    t.act("show-needs-work");
    assert_eq!(t.app.shown, [3]);
    t.act("show-all");
    // Accents don't matter, and comments count.
    t.send("!input 1 find-1 value=offnen");
    assert_eq!(t.app.shown, [0]);
    t.send("!input 2 find-1 value=\"a menu\"");
    assert_eq!(t.app.shown, [0]);
    t.send("!input 3 find-1 value=\"\"");
    t.send("!change 1 sort value=by-state");
    assert_eq!(t.app.shown, [2, 3, 0, 1]);
    t.act("by-text");
    assert_eq!(t.app.shown.len(), 4);
}

#[test]
fn keys() {
    let mut t = Test::german("keys");
    t.send("!keydown 0 body key=ArrowDown mod-ctrl target=tr:text-0-0");
    assert_eq!(t.app.current, Some(1));
    t.send("!keydown 1 body key=b mod-ctrl target=tr:text-1-0");
    assert_eq!(t.entry(1).texts, ["Delete “{name}”?"]);
    t.send("!keydown 2 body key=u mod-ctrl");
    assert!(t.entry(1).is_fuzzy);
    let out = t.send("!keydown 3 body key=Enter mod-ctrl");
    assert!(t.entry(1).is_done() && t.app.current == Some(2));
    has(&out, ".focus text-2-0");
    t.send("!keydown 4 body key=z mod-ctrl");
    assert!(t.entry(1).is_fuzzy);
    // The field to search in has an undo of its own.
    let out = t.send("!keydown 5 body key=z mod-ctrl target=tr:find-1");
    has(&out, "!ack keydown 5 handled=false");
    for _ in 0..5 {
        t.act("undo");
    }
    assert!(!t.app.doc.as_ref().unwrap().is_changed());
    t.act("redo");
    assert!(t.entry(1).is_translated());
}

#[test]
fn plurals_and_a_preview() {
    let mut t = Test::german("plurals");
    let out = t.send("!select 0 list selected=2 current=2");
    has(&out, "Translation for 1");
    has(&out, "Translation for 0, 2, 3, 4…");
    t.send("!input 0 text-2-0 value=\"{count} Notiz\"");
    let out = t.send("!input 1 text-2-1 value=\"{count} Notizen\"");
    has(&out, "3 Notizen");
    let out = t.send("!input 2 value-count value=1");
    has(&out, "1 Notiz\"");
    let out = t.send("!input 3 value-count value=1234");
    has(&out, "1.234 Notizen");
}

#[test]
fn suggestions_from_other_files() {
    let mut t = Test::new("memory");
    let other = "msgid \"Delete “{name}”\"\nmsgstr \"„{name}“ löschen\"\n\nmsgid \"Close the folder\"\nmsgstr \"Ordner schließen\"\n";
    t.file("de/other.po", other);
    let path = t.file("de/app.po", GERMAN);
    t.open(&path);
    t.memory();
    let out = t.send("!select 0 list selected=1 current=1");
    has(&out, "+view take-0");
    has(&out, "de/other.po");
    t.act("take-0");
    assert_eq!(t.entry(1).texts, ["„{name}“ löschen"]);
    // It was only similar.
    assert!(t.entry(1).is_fuzzy);
    t.send("!select 1 list selected=3 current=3");
    t.send("!pointerdown 0 take-0");
    assert!(t.entry(3).is_done() && t.entry(3).previous.is_none());
}

#[test]
fn a_new_translation_from_a_template() {
    let mut t = Test::new("new");
    let text = "#, fuzzy\nmsgid \"\"\nmsgstr \"\"\n\"Language: \\n\"\n\nmsgid \"{count} note\"\nmsgid_plural \"{count} notes\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n";
    let path = t.file("templates/app.pot", text);
    std::fs::create_dir(t.folder.join("pl")).unwrap();
    let out = t.open(&path);
    has(&out, "+app-window language");
    has(&out, "This is a template.");
    // Nothing can be changed in it.
    assert!(!t.app.can("copy-source") && !t.app.can("save"));
    let out = t.send("!change 0 language-code value=pl");
    has(&out, "nplurals=3");
    let out = t.send("!press 0 language-yes");
    has(&out, "+text-field text-0-2");
    let out = t.act("save");
    has(&out, "+file-dialog file");
    has(&out, "name=app.po");
    has(&out, "/pl\"");
    let target = t.folder.join("pl/app.po");
    t.send(&format!("!select 0 file paths=\"{}\"", target.display()));
    let saved = t.read("pl/app.po");
    has(&saved, "\"Language: pl\\n\"");
    has(&saved, "msgstr[2] \"\"");
    assert!(!saved.contains("fuzzy"), "{saved}");
    assert_eq!(t.read("templates/app.pot"), text);
}

#[test]
fn an_update() {
    let mut t = Test::german("update");
    t.memory();
    let template = "msgid \"\"\nmsgstr \"\"\n\nmsgid \"Open\"\nmsgstr \"\"\n\nmsgid \"Close this folder\"\nmsgstr \"\"\n\nmsgid \"Print\"\nmsgstr \"\"\n";
    let path = t.file("templates/app.pot", template);
    let out = t.act("update");
    has(&out, "mode=open");
    has(&out, "templates\"");
    let out = t.send(&format!("!select 0 file paths=\"{}\"", path.display()));
    has(&out, "The translation has been updated");
    has(&out, "1 new text");
    has(&out, "1 similar text, which needs work");
    has(&out, "3 texts removed");
    let doc = t.app.doc.as_ref().unwrap();
    assert!(doc.document.entries.iter().any(|e| e.id == "Old"));
    t.send("!press 0 ask button=ok");
    t.act("undo");
    assert!(!t.app.doc.as_ref().unwrap().is_changed());
}

#[test]
fn nothing_is_lost() {
    let mut t = Test::german("lost");
    t.send("!input 0 text-0-0 value=Auf");
    let out = t.send("!close 0 w");
    has(&out, "Do you want to save the changes to “app.po”?");
    t.send("!press 0 ask button=cancel");
    assert!(t.goes_on && t.app.is_open);

    // Someone else changes the file.
    t.file("de/app.po", &GERMAN.replace("Öffnen", "Aufmachen"));
    t.app.tick();
    has(&(t.out)(), "has been changed");
    t.send("!press 1 ask button=keep");
    assert_eq!(t.entry(0).texts, ["Auf"]);
    t.app.tick();
    assert!(t.app.asks.is_none());
    t.file("de/app.po", &GERMAN.replace("Öffnen", "Mach auf"));
    let out = t.act("save");
    has(&out, "Replace");
    t.send("!press 2 ask button=reload");
    assert_eq!(t.entry(0).texts, ["Mach auf"]);

    // Without changes, it is just shown.
    t.file("de/app.po", &GERMAN.replace("Öffnen", "Aufmachen"));
    t.app.tick();
    assert_eq!(t.entry(0).texts, ["Aufmachen"]);

    let other = t.file("de/other.po", GERMAN);
    t.send("!input 1 text-0-0 value=Auf");
    t.open(&other);
    t.send("!press 3 ask button=save");
    has(&t.read("de/app.po"), "msgstr \"Auf\"");
    assert_eq!(t.app.doc.as_ref().unwrap().path.as_deref(), Some(&*other));
    t.send("!quit 0 main");
    assert!(!t.goes_on);
}

#[test]
fn files_that_make_no_sense() {
    let mut t = Test::new("nonsense");
    let path = t.file("de/a.po", "Hello");
    has(&t.open(&path), "“a.po” can’t be opened");
    t.send("!press 0 ask button=ok");
    std::fs::write(&path, b"msgid \"\xe9\"").unwrap();
    has(&t.open(&path), "UTF-8");
    assert!(t.app.doc.is_none());
}

#[test]
fn a_model_suggests_one() {
    let mut t = Test::german("suggest");
    assert!(!t.app.can("suggest"));
    t.send(TOOLS);
    t.send("!select 0 list selected=1 current=1");
    let out = t.act("suggest");
    has(&out, "assistant:writing");
    has(&out, "language=German");
    has(&out, "for=tr:main");
    has(&out, "don’t translate them: {name}");
    assert!(!out.contains("+task"), "{out}");
    // It is asked once more if something is missing.
    let first = seq(&out, "translate");
    let out = t.send(&format!(".translate {first} text=\"Löschen?\""));
    has(&out, "An answer before was wrong: {name} is missing");
    let second = seq(&out, "translate");
    t.send(&format!(".translate {second} text=\"„{{name}}“ löschen?\""));
    assert!(t.app.work.is_none());
    let entry = t.entry(1);
    assert_eq!(entry.texts, ["„{name}“ löschen?"]);
    assert!(entry.is_fuzzy);
}

#[test]
fn a_model_translates_the_rest() {
    let mut t = Test::german("batch");
    t.send(TOOLS);
    let out = t.act("translate");
    has(&out, "Translating 1 of 2…");
    let n = seq(&out, "translate");
    // Wrong twice, so this one is left out.
    let out = t.send(&format!(".translate {n} text=Weg"));
    let n = seq(&out, "translate");
    let out = t.send(&format!(".translate {n} text=Weg"));
    has(&out, "Translating 2 of 2…");
    has(&out, "these numbers: 1");
    let n = seq(&out, "translate");
    let out = t.send(&format!(".translate {n} text=\"{{count}} Notiz\""));
    has(&out, "these numbers: 0, 2, 3, 4");
    let n = seq(&out, "translate");
    let out = t.send(&format!(".translate {n} text=\"{{count}} Notizen\""));
    has(&out, "1 text couldn’t be translated");
    assert!(!t.entry(1).is_translated());
    assert_eq!(t.entry(2).texts, ["{count} Notiz", "{count} Notizen"]);
    assert!(t.entry(2).is_fuzzy);
    t.send("!press 0 ask button=ok");

    // It can be stopped, and nothing comes after that.
    let out = t.act("translate");
    let n = seq(&out, "translate");
    let out = t.act("stop");
    has(&out, ".stop assistant:writing for=tr:main");
    t.send(&format!(".translate {n} text=\"{{name}} weg\""));
    assert!(!t.entry(1).is_translated());

    // Only what is selected
    t.send("!select 1 list selected=\"0-1\" current=1");
    assert_eq!(t.app.untranslated(), [1]);
    let out = t.act("translate");
    let n = seq(&out, "translate");
    let out = t.send(&format!(".translate {n} error=off"));
    has(&out, "Writing Tools aren’t available");
}

#[test]
fn proofreading() {
    let mut t = Test::german("proofread");
    t.send(TOOLS);
    let out = t.act("proofread");
    has(&out, "action=proofread");
    has(&out, "can-replace");
    let n = seq(&out, "write");
    t.send(&format!(".write {n} how=replace text=\"Öffnen!\""));
    assert_eq!(t.entry(0).texts, ["Öffnen!"]);
    assert!(t.entry(0).is_fuzzy);
    let out = t.act("proofread");
    let n = seq(&out, "write");
    t.send("!input 0 text-0-0 value=Auf");
    let out = t.send(&format!(".write {n} how=replace text=Zu"));
    has(&out, "The text has changed");
    assert_eq!(t.entry(0).texts, ["Auf"]);
}

#[test]
fn an_agent_gets_the_file() {
    let mut t = Test::german("agent");
    let out = t.act("hand-over");
    has(&out, "apps:byo-agents");
    has(&out, "glossary/de.toml");
    has(&out, "3 texts in it are not done yet");
    has(&out, "msgfmt --check");
    let n = seq(&out, "share");
    let out = t.send(&format!(".share {n} error=unhandled"));
    has(&out, "Agents can’t be opened");
    t.send("!press 0 ask button=ok");
    // What isn't saved is saved first.
    t.send("!input 0 text-0-0 value=Auf");
    t.act("hand-over");
    let out = t.send("!press 1 ask button=save");
    has(&out, "apps:byo-agents");
    has(&t.read("de/app.po"), "msgstr \"Auf\"");
}

#[test]
fn with_little_space() {
    let mut t = Test::german("narrow");
    let out = t.send("!resize 0 body width=390 height=800");
    has(&out, "+toolbar-space space");
    has(&t.send("!back 0 nav"), "");
    assert!(t.app.has_side);
    let out = t.send("!select 0 list selected=1 current=1");
    has(&out, "showing=content");
    has(&out, "title=\"2 of 4\"");
}

#[test]
fn from_right_to_left() {
    let mut t = Test::new("hebrew");
    std::fs::create_dir(t.folder.join("he")).unwrap();
    let path = t.file("he/a.po", "msgid \"Open\"\nmsgstr \"פתיחה\"\n");
    let out = t.open(&path);
    has(&out, "dir-rtl");
    has(&out, "lang=he");
}

#[test]
fn places_of_languages() {
    let of = |path: &str| doc::language_of(Path::new(path));
    assert_eq!(of("/a/pt_BR/app.po").as_deref(), Some("pt-BR"));
    assert_eq!(
        of("/a/zh-Hans/LC_MESSAGES/app.po").as_deref(),
        Some("zh-Hans")
    );
    assert_eq!(of("/a/po/de.po").as_deref(), Some("de"));
    assert_eq!(of("/a/app.fr.po").as_deref(), Some("fr"));
    assert_eq!(of("/a/po/notes.po"), None);
}

#[test]
fn all_keys_are_different() {
    let all = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
    let all: Vec<_> = all
        .map(|(.., keys)| keys)
        .filter(|k| !k.is_empty())
        .collect();
    let different: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(all.len(), different.len());
}
