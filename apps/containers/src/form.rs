//! What someone enters to run an image.

use crate::model::count;

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub image: String,
    pub name: String,
    pub ports: String,
    pub volumes: String,
    pub variables: String,
    pub command: String,
    pub restart: String,
    /// Other devices can use the ports, too.
    pub is_public: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            image: String::new(),
            name: String::new(),
            ports: String::new(),
            volumes: String::new(),
            variables: String::new(),
            command: String::new(),
            restart: "no".to_owned(),
            is_public: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct New {
    pub image: String,
    pub name: String,
    pub ports: Vec<Published>,
    /// What is where, and whether it can only be read
    pub mounts: Vec<(String, String, bool)>,
    /// With `=`
    pub variables: Vec<String>,
    pub command: Vec<String>,
    pub restart: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    pub address: String,
    pub outside: u16,
    pub inside: u16,
    pub protocol: String,
}

/// Containers, volumes and networks are called like that everywhere.
pub fn is_name(name: &str) -> bool {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    name.len() > 1
        && name.len() <= 63
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(is_plain)
}

pub const WRONG_NAME: &str = "Names have at least 2 characters: letters, digits, “_”, “.” and “-”. They start with a letter or digit.";

/// Of an image, which can have a server and a tag. It must never look like an option of a program.
pub fn is_image(name: &str) -> bool {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-/:@[]".contains(&b);
    !name.is_empty()
        && name.len() <= 512
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(is_plain)
}

/// With a tag, as engines would get all tags otherwise
pub fn with_tag(image: &str) -> String {
    let last = image.rsplit('/').next().unwrap_or(image);
    match last.contains([':', '@']) {
        true => image.to_owned(),
        false => format!("{image}:latest"),
    }
}

impl Form {
    /// What it means, or what is wrong with it
    pub fn read(&self, home: &str) -> Result<New, String> {
        let image = self.image.trim();
        if image.is_empty() {
            return Err("Enter the name of an image.".to_owned());
        }
        if !is_image(image) {
            return Err(format!("“{image}” isn’t a valid image name."));
        }
        let name = self.name.trim();
        if !name.is_empty() && !is_name(name) {
            return Err(WRONG_NAME.to_owned());
        }
        let ports = self.ports.split([',', ' ', '\n', '\t']);
        let ports = ports.map(str::trim).filter(|p| !p.is_empty());
        let ports: Result<Vec<_>, String> = ports.map(|p| self.port(p)).collect();
        let lines = |text: &str| -> Vec<String> {
            let lines = text.lines().map(str::trim);
            lines.filter(|l| !l.is_empty()).map(str::to_owned).collect()
        };
        let mounts: Result<Vec<_>, String> = lines(&self.volumes)
            .iter()
            .map(|line| mount(line, home))
            .collect();
        let variables = lines(&self.variables);
        let is_wrong = |v: &&String| {
            let name = v.split_once('=').map_or("", |(name, _)| name);
            name.is_empty() || name.contains(char::is_whitespace)
        };
        if let Some(at) = variables.iter().position(|v| is_wrong(&v)) {
            // What is in it may be a secret.
            return Err(format!(
                "Variable {} isn’t valid. Enter one per line, such as NAME=value.",
                at + 1
            ));
        }
        let command = shlex::split(&self.command)
            .ok_or("A quotation mark in the command isn’t closed.".to_owned())?;
        Ok(New {
            image: with_tag(image),
            name: name.to_owned(),
            ports: ports?,
            mounts: mounts?,
            variables,
            command,
            restart: self.restart.clone(),
        })
    }

    fn port(&self, text: &str) -> Result<Published, String> {
        let wrong = || format!("“{text}” isn’t a valid port. Enter ports such as 8080:80.");
        let (rest, protocol) = text.split_once('/').unwrap_or((text, "tcp"));
        if !matches!(protocol, "tcp" | "udp") {
            return Err(wrong());
        }
        let mut parts = rest.rsplitn(3, ':');
        let number = |part: &str| part.parse::<u16>().ok().filter(|p| *p > 0);
        let inside = parts.next().and_then(number).ok_or_else(wrong)?;
        let outside = parts.next().map_or(Some(inside), number);
        let outside = outside.ok_or_else(wrong)?;
        let address = match parts.next() {
            Some(address) => {
                let address: std::net::IpAddr = address
                    .trim_matches(['[', ']'])
                    .parse()
                    .map_err(|_| wrong())?;
                address.to_string()
            }
            None if self.is_public => "0.0.0.0".to_owned(),
            None => "127.0.0.1".to_owned(),
        };
        Ok(Published {
            address,
            outside,
            inside,
            protocol: protocol.to_owned(),
        })
    }
}

fn mount(line: &str, home: &str) -> Result<(String, String, bool), String> {
    let wrong = || {
        format!("“{line}” isn’t a valid volume. Enter volumes such as data:/data or ~/Sites:/srv.")
    };
    let (rest, is_read_only) = match line.strip_suffix(":ro") {
        Some(rest) => (rest, true),
        None => (line.strip_suffix(":rw").unwrap_or(line), false),
    };
    let (source, target) = rest.split_once(':').ok_or_else(wrong)?;
    let source = match source.strip_prefix('~') {
        Some(path) if path.is_empty() || path.starts_with('/') => format!("{home}{path}"),
        _ => source.to_owned(),
    };
    let is_source = source.starts_with('/') || is_name(&source);
    if !is_source || !target.starts_with('/') || target.contains(':') {
        return Err(wrong());
    }
    Ok((source, target.to_owned(), is_read_only))
}

/// What is said about something that was deleted, such as “2 containers and 1 volume”
pub fn list(all: &[(usize, &str)]) -> String {
    let all: Vec<_> = all.iter().filter(|(n, _)| *n > 0).collect();
    let words: Vec<_> = all.iter().map(|(n, one)| count(*n, one)).collect();
    match &words[..] {
        [] => String::new(),
        [one] => one.clone(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> Form {
        Form {
            image: "nginx".into(),
            ..Form::default()
        }
    }

    #[test]
    fn all_of_it() {
        let form = Form {
            name: "web".into(),
            ports: "8080:80, 53/udp\n0.0.0.0:9000:9001".into(),
            volumes: "~/Sites:/srv:ro\n\ndata:/data".into(),
            variables: "A=b c=d\nEMPTY=".into(),
            command: "sh -c 'echo hi'".into(),
            restart: "always".into(),
            ..form()
        };
        let new = form.read("/home/ana").unwrap();
        assert_eq!(new.image, "nginx:latest");
        let port = |address: &str, outside, inside, protocol: &str| Published {
            address: address.into(),
            outside,
            inside,
            protocol: protocol.into(),
        };
        let ports = [
            port("127.0.0.1", 8080, 80, "tcp"),
            port("127.0.0.1", 53, 53, "udp"),
            port("0.0.0.0", 9000, 9001, "tcp"),
        ];
        assert_eq!(new.ports, ports);
        let mount = |a: &str, b: &str, c| (a.to_owned(), b.to_owned(), c);
        let mounts = [
            mount("/home/ana/Sites", "/srv", true),
            mount("data", "/data", false),
        ];
        assert_eq!(new.mounts, mounts);
        assert_eq!(new.variables, ["A=b c=d", "EMPTY="]);
        assert_eq!(new.command, ["sh", "-c", "echo hi"]);
    }

    #[test]
    fn what_is_wrong() {
        let fails = |change: fn(&mut Form)| {
            let mut form = form();
            change(&mut form);
            form.read("/home/ana").unwrap_err()
        };
        assert!(fails(|f| f.image.clear()).contains("image"));
        assert!(fails(|f| f.image = "--privileged".into()).contains("valid image name"));
        assert!(fails(|f| f.name = "-x".into()).contains("Names"));
        assert!(fails(|f| f.ports = "80:x".into()).contains("80:x"));
        assert!(fails(|f| f.ports = "99999".into()).contains("99999"));
        assert!(fails(|f| f.volumes = "a b:/x".into()).contains("a b:/x"));
        assert!(fails(|f| f.volumes = "/x".into()).contains("/x"));
        assert!(fails(|f| f.volumes = "/a:/b:/c".into()).contains("volume"));
        // Nobody else should read what is in it.
        assert!(!fails(|f| f.variables = "A=1\nsecret".into()).contains("secret"));
        assert!(fails(|f| f.command = "a 'b".into()).contains("quotation"));
    }

    #[test]
    fn names() {
        assert_eq!(with_tag("a:5000/b"), "a:5000/b:latest");
        assert_eq!(with_tag("a/b:1"), "a/b:1");
        assert!(is_name("my-data.1") && !is_name("a/b") && !is_name("ü1"));
        assert_eq!(
            list(&[(2, "container"), (0, "image"), (1, "volume")]),
            "2 containers and 1 volume"
        );
        assert_eq!(list(&[]), "");
    }
}
