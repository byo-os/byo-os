//! `Notes.app`, for macOS and iOS.
//!
//! Its `Info.plist` doesn't say which files and addresses it opens, as no host passes them on yet. It has no icon either, as that would have
//! to be made for each app.

use std::path::Path;

use toml::{Table, Value};

use super::{Place, script, write_program};
use crate::Result;
use crate::apps::App;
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

pub fn info(platform: &Platform, app: &App, executable: &str) -> String {
    let mut all = Table::new();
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
    all.extend(platform.info.clone());
    let mut text = HEAD.to_owned();
    write(&Value::Table(all), &mut text);
    text.push_str("</plist>\n");
    text
}

pub fn finish(platform: &Platform, place: &Place, app: &App) -> Result<String> {
    let mut start = app.program.clone();
    if platform.programs == Programs::Processes {
        // Next to the programs, as the one in there is the app itself.
        start = "start".into();
        let script = script("/..", "", "/../system.toml");
        write_program(&place.programs.join(&start), &script)?;
    }
    let info = info(platform, app, &start);
    crate::write(&place.config.join("Info.plist"), info)?;
    Ok(format!("{}.app", app.name))
}
