//! Who has an account on this computer. Everyone can change their own name and picture, with AccountsService. All else is
//! up to an administrator.

use std::path::Path;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use zbus::Connection;

use crate::Shown;
use crate::run::ask;

#[derive(Debug, Clone, PartialEq)]
struct Person {
    number: u32,
    login: String,
    name: String,
}

/// Lines of `getent passwd`, such as `ana:x:1000:1000:Ana Silva,,,:/home/ana:/bin/bash`
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn read_people(text: &str) -> Vec<Person> {
    let one = |line: &str| {
        let parts: Vec<&str> = line.split(':').collect();
        let [login, _, number, _, name, _, shell] = parts[..] else {
            return None;
        };
        let number: u32 = number.parse().ok()?;
        // The others are for services.
        let is_person = (1000..60000).contains(&number);
        let can_log_in = !shell.ends_with("nologin") && !shell.ends_with("/false");
        (is_person && can_log_in).then(|| person(number, login, name))
    };
    text.lines().filter_map(one).collect()
}

fn person(number: u32, login: &str, name: &str) -> Person {
    // Rooms and telephone numbers can follow.
    let name = name.split(',').next().unwrap_or_default().trim();
    let name = if name.is_empty() { login } else { name };
    Person {
        number,
        login: clean(login, 60),
        name: clean(name, 100),
    }
}

/// `dscl . -list /Users UniqueID` of macOS has names and numbers, and `dscl . -list /Users RealName` what they are called.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn read_mac_people(numbers: &str, names: &str) -> Vec<Person> {
    let split = |line: &str| {
        let (login, rest) = line.split_once(char::is_whitespace)?;
        Some((login.to_owned(), rest.trim().to_owned()))
    };
    let names: Vec<_> = names.lines().filter_map(split).collect();
    let one = |line: &str| {
        let (login, number) = split(line)?;
        let number: u32 = number.parse().ok()?;
        if !(500..60000).contains(&number) || login.starts_with('_') {
            return None;
        }
        let name = names.iter().find(|(l, _)| *l == login);
        Some(person(number, &login, name.map_or("", |(_, n)| n)))
    };
    numbers.lines().filter_map(one).collect()
}

fn show(people: &[Person], own: u32, picture: impl Fn(&str) -> Option<String>) -> Vec<Shown> {
    let mut all: Vec<&Person> = people.iter().collect();
    all.sort_by_key(|p| (p.number != own, p.name.to_lowercase(), p.number));
    all.dedup_by_key(|p| p.number);
    let one = |person: &&Person| {
        let is_own = person.number == own;
        let mut props: Vec<Prop> = vec![val("name", &*person.name), val("login", &*person.login)];
        props.extend(picture(&person.login).map(|p| val("picture", p)));
        props.extend(is_own.then(|| flag("own")));
        props.extend((is_own && cfg!(target_os = "linux")).then(|| flag("changeable")));
        ("user-account", format!("user-{}", person.number), props)
    };
    all.iter().map(one).collect()
}

fn own_number() -> Option<u32> {
    ask("id", &["-u"])?.trim().parse().ok()
}

/// What the login screens of most systems use
fn picture(login: &str) -> Option<String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    if !login.chars().all(is_plain) || login.starts_with('.') {
        return None;
    }
    let path = format!("/var/lib/AccountsService/icons/{login}");
    Path::new(&path).is_file().then_some(path)
}

pub fn look() -> Vec<Shown> {
    let Some(own) = own_number() else {
        return Vec::new();
    };
    show(&people(), own, picture)
}

#[cfg(not(target_os = "macos"))]
fn people() -> Vec<Person> {
    // It also knows those from elsewhere, but not every system has it.
    let all = ask("getent", &["passwd"]);
    let all = all.or_else(|| std::fs::read_to_string("/etc/passwd").ok());
    read_people(&all.unwrap_or_default())
}

#[cfg(target_os = "macos")]
fn people() -> Vec<Person> {
    let list = |what| ask("/usr/bin/dscl", &[".", "-list", "/Users", what]).unwrap_or_default();
    read_mac_people(&list("UniqueID"), &list("RealName"))
}

/// Change the own name or picture. The path of the picture has to be one that exists.
pub async fn change(connection: Connection, number: u32, props: Vec<Prop>) -> zbus::Result<()> {
    let path = format!("/org/freedesktop/Accounts/User{number}");
    let calls = [("name", "SetRealName"), ("picture", "SetIconFile")];
    for (prop, method) in calls {
        let Some(value) = byo_kit::props::get(&props, prop) else {
            continue;
        };
        // A colon or a line would be something else in the file with all accounts.
        let value = match prop {
            "name" => value.replace([':', ',', '\n'], " ").trim().to_owned(),
            _ => value.to_owned(),
        };
        if prop == "picture" && !(value.is_empty() || Path::new(&value).is_file()) {
            continue;
        }
        connection
            .call_method(
                Some("org.freedesktop.Accounts"),
                &*path,
                Some("org.freedesktop.Accounts.User"),
                method,
                &(value,),
            )
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::props::{get, has};

    #[test]
    fn who_is_there() {
        let people = read_people(
            "root:x:0:0:root:/root:/bin/bash\n\
             bob:x:1001:1001::/home/bob:/bin/zsh\n\
             ana:x:1000:1000:Ana Silva,,,:/home/ana:/bin/bash\n\
             web:x:1002:1002:Web:/srv:/usr/sbin/nologin\nnonsense\n",
        );
        let all = show(&people, 1001, |login| {
            (login == "ana").then(|| "/a.png".to_owned())
        });
        let names: Vec<_> = all.iter().map(|(.., p)| get(p, "name").unwrap()).collect();
        assert_eq!(names, ["bob", "Ana Silva"]);
        assert_eq!(all[1].1, "user-1000");
        assert!(has(&all[0].2, "own") && !has(&all[1].2, "own"));
        assert_eq!(get(&all[1].2, "picture"), Some("/a.png"));
        assert_eq!(picture("../x"), None);
    }

    #[test]
    fn on_macos() {
        let people = read_mac_people(
            "_www        70\nana         501\nnobody      -2\nroot        0\n",
            "_www        World Wide Web Server\nana         Ana Silva\n",
        );
        assert_eq!(people, [person(501, "ana", "Ana Silva")]);
    }
}
