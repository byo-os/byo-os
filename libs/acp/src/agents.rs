//! Which agents there are, and how each of them is started. See `AGENTS-APP.md` for where that is from.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::rpc::Launch;
use crate::words;

/// Agents that say in a list for everyone how they are started
pub const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// Much larger than it is
const LARGEST: usize = 8 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// It is never used for another one.
    pub id: String,
    pub name: String,
    /// Ways to start it: a program and its arguments. The first one that is there counts.
    pub ways: Vec<Vec<String>>,
    pub variables: Vec<(String, String)>,
    /// Where to read about it
    pub website: String,
    /// Someone has added it, so it can be changed and removed.
    pub is_own: bool,
}

fn way(words: &str) -> Vec<String> {
    words.split(' ').map(str::to_owned).collect()
}

/// Those that we know. `npx` gets them from npm if they aren't installed.
pub fn known() -> Vec<Agent> {
    let agent = |id: &str, name: &str, ways: &[&str], website: &str| Agent {
        id: id.to_owned(),
        name: name.to_owned(),
        ways: ways.iter().map(|w| way(w)).collect(),
        variables: Vec::new(),
        website: website.to_owned(),
        is_own: false,
    };
    vec![
        agent(
            "claude",
            "Claude Code",
            &[
                "claude-agent-acp",
                "npx -y @agentclientprotocol/claude-agent-acp",
            ],
            "https://github.com/agentclientprotocol/claude-agent-acp",
        ),
        agent(
            "codex",
            "Codex",
            &["codex-acp", "npx -y @agentclientprotocol/codex-acp"],
            "https://github.com/agentclientprotocol/codex-acp",
        ),
        agent(
            "agy",
            "Antigravity",
            &["agy acp"],
            "https://antigravity.google/docs/cli/acp",
        ),
        agent(
            "grok",
            "Grok Build",
            &["grok agent stdio", "npx -y @xai-official/grok agent stdio"],
            "https://docs.x.ai/build/cli/headless-scripting",
        ),
        agent(
            "opencode",
            "OpenCode",
            &["opencode acp"],
            "https://opencode.ai/docs/acp/",
        ),
    ]
}

/// Folders with programs. Those of the session come first, and then others that installers use but often
/// only shells know about.
fn folders() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect();
    let home = byo_kit::folders::home();
    let more = [
        ".local/bin",
        ".npm-global/bin",
        ".bun/bin",
        ".cargo/bin",
        ".volta/bin",
        ".opencode/bin",
        ".lmstudio/bin",
    ];
    let more = more.iter().map(|f| home.join(f));
    let system = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    for folder in more.chain(system.map(PathBuf::from)) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    all
}

pub fn search_path() -> OsString {
    std::env::join_paths(folders()).unwrap_or_default()
}

fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn find(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = crate::paths::from_text(program);
        return (path.is_absolute() && is_program(&path)).then_some(path);
    }
    let mut paths = folders().into_iter().map(|f| f.join(program));
    paths.find(|p| is_program(p))
}

impl Agent {
    /// How it is started here, and the words of that. `None` if nothing of it is installed.
    pub fn launch(&self, folder: Option<PathBuf>) -> Option<(Launch, Vec<String>)> {
        self.ways.iter().find_map(|way| {
            let (program, words) = way.split_first()?;
            let launch = Launch {
                program: find(program)?,
                words: words.to_vec(),
                variables: self.variables.clone(),
                folder: folder.clone(),
            };
            Some((launch, way.clone()))
        })
    }

    /// As one would type it
    pub fn command(way: &[String]) -> String {
        let command = way
            .split_first()
            .map(|(first, rest)| words::command(first, rest));
        words::reveal(&command.unwrap_or_default())
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "command": self.ways.first(),
            "variables": self.variables,
            "website": self.website,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |name: &str| Some(value[name].as_str()?.to_owned());
        let command = value["command"].as_array()?.iter();
        let command: Option<Vec<_>> = command.map(|w| Some(w.as_str()?.to_owned())).collect();
        let variables = value["variables"].as_array().into_iter().flatten();
        let variable = |v: &Value| Some((v[0].as_str()?.to_owned(), v[1].as_str()?.to_owned()));
        Some(Self {
            id: text("id")?,
            name: text("name")?,
            ways: vec![command.filter(|c| !c.is_empty())?],
            variables: variables.filter_map(variable).collect(),
            website: text("website").unwrap_or_default(),
            is_own: true,
        })
    }
}

pub fn write(agents: &[Agent]) -> String {
    let own = agents.iter().filter(|a| a.is_own).map(Agent::to_json);
    let all = json!({ "agents": own.collect::<Vec<_>>() });
    format!("{all:#}\n")
}

/// Those that someone has added
pub fn read(text: &str) -> Vec<Agent> {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let all = value["agents"].as_array().into_iter().flatten();
    all.filter_map(Agent::from_json).collect()
}

// -- Adding one -----------------------------------------------------------------

/// What this changes is which programs run, or whom they trust, so nobody but the person may set it.
pub fn is_dangerous(name: &str) -> bool {
    let name = name.to_uppercase();
    let starts = [
        "LD_",
        "DYLD_",
        "PYTHON",
        "NODE_",
        "PERL",
        "RUBY",
        "GIT_",
        "NPM_CONFIG_",
    ];
    let all = [
        "PATH",
        "BASH_ENV",
        "ENV",
        "SHELL",
        "IFS",
        "HOME",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
    ];
    starts.iter().any(|s| name.starts_with(s))
        || all.contains(&name.as_str())
        || name.contains("SSL_CERT")
}

fn is_secret(name: &str) -> bool {
    let name = name.to_uppercase();
    let parts = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"];
    parts.iter().any(|p| name.contains(p))
}

/// What someone has typed into the form: a name, a command with its arguments, and variables, one per line
pub fn from_form(id: &str, name: &str, command: &str, variables: &str) -> Result<Agent, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name".into());
    }
    let Some(way) = shlex::split(command).filter(|w| w.first().is_some_and(|p| !p.is_empty()))
    else {
        return Err("The command is incomplete or has an unclosed quote".into());
    };
    let mut all = Vec::new();
    for line in variables.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((name, value)) = line.split_once('=') else {
            return Err(format!(
                "“{line}” isn’t a valid variable. Use the form NAME=value."
            ));
        };
        let name = name.trim();
        let is_right = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || !name.chars().all(is_right) {
            return Err(format!("“{name}” isn’t a valid variable name"));
        }
        if is_secret(name) {
            return Err(format!(
                "“{name}” looks like a secret, but variables are saved in a file that isn’t encrypted. \
                 Sign in with the agent itself instead."
            ));
        }
        all.push((name.to_owned(), value.to_owned()));
    }
    Ok(Agent {
        id: id.to_owned(),
        name: words::line(name, 60),
        ways: vec![way],
        variables: all,
        website: String::new(),
        is_own: true,
    })
}

/// An ID that no other has
pub fn new_id(agents: &[Agent], name: &str) -> String {
    let letters = name.to_lowercase();
    let letters = letters.chars().filter(char::is_ascii_alphanumeric).take(20);
    let base = format!("own-{}", letters.collect::<String>());
    let is_free = |id: &String| !agents.iter().any(|a| a.id == *id);
    let mut all = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}-{i}")));
    all.find(is_free).unwrap_or(base)
}

// -- The registry -----------------------------------------------------------------

/// One of the registry, and what it says about itself
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub agent: Agent,
    pub about: String,
}

/// Those that `npx` or `uvx` can run. Others are archives with programs, which we don't install.
pub fn read_registry(text: &str) -> Result<Vec<Entry>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let all = value["agents"]
        .as_array()
        .ok_or("The registry has no agents")?;
    let entry = |v: &Value| {
        let text = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
        let distribution = &v["distribution"];
        let runners = [("npx", &["npx", "-y"][..]), ("uvx", &["uvx"][..])];
        let (runner, start) = runners.iter().find(|(n, _)| distribution[*n].is_object())?;
        let how = &distribution[*runner];
        let package = how["package"].as_str()?;
        // It would be an option of the runner otherwise.
        if package.is_empty() || package.starts_with('-') {
            return None;
        }
        let mut way: Vec<String> = start.iter().map(|w| (*w).to_owned()).collect();
        way.push(package.to_owned());
        for word in how["args"].as_array().into_iter().flatten() {
            way.push(word.as_str()?.to_owned());
        }
        let mut variables = Vec::new();
        for (name, value) in how["env"].as_object().into_iter().flatten() {
            if is_dangerous(name) {
                return None;
            }
            variables.push((name.clone(), value.as_str()?.to_owned()));
        }
        let website = match text("website") {
            none if none.is_empty() => text("repository"),
            website => website,
        };
        Some(Entry {
            agent: Agent {
                id: format!("registry-{}", v["id"].as_str()?),
                name: words::line(v["name"].as_str()?, 60),
                ways: vec![way],
                variables,
                website,
                is_own: true,
            },
            about: words::line(&text("description"), 200),
        })
    };
    let mut all: Vec<_> = all.iter().filter_map(entry).collect();
    all.sort_by(|a, b| byo_kit::find::compare_names(&a.agent.name, &b.agent.name));
    Ok(all)
}

/// Get it, with `curl`, which Macs and most distributions have.
pub fn fetch_registry() -> Result<Vec<Entry>, String> {
    let curl = find("curl").ok_or("This requires curl, which isn’t installed")?;
    let output = Command::new(curl)
        // Nothing of the person's own settings
        .args(["-q", "--silent", "--show-error", "--fail", "--location"])
        .args([
            "--proto",
            "=https",
            "--max-time",
            "30",
            "--max-filesize",
            &LARGEST.to_string(),
        ])
        .arg(REGISTRY)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Err(words::line(&why, 200));
    }
    if output.stdout.len() > LARGEST {
        return Err("The list is too large".into());
    }
    read_registry(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_a_form() {
        let agent = from_form("own-x", " Mine ", "my-agent --name 'a b'", "A=1\n\nB=x=y ").unwrap();
        assert_eq!(agent.name, "Mine");
        assert_eq!(agent.ways, [["my-agent", "--name", "a b"]]);
        let variable = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(agent.variables, [variable("A", "1"), variable("B", "x=y")]);
        assert_eq!(read(&write(&[agent.clone()])), [agent]);

        assert!(from_form("x", "", "a", "").is_err());
        assert!(from_form("x", "a", "", "").is_err());
        assert!(from_form("x", "a", "a 'b", "").is_err());
        assert!(from_form("x", "a", "a", "nothing").is_err());
        assert!(from_form("x", "a", "a", "A B=1").is_err());
        // Keys don't get into files.
        let error = from_form("x", "a", "a", "OPENAI_API_KEY=abc").unwrap_err();
        assert!(error.contains("secret") && !error.contains("abc"));
    }

    #[test]
    fn files() {
        assert!(write(&known()).contains("[]"));
        assert!(read("nonsense").is_empty());
        assert!(read(r#"{"agents": [{"id": "a", "name": "A", "command": []}, 3]}"#).is_empty());
        let mut agents = known();
        assert_eq!(new_id(&agents, "My Agent!"), "own-myagent");
        agents[0].id = "own-myagent".into();
        assert_eq!(new_id(&agents, "My Agent!"), "own-myagent-2");
    }

    #[test]
    fn the_registry() {
        let text = r#"{"version": "1.0.0", "agents": [
            {"id": "b", "name": "Beta", "description": "Does it", "repository": "https://x.org/b",
             "distribution": {"binary": {}, "npx": {"package": "@b/b@1", "args": ["--acp"],
                              "env": {"B_NO_UPDATE": "1"}}}},
            {"id": "a", "name": "Alpha", "distribution": {"uvx": {"package": "a==2"}}},
            {"id": "c", "name": "C", "distribution": {"binary": {}}},
            {"id": "d", "name": "D", "distribution": {"npx": {"package": "--call=rm"}}},
            {"id": "e", "name": "E", "distribution": {"npx": {"package": "e",
                                                      "env": {"NODE_OPTIONS": "-r x"}}}}
        ]}"#;
        let all = read_registry(text).unwrap();
        let ways: Vec<_> = all
            .iter()
            .map(|e| Agent::command(&e.agent.ways[0]))
            .collect();
        // Shells such as zsh would do something with the signs in it otherwise.
        assert_eq!(all[0].agent.ways, [["uvx", "a==2"]]);
        assert_eq!(ways, ["uvx 'a==2'", "npx -y @b/b@1 --acp"]);
        assert_eq!(all[1].agent.variables.len(), 1);
        assert_eq!(all[1].agent.website, "https://x.org/b");
        assert!(read_registry("[]").is_err());
    }

    #[test]
    fn programs() {
        assert!(find("sh").is_some() && find("/bin/sh").is_some());
        assert_eq!(find("surely-not-there"), None);
        assert_eq!(find("bin/sh"), None);
        let ways = vec![way("surely-not-there x"), way("sh -c y")];
        let agent = Agent {
            ways,
            ..Agent::default()
        };
        let (launch, way) = agent.launch(None).unwrap();
        assert_eq!(
            (launch.words.join(" "), way[0].as_str()),
            ("-c y".into(), "sh")
        );
    }
}
