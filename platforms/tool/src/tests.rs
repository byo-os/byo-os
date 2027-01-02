use std::path::{Path, PathBuf};

use byo_kit::localized::HOST_WORDS;

use crate::apps::App;
use crate::build::Look;
use crate::packages::Packages;
use crate::platforms::{Gradle, Part, Platform};
use crate::session::{self, System};
use crate::words::{self, Words};
use crate::{Workspace, bundle, check, data, doctor, icon, linked, serve};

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

/// Otherwise, one only hears of it after the others were built.
#[test]
fn what_github_builds_for_phones_is_ready() {
    let all = all();
    let workflow = std::fs::read_to_string(root().join(".github/workflows/platforms.yml")).unwrap();
    let list = |name: &str| {
        let line = workflow.lines().find_map(|l| l.trim().strip_prefix(name));
        line.unwrap()
            .split_whitespace()
            .map(|app| all.app(app).unwrap())
    };
    let apps: Vec<&App> = list("APPS:").chain(list("PHONE:")).collect();
    for platform in ["ios", "android"] {
        let unready = linked::unready(&all, all.platform(platform).unwrap(), apps.iter().copied());
        let unready: Vec<_> = unready
            .unwrap()
            .into_iter()
            .map(|(a, p)| (&a.folder, p))
            .collect();
        assert_eq!(unready, [], "{platform}");
    }
}

/// The engine only runs on Linux and macOS, and phones have one of their own.
#[test]
fn websites_need_an_engine() {
    let all = all();
    for (platform, is_there) in [
        ("gtk", true),
        ("macos", true),
        ("ios", true),
        ("android", true),
        ("web", false),
        ("win32", false),
        ("winui", false),
    ] {
        let found = process(&session(&all, platform, "help"), "webview").is_some();
        assert_eq!(found, is_there, "{platform}");
    }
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
    let background = "<key>UIBackgroundModes</key>\n<array>\n<string>audio</string>";
    assert!(!info.contains(background));
    let info = bundle::info(ios, all.app("podcasts").unwrap(), "byo-podcasts");
    assert!(info.contains(background), "{info}");
}

#[test]
fn apps_have_names_in_other_languages() {
    let all = all();
    let files = bundle::names(&root(), all.app("notes").unwrap());
    let of = |language: &str| {
        let file = format!("{language}.lproj/InfoPlist.strings");
        let found = files.iter().find(|(name, _)| *name == file);
        found.map(|(_, text)| &**text)
    };
    let german = "CFBundleDisplayName = \"Notizen\";\nCFBundleName = \"Notizen\";\n";
    assert_eq!(of("de"), Some(german));
    assert!(of("en").unwrap().contains("\"Notes\""));
    assert!(of("zh-Hans").is_some());

    // What is in Swift asks for these, and everyone has all of them.
    let swift = std::fs::read_to_string(root().join("platforms/apple/Engine/Words.swift")).unwrap();
    assert_eq!(swift.matches("(localized:").count(), HOST_WORDS.len());
    for word in HOST_WORDS {
        assert!(swift.contains(&format!("localized: \"{word}\"")), "{word}");
    }
    let files = bundle::words(&root());
    let german = files
        .iter()
        .find(|(name, _)| name == "de.lproj/Localizable.strings");
    assert_eq!(german.unwrap().1.lines().count(), HOST_WORDS.len());
}

#[test]
fn a_mac_knows_what_an_app_opens() {
    let all = all();
    let app = all.app("notes").unwrap();
    let info = bundle::info(all.platform("macos").unwrap(), app, "start");
    assert!(info.contains("<key>CFBundleTypeMIMETypes</key>\n<array>\n<string>text/markdown"));
    assert!(info.contains("<key>CFBundleURLSchemes</key>\n<array>\n<string>byo-notes</string>"));
    // Nobody would tell the app there.
    let info = bundle::info(all.platform("ios").unwrap(), app, "byo-notes");
    assert!(!info.contains("CFBundleDocumentTypes"));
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
    // That folder is there as a whole, so nothing else can be put into it. It isn't a language.
    let is_inside = |to: &str| to.starts_with("byo-os/assets/locale/names/");
    assert!(!files.iter().any(|(_, t)| is_inside(t)));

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

/// A new folder for a test
fn empty_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("byo-native-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

/// The commands of `run` that pass arguments on
fn start(platform: &Platform, arguments: &[&str]) -> Vec<Vec<String>> {
    let arguments = strings(arguments);
    let mut words = Words::default();
    words.add("id", "org.byo.Notes");
    words.add("sdk", "/sdk");
    words.add("args-list", words::list(&arguments).unwrap());
    let lines = platform.start.iter();
    let lines = lines.filter(|l| words::takes_arguments(l));
    lines.map(|l| words.command(l, &arguments)).collect()
}

#[test]
fn arguments_get_to_phones() {
    let all = all();
    let android = all.platform("android").unwrap();
    let line = [
        "/sdk/platform-tools/adb",
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        "org.byo.Notes/org.byo.host.MainActivity",
    ];
    assert_eq!(start(android, &[]), [strings(&line)]);
    let found = start(android, &["/lists", "a, $b"]);
    assert_eq!(found[0][..7], strings(&line));
    assert_eq!(found[0][7..9], ["--esa", "args"]);
    // A shell on the phone reads it again.
    assert_eq!(shlex::split(&found[0][9]).unwrap(), ["/lists,a\\, $b"]);
    let ios = all.platform("ios").unwrap();
    let found = start(ios, &["/lists", "a b"]);
    assert_eq!(found[0][4..], ["org.byo.Notes", "/lists", "a b"]);
    let one = [Part::Word("x".into())];
    assert!(!words::takes_arguments(&one));
}

#[test]
fn a_manifest_says_what_the_app_opens() {
    let all = all();
    let android = all.platform("android").unwrap();
    let manifest = |app: &App, icon| {
        let services = all.common.services(app, &[]);
        bundle::manifest(android, app, all.common.uses(app, &services), icon).unwrap()
    };
    let text = manifest(all.app("notes").unwrap(), true);
    assert!(text.contains("android:label=\"@string/app_name\""));
    assert!(text.contains("android:icon=\"@mipmap/app_icon\""));
    assert!(text.contains("<data android:mimeType=\"text/markdown\" />"));
    assert!(text.contains("<data android:scheme=\"byo-notes\" />"));
    assert!(text.contains("android.intent.category.BROWSABLE"));
    assert!(text.contains("android.intent.action.SEND_MULTIPLE"));
    // Once, although links are text, too
    assert_eq!(text.matches("text/plain").count(), 1);
    assert!(!text.contains("uri-list") && !text.contains("uses-permission"));

    // Nothing more than it needs
    let text = manifest(all.app("calculator").unwrap(), false);
    assert!(!text.contains("intent-filter") && !text.contains("android:icon"));
    let text = manifest(all.app("camera").unwrap(), true);
    assert_eq!(text.matches("uses-permission").count(), 2);
    assert!(text.contains("android.permission.RECORD_AUDIO"));
    // Only its service for maps makes use of that.
    let text = manifest(all.app("gallery").unwrap(), false);
    assert_eq!(text.matches("uses-permission").count(), 1);
    assert!(text.contains("android.permission.INTERNET"));
}

#[test]
fn names_on_android() {
    let mut app = crate::apps::read_all(&root()).unwrap().remove(0);
    let of = |app: &App, folder: &str| {
        let files = bundle::names_for_android(&root(), app);
        let file = format!("res/{folder}/strings.xml");
        let found = files.into_iter().find(|(name, _)| *name == file);
        found.unwrap_or_else(|| panic!("{file}")).1
    };
    let all = all();
    let notes = all.app("notes").unwrap();
    assert!(of(notes, "values").contains(">Notes<"));
    assert!(of(notes, "values-b+de").contains(">Notizen<"));
    for folder in [
        "values-b+zh+Hans",
        "values-b+es+419",
        "values-iw",
        "values-in",
    ] {
        of(notes, folder);
    }
    app.name = "@A & \"B's\"".into();
    assert!(of(&app, "values").contains(">\\@A &amp; \\&quot;B\\'s\\&quot;<"));
}

#[test]
fn a_project_for_gradle() {
    let all = all();
    let android = all.platform("android").unwrap();
    let app = all.app("notes").unwrap();
    let files = bundle::project(&all.root, android, app, "x86_64").unwrap();
    let text = |name: &str| &files.iter().find(|(n, _)| *n == name).unwrap().1;
    assert!(text("settings.gradle.kts").contains("platforms/android/host\")"));
    let build = text("build.gradle.kts");
    assert!(build.contains("alias(libs.plugins.android.application) apply false"));
    let own = text("app/build.gradle.kts");
    assert!(own.contains("applicationId = \"org.byo.Notes\""));
    assert!(own.contains("abiFilters += \"x86_64\""));
    // Passwords are only ever read by Gradle itself.
    assert!(own.contains("storePassword = System.getenv(\"BYO_ANDROID_KEYSTORE_PASSWORD\")"));
    let wrapper = text("gradle/wrapper/gradle-wrapper.properties");
    let Gradle { version, sum, .. } = android.gradle.as_ref().unwrap();
    assert!(wrapper.contains(&format!("gradle-{version}-bin.zip\n")));
    assert!(wrapper.contains(&format!("distributionSha256Sum={sum}\n")));

    let mut app = crate::apps::read_all(&root()).unwrap().remove(0);
    app.id = "org.by-o.Notes".into();
    assert!(bundle::project(&all.root, android, &app, "x86_64").is_err());
}

/// What `doctor` looks for is what Gradle is told to use.
#[test]
fn versions_for_android_are_the_same() {
    let all = all();
    let android = all.platform("android").unwrap();
    let file = &android.gradle.as_ref().unwrap().versions;
    let catalog: toml::Table = crate::parse(&all.root.join(file)).unwrap();
    let version = |name: &str| catalog["versions"][name].as_str().unwrap();
    let (major, minor) = (version("compile-sdk"), version("compile-sdk-minor"));
    for folder in [
        format!("{{sdk}}/platforms/android-{major}.{minor}"),
        format!("{{sdk}}/build-tools/{}", version("build-tools")),
        format!("{{sdk}}/ndk/{}", version("ndk")),
    ] {
        let mut all = android.requires.iter();
        assert!(all.any(|r| r.folder.as_ref() == Some(&folder)), "{folder}");
    }
    let llvm = android.folder.iter().find(|f| f.name == "llvm").unwrap();
    assert!(llvm.usual[0].contains(version("ndk")));
    let end = format!("android{}-clang", version("min-sdk"));
    let linkers = android.env.iter().filter(|(k, _)| k.ends_with("_LINKER"));
    assert!(linkers.clone().count() == 2 && linkers.clone().all(|(_, v)| v.ends_with(&end)));
}

#[test]
fn newer_versions_have_larger_numbers() {
    let all = ["0.0.0", "0.1.0", "0.1.1-beta", "0.2.0", "1.0.0", "1.10.3"];
    let numbers = all.map(bundle::number_of);
    assert_eq!(numbers[1], 1000);
    assert!(numbers[0] > 0 && numbers.is_sorted_by(|a, b| a < b));
}

#[test]
fn folders_are_found_and_stand_for_something() {
    let folder = empty_folder("folders");
    let bin = folder.join("sdk/ndk/linux-x86_64/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let mut platform = crate::platforms::read_all(&root()).unwrap().remove(0);
    let sdk = folder.join("sdk").display().to_string();
    platform.folder = toml::from_str::<std::collections::BTreeMap<String, _>>(&format!(
        "folder = [{{ name = \"sdk\", usual = [\"/nothing/there\", {sdk:?}] }}, \
         {{ name = \"llvm\", usual = [\"{{sdk}}/ndk/*/bin\"] }}, \
         {{ name = \"other\", variables = [\"BYO_NATIVE_NOTHING\"], usual = [\"/nothing/there\"] }}]"
    ))
    .unwrap()
    .remove("folder")
    .unwrap();
    platform.requires = ["{llvm}", "{sdk}/tools", "{other}"]
        .iter()
        .map(|f| {
            let get = "get = { any = \"run {other}/get\" }";
            toml::from_str(&format!("name = {f:?}\nfolder = {f:?}\n{get}")).unwrap()
        })
        .collect();
    platform.builds_on = vec![std::env::consts::OS.to_owned()];
    let words = Words::of(&platform, None);
    assert_eq!(
        words.fill("{llvm}/clang"),
        format!("{}/clang", bin.display())
    );
    let missing = doctor::missing(&platform, None);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        missing,
        [
            "{sdk}/tools: run $BYO_NATIVE_NOTHING/get",
            "{other}: run $BYO_NATIVE_NOTHING/get"
        ]
    );
}

#[test]
fn a_library_is_loaded_instead_of_started() {
    let all = all();
    let packages = Packages::read(&all.root).unwrap();
    let app = all.app("calculator").unwrap();
    let folder = empty_folder("linked");
    for name in ["ios", "android"] {
        let platform = all.platform(name).unwrap();
        // The code for it may not be there yet.
        if packages
            .find(platform.host.package.as_ref().unwrap())
            .is_err()
        {
            continue;
        }
        let parts = linked::Parts {
            root: &all.root,
            packages: &packages,
            platform,
            app,
            daemons: &[],
            session: "a = \"b\"",
            look: Look::Native,
        };
        let folder = folder.join(name);
        linked::write(&parts, &folder).unwrap();
        let manifest: toml::Table = crate::parse(&folder.join("Cargo.toml")).unwrap();
        let library = crate::read(&folder.join("src/lib.rs"));
        if name == "ios" {
            assert!(!manifest.contains_key("lib") && library.is_err());
            continue;
        }
        assert_eq!(manifest["lib"]["crate-type"][0].as_str(), Some("cdylib"));
        assert_eq!(
            format!("lib{}.so", manifest["lib"]["name"].as_str().unwrap()),
            linked::LIBRARY
        );
        assert!(
            library
                .unwrap()
                .contains("byo_host_android::loaded(vm.cast(), SESSION, PROGRAMS, \"native\")")
        );
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_list_changes_with_what_is_in_it() {
    let folder = empty_folder("list");
    std::fs::create_dir(folder.join("b")).unwrap();
    std::fs::write(folder.join("b/c.txt"), "1").unwrap();
    std::fs::write(folder.join("a"), "2").unwrap();
    let first = bundle::list(&folder).unwrap();
    std::fs::write(folder.join("a"), "3").unwrap();
    let second = bundle::list(&folder).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let (hash, files) = first.split_once('\n').unwrap();
    assert_eq!((hash.len(), files), (64, "a\nb/c.txt\n"));
    assert_ne!(hash, second.split_once('\n').unwrap().0);
}

/// Only where `assets/nudge/fetch.sh` has got the pictures
#[test]
fn icons_for_android() {
    let all = all();
    let folder = empty_folder("icons");
    for name in ["notes", "gallery", "calculator"] {
        let to = folder.join(name);
        if icon::write_adaptive(&all.root, all.app(name).unwrap(), &to).unwrap() {
            let icon = crate::read(&to.join("mipmap-anydpi/app_icon.xml")).unwrap();
            assert!(icon.contains("@mipmap/app_picture"));
            assert!(to.join("mipmap-xxxhdpi/app_picture.png").is_file());
            let has_symbol = to.join("drawable/app_symbol.xml").is_file();
            assert_eq!(icon.contains("monochrome"), has_symbol);
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
