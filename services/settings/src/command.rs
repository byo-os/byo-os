//! `byo-settings read dock size` and so on, for people and scripts

use crate::store::{Setting, Store, kind_of};

const HELP: &str = "\
byo-settings                                    the daemon
byo-settings domains                            all domains
byo-settings read <domain> [<key>]              one value, or all of a domain
byo-settings write <domain> <key> [-t] <value>  change one. -t is its type: -string, -number,
                                                -bool, -list with any number of values, or
                                                -toml for a table, a date and so on
byo-settings delete <domain> <key>              have it as it is by default
";

pub fn run(mut store: Store, arguments: &[&str]) -> Result<String, String> {
    Ok(match arguments {
        ["domains"] => store.domains().join("\n") + "\n",
        ["read", domain, key] => {
            let found = store.get(domain, key);
            let found = found.ok_or_else(|| format!("there is no “{key}” in “{domain}”"))?;
            found.value + "\n"
        }
        ["read", domain] => {
            let line = |(key, setting): (String, Setting)| {
                format!("{key} = {}\n", setting.value.replace('\n', ", "))
            };
            store.all(domain).into_iter().map(line).collect()
        }
        ["delete", domain, key] => {
            store.set(domain, key, None)?;
            String::new()
        }
        ["write", domain, key, rest @ ..] if !rest.is_empty() => {
            let kind = rest[0].strip_prefix('-').and_then(kind_of);
            let values = if kind.is_some() { &rest[1..] } else { rest };
            if values.len() != 1 && kind != Some("list") {
                return Err("there has to be one value".into());
            }
            let value = values.join("\n");
            let known = store.get(domain, key).map(|s| s.kind);
            let kind = kind.or(known).unwrap_or_else(|| Setting::guess(&value));
            store.set(domain, key, Some(Setting::new(kind, value)))?;
            String::new()
        }
        ["help" | "-h" | "--help"] => HELP.to_owned(),
        _ => return Err(format!("that isn't a command\n\n{HELP}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        let folder = std::env::temp_dir().join(format!("byo-command-{}", std::process::id()));
        let run = |arguments: &str| {
            let arguments: Vec<&str> = arguments.split(' ').collect();
            super::run(Store::new(vec![folder.clone()]), &arguments)
        };
        assert_eq!(run("read keys style").unwrap(), "mac\n");
        run("write dock apps -list a b").unwrap();
        run("write dock version -string 2").unwrap();
        run("write dock version 3").unwrap();
        assert_eq!(run("read dock").unwrap(), "apps = a, b\nversion = 3\n");
        let text = std::fs::read_to_string(folder.join("dock.toml")).unwrap();
        assert!(text.contains("version = \"3\""), "{text}");
        run("write dock edge -toml {gap=2}").unwrap();
        assert_eq!(run("read dock edge").unwrap(), "{gap=2}\n");
        assert!(run("write dock edge -toml {gap").is_err());
        run("delete dock apps").unwrap();
        assert!(run("read dock apps").is_err() && run("write dock").is_err());
        assert_eq!(run("domains").unwrap(), "appearance\ndock\nkeys\n");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
