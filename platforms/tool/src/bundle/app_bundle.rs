//! `Notes.app`, for macOS and iOS.
//!
//! On a Mac, its `Info.plist` says which files and addresses it opens. The host for iOS doesn't pass them on yet.

use std::path::Path;

use toml::{Table, Value};

use super::{Made, Place, script, write_program};
use crate::Result;
use crate::apps::{App, Names};
use crate::platforms::{Platform, Programs};

const HEAD: &str = "\
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">
<plist version=\"1.0\">
";

/// If programs are processes, it is one for a Mac, with a folder for them. Those of iOS have everything next to the only one.
pub fn place(folder: &Path, app: &App, has_many: bool) -> Place {
    let bundle = folder.join(format!("{}.app", app.name));
    let inner = if has_many {
        bundle.join("Contents")
    } else {
        bundle.clone()
    };
    let programs = if has_many {
        inner.join("MacOS")
    } else {
        inner.clone()
    };
    Place {
        share: inner.join("share"),
        config: inner,
        programs,
        bundle,
        source: None,
    }
}

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;")
}

/// As XML. There are no dates in there.
fn write(value: &Value, out: &mut String) {
    match value {
        Value::Boolean(is_on) => out.push_str(if *is_on { "<true/>\n" } else { "<false/>\n" }),
        Value::Integer(n) => out.push_str(&format!("<integer>{n}</integer>\n")),
        Value::Float(n) => out.push_str(&format!("<real>{n}</real>\n")),
        Value::String(text) => out.push_str(&format!("<string>{}</string>\n", escape(text))),
        Value::Datetime(date) => out.push_str(&format!("<date>{date}</date>\n")),
        Value::Array(all) => {
            out.push_str("<array>\n");
            all.iter().for_each(|v| write(v, out));
            out.push_str("</array>\n");
        }
        Value::Table(all) => {
            out.push_str("<dict>\n");
            for (key, value) in all {
                out.push_str(&format!("<key>{}</key>\n", escape(key)));
                write(value, out);
            }
            out.push_str("</dict>\n");
        }
    }
}

/// What Finder and others can open with the app. It is never what they choose by themselves while there is something else.
fn add_opened(app: &App, all: &mut Table) {
    let list = |names: &[String]| Value::Array(names.iter().cloned().map(Value::from).collect());
    if !app.types.is_empty() {
        let files = Table::from_iter([
            ("CFBundleTypeName".into(), "Document".into()),
            ("CFBundleTypeRole".into(), "Editor".into()),
            ("LSHandlerRank".into(), "Alternate".into()),
            ("CFBundleTypeMIMETypes".to_owned(), list(&app.types)),
        ]);
        all.insert("CFBundleDocumentTypes".into(), vec![files].into());
    }
    if !app.schemes.is_empty() {
        let links = Table::from_iter([
            ("CFBundleURLName".into(), app.id.clone().into()),
            ("CFBundleTypeRole".into(), "Viewer".into()),
            ("LSHandlerRank".into(), "Alternate".into()),
            ("CFBundleURLSchemes".to_owned(), list(&app.schemes)),
        ]);
        all.insert("CFBundleURLTypes".into(), vec![links].into());
    }
}

/// What the app is translated to. Without it, menus, panels and so on of the system are in English.
fn languages(translations: &Path) -> Vec<Value> {
    let all = std::fs::read_dir(translations);
    let all = all.into_iter().flatten().flatten();
    let translated = all.filter(|f| f.path().join("common.po").is_file());
    let mut names: Vec<_> = translated
        .filter_map(|f| f.file_name().into_string().ok())
        .chain(["en".to_owned()])
        .collect();
    names.sort();
    names.into_iter().map(Value::from).collect()
}

pub fn info(platform: &Platform, app: &App, executable: &str, translations: &Path) -> String {
    let mut all = Table::new();
    all.insert(
        "CFBundleLocalizations".into(),
        languages(translations).into(),
    );
    let own = [
        ("CFBundleDevelopmentRegion", "en"),
        ("CFBundleDisplayName", app.name.as_str()),
        ("CFBundleExecutable", executable),
        ("CFBundleIdentifier", app.id.as_str()),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", app.name.as_str()),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", env!("CARGO_PKG_VERSION")),
        ("CFBundleVersion", env!("CARGO_PKG_VERSION")),
    ];
    for (key, value) in own {
        all.insert(key.into(), value.into());
    }
    for (need, key) in &platform.reasons {
        if let Some(reason) = app.reasons.get(need) {
            all.insert(key.clone(), reason.clone().into());
        }
    }
    if platform.programs == Programs::Processes {
        add_opened(app, &mut all);
    }
    all.extend(platform.info.clone());
    let mut text = HEAD.to_owned();
    write(&Value::Table(all), &mut text);
    text.push_str("</plist>\n");
    text
}

/// What the app is called in other languages, which is in a file for each. The system reads them before it starts.
pub fn names(root: &Path, app: &App) -> Vec<(String, String)> {
    let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let file = |language: &str, name: &str| {
        let name = quoted(name);
        let lines =
            ["CFBundleDisplayName", "CFBundleName"].map(|key| format!("{key} = \"{name}\";\n"));
        (
            format!("{language}.lproj/InfoPlist.strings"),
            lines.concat(),
        )
    };
    let all = Names::all(root);
    let translated = all.iter().map(|names| {
        let name = names
            .find(&app.name)
            .filter(|n| !n.contains(char::is_control));
        file(&names.language, name.unwrap_or(&app.name))
    });
    translated.chain([file("en", &app.name)]).collect()
}

pub fn finish(made: &Made) -> Result<String> {
    let &Made {
        root,
        platform,
        place,
        app,
        ..
    } = made;
    let mut start = app.program.clone();
    if platform.programs == Programs::Processes {
        // Next to the programs, as the one in there is the app itself.
        start = "start".into();
        let script = script("/..", "", "/../system.toml");
        write_program(&place.programs.join(&start), &script)?;
    }
    let translations = place.share.join("byo-os/assets/locale");
    let info = info(platform, app, &start, &translations);
    crate::write(&place.config.join("Info.plist"), info)?;
    // On iOS, there is no folder for resources.
    let resources = match platform.programs {
        Programs::Processes => place.config.join("Resources"),
        Programs::Threads => place.config.clone(),
    };
    for (file, text) in names(root, app) {
        crate::write(&resources.join(file), text)?;
    }
    Ok(format!("{}.app", app.name))
}
