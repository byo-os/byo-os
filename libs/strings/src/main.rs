//! `byo-strings` keeps our translations up to date. See `STRINGS.md`.

use std::io::Read;
use std::process::ExitCode;

use byo_strings::checks::{self, Kind};
use byo_strings::document::Document;
use byo_strings::project::{COMMON, Project, is_variant, name, write};
use byo_strings::work;

const USAGE: &str = "\
usage: byo-strings update               find all texts, and bring templates and translations up to date
       byo-strings check [language…]    whether everything is up to date, translated and without mistakes
       byo-strings stats                how much is translated
       byo-strings unmarked [program…]  what looks like text, but isn't translated
       byo-strings repeated             texts of several programs, which could be in common.pot
       byo-strings todo <language> [--short] [catalog…]     what isn't translated, as lines of JSON
       byo-strings take <language> [--short] [--replace]    the same lines with \"t\" on stdin, to put them into the files
       byo-strings merge <template.pot> <file.po>     bring one file up to date, for other programs
       byo-strings extract <folder>     a template for a program somewhere else, on stdout";

/// Lines with tabs instead of JSON
const SHORT: &str = "--short";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map_or("", String::as_str);
    let rest = args.get(1..).unwrap_or_default();
    let project = Project::find();
    let result = match command {
        "update" => update(&project),
        "check" => check(&project, rest),
        "stats" => stats(&project),
        "unmarked" => unmarked(&project, rest),
        "repeated" => repeated(&project),
        "todo" if !rest.is_empty() => {
            let domains: Vec<String> = rest[1..].iter().filter(|a| *a != SHORT).cloned().collect();
            let list = match domains.len() == rest.len() - 1 {
                true => work::list,
                false => work::table,
            };
            print!("{}", list(&project, &rest[0], &domains));
            Ok(true)
        }
        "take" if !rest.is_empty() => {
            let has = |name: &str| rest.iter().any(|a| a == name);
            take(&project, &rest[0], has("--replace"), has(SHORT))
        }
        "merge" if rest.len() == 2 => merge(&rest[0], &rest[1]),
        "extract" if rest.len() == 1 => project
            .extract(rest[0].as_ref(), &Document::default())
            .map(|found| {
                found.mistakes.iter().for_each(|m| eprintln!("{m}"));
                print!("{}", found.template.write());
                found.mistakes.is_empty()
            }),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("byo-strings: {e}");
            ExitCode::FAILURE
        }
    }
}

fn update(project: &Project) -> std::io::Result<bool> {
    let (mut all, mistakes) = project.templates()?;
    mistakes.iter().for_each(|m| eprintln!("{m}"));
    for (domain, template) in &all {
        write(&project.template(domain), &template.write())?;
    }
    // Programs that have nothing to say any more
    for domain in project.domains() {
        if domain != COMMON && !all.contains_key(&domain) {
            std::fs::remove_file(project.template(&domain))?;
        }
    }
    all.insert(COMMON.to_owned(), project.common());
    for language in project.languages() {
        let memory = project.memory(&language);
        for (domain, template) in &all {
            let document = project.merged(&language, domain, template, &memory);
            write(&project.translation(&language, domain), &document.write())?;
        }
        let folder = project.locale().join(&language);
        for file in std::fs::read_dir(folder)?.flatten() {
            let path = file.path();
            let domain = path.file_stem().unwrap_or_default().to_string_lossy();
            if path.extension().is_some_and(|e| e == "po") && !all.contains_key(&*domain) {
                std::fs::remove_file(&path)?;
            }
        }
    }
    let count: usize = all.values().map(|t| t.entries.len()).sum();
    println!("{count} texts in {} catalogs", all.len());
    Ok(mistakes.is_empty())
}

/// Everything is checked against the source, not the templates, so nobody can forget those.
fn check(project: &Project, languages: &[String]) -> std::io::Result<bool> {
    let (mut all, mut problems) = project.templates()?;
    for (domain, template) in &all {
        if project.read(&project.template(domain)) != Document::read(&template.write()) {
            problems.push(format!(
                "{domain}.pot isn't up to date, run `byo-strings update`"
            ));
        }
    }
    all.insert(COMMON.to_owned(), project.common());
    let mut warnings = 0;
    let chosen = match languages {
        [] => project.languages(),
        some => some.to_vec(),
    };
    for language in chosen {
        // Betas may be incomplete, but mustn't have mistakes.
        let is_beta = byo_kit::language::is_beta(&language);
        let mut not_yet = 0;
        for (domain, template) in &all {
            let document = project.read(&project.translation(&language, domain));
            let file = format!("{language}/{domain}.po");
            let forms = document.forms();
            let found: std::collections::HashMap<_, _> =
                document.used().map(|e| (e.key(), e)).collect();
            let mut missing = Vec::new();
            for entry in &template.entries {
                match found.get(&entry.key()).filter(|e| e.is_done()) {
                    None if is_variant(&language) => {}
                    None => missing.push(name(&entry.key())),
                    Some(entry) => {
                        for problem in checks::check(&language, forms, entry) {
                            let line = format!("{file}: {}: {}", name(&entry.key()), problem.what);
                            match problem.kind {
                                Kind::Error => problems.push(line),
                                Kind::Warning => {
                                    warnings += 1;
                                    println!("warning: {line}");
                                }
                            }
                        }
                    }
                }
            }
            let count = missing.len();
            if is_beta {
                not_yet += count;
            } else if let Some(first) = missing.first() {
                problems.push(format!("{file}: {count} not translated, such as {first}"));
            }
        }
        if not_yet > 0 {
            println!("{language} is a beta: {not_yet} not translated yet");
        }
    }
    problems.iter().for_each(|p| eprintln!("error: {p}"));
    println!("{} errors, {warnings} warnings", problems.len());
    Ok(problems.is_empty())
}

fn stats(project: &Project) -> std::io::Result<bool> {
    let domains = project.domains();
    let templates: Vec<_> = domains
        .iter()
        .map(|d| project.read(&project.template(d)))
        .collect();
    let total: usize = templates.iter().map(|t| t.entries.len()).sum();
    for language in project.languages() {
        let all = domains
            .iter()
            .map(|d| project.read(&project.translation(&language, d)));
        let (mut done, mut fuzzy) = (0, 0);
        for document in all {
            done += document.used().filter(|e| e.is_done()).count();
            fuzzy += document.used().filter(|e| e.is_fuzzy).count();
        }
        let part = (done * 100).checked_div(total).unwrap_or(100);
        println!("{language:8} {part:3}%  {done} of {total}, {fuzzy} to look at");
    }
    Ok(true)
}

fn unmarked(project: &Project, programs: &[String]) -> std::io::Result<bool> {
    let common = Document::default();
    let mut count = 0;
    for (name, folder) in project.programs() {
        let is_chosen = programs.is_empty() || programs.contains(&name);
        if !is_chosen || !folder.join("src").is_dir() {
            continue;
        }
        for (file, found) in project.extract(&folder, &common)?.unmarked {
            count += 1;
            println!("{file}:{}: {:?}", found.line, found.text);
        }
    }
    eprintln!("{count} texts aren't marked");
    Ok(count == 0)
}

fn repeated(project: &Project) -> std::io::Result<bool> {
    let mut all = std::collections::BTreeMap::<String, usize>::new();
    for template in project.templates()?.0.into_values() {
        for entry in template
            .entries
            .iter()
            .filter(|e| e.context.is_none() && e.plural.is_none())
        {
            *all.entry(entry.id.clone()).or_default() += 1;
        }
    }
    let mut all: Vec<_> = all.into_iter().filter(|(_, n)| *n > 2).collect();
    all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    all.iter().for_each(|(text, n)| println!("{n}\t{text}"));
    Ok(true)
}

fn take(
    project: &Project,
    language: &str,
    replaces: bool,
    is_short: bool,
) -> std::io::Result<bool> {
    let mut lines = String::new();
    std::io::stdin().read_to_string(&mut lines)?;
    let take = match is_short {
        true => work::take_table,
        false => work::take,
    };
    let (count, problems) = take(project, language, &lines, replaces)?;
    problems.iter().for_each(|p| eprintln!("{p}"));
    println!("{count} translations");
    Ok(problems.is_empty())
}

fn merge(template: &str, file: &str) -> std::io::Result<bool> {
    let template = Document::read(&std::fs::read_to_string(template)?);
    let old = Document::read(&std::fs::read_to_string(file)?);
    let new = byo_strings::merge::merge(&template, &old, &Default::default());
    write(file.as_ref(), &new.write())?;
    Ok(true)
}
