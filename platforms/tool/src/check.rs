//! `byo-native check`: mistakes in what is written about apps and platforms.

use std::path::Path;

use crate::apps::{App, FILE, folders, name_of};
use crate::packages::Packages;
use crate::platforms::{Kind, Platform};
use crate::session::System;
use crate::{Result, Workspace};

/// How our programs make an object, before its type. Those that helpers of the kit make, such as `share::ask`, aren't found.
const MAKES: [&str; 4] = ["put(\"", "put_with(\"", "upsert(\"", "Part::new(\""];

/// The types that a daemon expands, by its name. Patterns such as `color-*` are left out, as words like that are used for other things.
fn claims(system: &System) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    for daemon in &system.daemons {
        for rule in daemon.rules() {
            let types = rule.strip_prefix("allow claim ").unwrap_or_default();
            let types = types.split(',').map(str::trim);
            let types = types.filter(|t| !t.is_empty() && !t.contains('*'));
            found.extend(types.map(|t| (t, daemon.name.as_str())));
        }
    }
    found
}

/// Whether code makes objects of a type
pub fn makes(code: &str, kind: &str) -> bool {
    MAKES
        .iter()
        .any(|start| code.contains(&format!("{start}{kind}\"")))
}

/// What a file does, without tests, comments, and lines that end after a parenthesis
pub fn simplify(code: &str) -> String {
    let code = code.split("#[cfg(test)]\nmod tests {").next();
    let lines = code.unwrap_or_default().lines().map(str::trim);
    let mut all = String::new();
    for line in lines.filter(|l| !l.starts_with("//")) {
        all.push_str(line);
        if !line.ends_with('(') {
            all.push('\n');
        }
    }
    all
}

fn read_code(folder: &Path, all: &mut String) -> Result<()> {
    for file in folders(folder)? {
        let name = name_of(&file);
        if file.is_dir() {
            read_code(&file, all)?;
        } else if name.ends_with(".rs") && !name.contains("test") {
            all.push_str(&simplify(&crate::read(&file)?));
        }
    }
    Ok(())
}

fn in_app(all: &Workspace, system: &System, packages: &Packages, app: &App) -> Result<Vec<String>> {
    let mut found = app.mistakes();
    let folder = all.root.join("apps").join(&app.folder);
    match packages.find(&app.program) {
        Ok(package) if package.programs.contains(&app.program) => {}
        Ok(_) => found.push(format!(
            "the crate {} has no program of that name",
            app.program
        )),
        Err(e) => found.push(e),
    }
    for service in &app.services {
        if system.daemon(service).is_err() {
            found.push(format!("there is no service “{service}”"));
        } else if all.common.every.contains(service) {
            found.push(format!(
                "every app has the service “{service}”, so it isn’t needed there"
            ));
        }
    }
    for need in app.needs.iter().chain(app.reasons.keys()) {
        if !all.common.needs.contains_key(need) {
            found.push(format!("“{need}” isn’t in platforms/platforms.toml"));
        }
    }
    for need in app.needs.iter().filter(|n| all.common.asks.contains(n)) {
        if !app.reasons.contains_key(need) {
            found.push(format!("“reasons” has to say what it wants the {need} for"));
        }
    }
    for name in &app.data {
        let is_known = (all.common.data.iter()).any(|d| d.used_for.as_ref() == Some(name));
        if !is_known {
            found.push(format!(
                "there is no data “{name}” in platforms/platforms.toml"
            ));
        }
    }

    let services = all.common.services(app, &[]);
    let mut code = String::new();
    read_code(&folder.join("src"), &mut code)?;
    for (kind, daemon) in claims(system) {
        if !services.iter().any(|s| s == daemon) && makes(&code, kind) {
            found.push(format!(
                "it makes a “{kind}”, so it needs the service “{daemon}”"
            ));
        }
    }

    for file in folders(&folder)?.iter().map(|f| name_of(f)) {
        let is_other = file.ends_with(".desktop") && !(app.entry && file == app.entry_name());
        if is_other {
            found.push(format!("{file} doesn’t belong there"));
        }
    }
    if app.entry {
        let entry = std::fs::read_to_string(folder.join(app.entry_name()));
        if entry.is_ok_and(|e| e.replace("\r\n", "\n") == app.entry()) {
            return Ok(found);
        }
        let name = app.entry_name();
        found.push(format!(
            "{name} is different. “byo-native entries” writes it again."
        ));
    }
    Ok(found)
}

fn in_platform(all: &Workspace, system: &System, platform: &Platform) -> Vec<String> {
    let mut found = Vec::new();
    for need in all.common.needs.keys() {
        let has = platform.provides.contains(need);
        if has == platform.lacks.contains_key(need) {
            found.push(format!(
                "“{need}” has to be either in “provides” or in “lacks”"
            ));
        }
    }
    let named = platform.provides.iter().chain(platform.lacks.keys());
    let asked = platform.reasons.keys().chain(platform.permissions.keys());
    let asked = asked.chain(platform.info_with.keys());
    for need in named.chain(asked) {
        if !all.common.needs.contains_key(need) {
            found.push(format!("“{need}” isn’t in platforms/platforms.toml"));
        }
    }
    for service in &platform.without {
        if system.daemon(service).is_err() {
            found.push(format!("there is no service “{service}”"));
        }
    }
    if platform.looks.is_empty() {
        found.push("it has no looks".to_owned());
    }
    if (platform.bundle == Kind::Apk) != platform.gradle.is_some() {
        found.push("an APK needs “[gradle]”, and nothing else has it".to_owned());
    }
    for one in &platform.requires {
        let kinds = [&one.program, &one.library, &one.target, &one.folder];
        if kinds.iter().filter(|k| k.is_some()).count() != 1 {
            let name = &one.name;
            found.push(format!(
                "“{name}” has to be one of a program, a library, a target or a folder"
            ));
        }
    }
    found
}

fn in_common(all: &Workspace, system: &System) -> Vec<String> {
    let common = &all.common;
    let with = common
        .with
        .iter()
        .flat_map(|(name, more)| more.iter().chain([name]));
    let data = common.data.iter().filter_map(|d| d.service.as_ref());
    let named = common.every.iter().chain(with).chain(common.args.keys());
    let unknown = named.chain(data).filter(|s| system.daemon(s).is_err());
    let mut found: Vec<String> = unknown
        .map(|s| format!("there is no service “{s}”"))
        .collect();
    let unknown = common
        .asks
        .iter()
        .filter(|a| !common.needs.contains_key(*a));
    found.extend(unknown.map(|a| format!("“{a}” in “asks” isn’t in “needs”")));
    let used = common.uses.values().flatten();
    let unknown = used.filter(|a| !common.needs.contains_key(*a));
    found.extend(unknown.map(|a| format!("“{a}” in “uses” isn’t in “needs”")));
    found
}

/// A line for each mistake
pub fn find(all: &Workspace) -> Result<Vec<String>> {
    let system = System::read(&all.root)?;
    let packages = Packages::read(&all.root)?;
    let mut found = Vec::new();
    let mut add = |place: String, mistakes: Vec<String>| {
        found.extend(mistakes.iter().map(|m| format!("{place}: {m}")));
    };
    add(crate::common::FILE.into(), in_common(all, &system));
    for folder in folders(&all.root.join("apps"))? {
        if folder.join("Cargo.toml").is_file() && !folder.join(FILE).is_file() {
            let place = format!("apps/{}", name_of(&folder));
            add(place, vec![format!("{FILE} is missing")]);
        }
    }
    for app in &all.apps {
        let place = format!("apps/{}/{FILE}", app.folder);
        add(place, in_app(all, &system, &packages, app)?);
        let is_same =
            |a: &&App| a.folder != app.folder && (a.id == app.id || a.program == app.program);
        if let Some(other) = all.apps.iter().find(is_same) {
            let place = format!("apps/{}/{FILE}", app.folder);
            let other = &other.folder;
            add(place, vec![format!("{other} has the same id or program")]);
        }
    }
    for platform in &all.platforms {
        let place = format!("platforms/{}/platform.toml", platform.name);
        add(place, in_platform(all, &system, platform));
    }
    Ok(found)
}
