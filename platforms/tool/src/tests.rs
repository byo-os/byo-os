use std::path::{Path, PathBuf};

use crate::apps::App;
use crate::build::Look;
use crate::packages::Packages;
use crate::platforms::Platform;
use crate::session::{self, System};
use crate::{Workspace, bundle, check, data, serve};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn all() -> Workspace {
    Workspace::read(&root()).unwrap()
}

fn lacks<'a>(platform: &'a Platform, app: &'a App) -> Vec<&'a str> {
    platform.lacks_for(app).iter().map(|l| l.need).collect()
}

/// The configuration, as the orchestrator reads it
fn session(all: &Workspace, platform: &str, app: &str) -> toml::Table {
    let (platform, app) = (all.platform(platform).unwrap(), all.app(app).unwrap());
    let system = System::read(&all.root).unwrap();
    let services = all.common.services(app, &platform.without);
    session::make(&system, &all.common, platform, app, &services, Look::Native)
}

fn process<'a>(session: &'a toml::Table, name: &str) -> Option<&'a toml::Value> {
    let mut all = session["process"].as_array().unwrap().iter();
    all.find(|p| p["name"].as_str() == Some(name))
}

/// Also that all `.desktop` files are as in `app.toml`. If not, `byo-native entries` writes them.
#[test]
fn there_are_no_mistakes() {
    let mistakes = check::find(&all()).unwrap();
    assert!(mistakes.is_empty(), "{}", mistakes.join("\n"));
}

#[test]
fn an_app_is_only_where_it_can_work() {
    let all = all();
    let ios = all.platform("ios").unwrap();
    assert_eq!(
        lacks(ios, all.app("task-manager").unwrap()),
        ["other-programs"]
    );
    assert!(lacks(ios, all.app("notes").unwrap()).is_empty());
    let gtk = all.platform("gtk").unwrap();
    assert!(lacks(gtk, all.app("task-manager").unwrap()).is_empty());
    // By the folder, the program or the ID
    assert_eq!(all.app("org.byo.Notes").unwrap().program, "byo-notes");
    assert!(all.app("byo-launcher").unwrap().part_of.is_some());
    assert!(all.app("nothing").is_err());
}

#[test]
fn a_session_has_what_the_app_needs() {
    let all = all();
    let session = session(&all, "gtk", "notes");
    let names = session["process"].as_array().unwrap().iter();
    let names: Vec<&str> = names.map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names.first(), Some(&"compositor"));
    assert_eq!(names.last(), Some(&"app-byo-notes"));
    // One that every app has, one of its own, and one that this one needs
    for name in ["controls", "files", "preview"] {
        assert_eq!(names.iter().filter(|n| **n == name).count(), 1, "{name}");
    }
    assert!(!names.contains(&"wayland"));

    let host = process(&session, "compositor").unwrap();
    assert_eq!(host["command"].as_str(), Some("byo-host-gtk"));
    assert_eq!(host["env"]["BYO_LOOK"].as_str(), Some("native"));
    let windows = process(&session, "windows").unwrap();
    assert_eq!(windows["command"].as_str(), Some("byo-windows"));
    let args = windows["args"].as_array().unwrap();
    assert!(args.iter().any(|a| a.as_str() == Some("--alone")));
    // The same rules as in the desktop
    let rules = process(&session, "controls").unwrap()["rules"]
        .as_array()
        .unwrap();
    assert!(rules[0].as_str().unwrap().starts_with("allow claim "));
}

#[test]
fn the_orchestrator_understands_all_sessions() {
    let all = all();
    for platform in &all.platforms {
        for app in all.apps.iter().filter(|a| a.part_of.is_none()) {
            let text = session(&all, &platform.name, &app.folder).to_string();
            let config = byo_orchestrator::config::Config::parse(&text);
            assert!(config.is_ok(), "{} on {}", app.folder, platform.name);
        }
    }
}

#[test]
fn arguments_are_for_the_app() {
    let all = all();
    let text = session(&all, "gtk", "notes").to_string();
    let mut config = byo_orchestrator::config::Config::parse(&text).unwrap();
    config.pass_arguments(vec!["--settings".to_owned()]);
    let own = config.process.iter().find(|p| p.name == "app-byo-notes");
    assert_eq!(own.unwrap().args, ["--settings"]);
}

#[test]
fn commands_of_cargo_become_programs() {
    let system = System::read(&root()).unwrap();
    let packages = Packages::read(&root()).unwrap();
    for daemon in &system.daemons {
        assert_ne!(daemon.program, "cargo");
        let package = packages.find(&daemon.package).unwrap();
        assert!(
            package.programs.contains(&daemon.program),
            "{}",
            daemon.name
        );
    }
}

#[test]
fn an_app_bundle_says_what_it_is() {
    let all = all();
    let (ios, app) = (all.platform("ios").unwrap(), all.app("camera").unwrap());
    let info = bundle::info(ios, app, "byo-camera");
    assert!(info.contains("<key>CFBundleIdentifier</key>\n<string>org.byo.Camera</string>"));
    assert!(info.contains("<key>NSCameraUsageDescription</key>\n<string>To take"));
    assert!(info.contains("<key>LSRequiresIPhoneOS</key>\n<true/>"));
}

#[test]
fn a_star_is_the_same_name_in_both() {
    let found = data::matching(&root(), "apps/*/app.toml", "of/*.toml");
    let notes = found.iter().find(|(_, to)| to == "of/notes.toml");
    assert!(notes.unwrap().0.ends_with("apps/notes/app.toml"));
    assert!(data::matching(&root(), "apps/nothing", "x").is_empty());
}

#[test]
fn only_files_in_the_folder_are_served() {
    let folder = root().join("platforms");
    assert!(serve::file_for(&folder, "/platforms.toml?x").is_some());
    assert!(serve::file_for(&folder, "/platforms%2Etoml").is_some());
    for address in [
        "/../Cargo.toml",
        "/%2e%2e/Cargo.toml",
        "/tool",
        "platforms.toml",
        "/%zz",
    ] {
        assert!(serve::file_for(&folder, address).is_none(), "{address}");
    }
}

#[test]
fn what_code_makes_is_found() {
    let code = "out.put(\n    \"web-view\",\n);\n// put(\"share\"\n#[cfg(test)]\nmod tests {\nput(\"icon\")}";
    let code = check::simplify(code);
    assert!(check::makes(&code, "web-view"));
    assert!(!check::makes(&code, "share") && !check::makes(&code, "icon"));
}

#[test]
fn translations_come_along() {
    let parts = Packages::read(&root()).unwrap();
    let parts = parts.parts(["byo-notes".to_owned()]).unwrap();
    assert!(parts.contains("byo-notes") && parts.contains("byo-kit"));
    assert!(!parts.contains("byo-compositor"));
    let files = crate::data::translations(&root(), &parts);
    let has = |to: &str| files.iter().any(|(_, t)| t == to);
    assert!(has("byo-os/assets/locale/ja/common.po") && has("byo-os/assets/locale/names"));

    let all = all();
    let notes = all.apps.iter().find(|a| a.program == "byo-notes").unwrap();
    let entry = notes.translated_entry(&root());
    assert!(entry.contains("\nName=Notes\n") && entry.contains("\nName[ja]="));
}

#[cfg(unix)]
#[test]
fn links_are_only_written_down() {
    use std::os::unix::fs::symlink;
    let folder = std::env::temp_dir().join(format!("byo-native-links-{}", std::process::id()));
    let from = folder.join("from");
    std::fs::create_dir_all(from.join("actions")).unwrap();
    std::fs::create_dir(from.join("pictures")).unwrap();
    std::fs::write(from.join("pictures/a.png"), "a").unwrap();
    std::fs::write(folder.join("other"), "o").unwrap();
    symlink("../pictures/a.png", from.join("actions/b.png")).unwrap();
    // Via another one, and out of the folder
    symlink("b.png", from.join("actions/c.png")).unwrap();
    symlink("../../other", from.join("actions/other")).unwrap();
    let to = folder.join("to");
    data::put(&from, &to, data::Way::Copy).unwrap();
    let links = std::fs::read_to_string(to.join("actions").join(data::LINKS)).unwrap();
    let other = std::fs::read_to_string(to.join("actions/other")).unwrap();
    let is_there = to.join("actions/b.png").exists();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        links,
        "b.png\t../pictures/a.png\nc.png\t../pictures/a.png\n"
    );
    assert_eq!(other, "o");
    assert!(!is_there);
}
