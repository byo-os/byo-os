//! Who does the writing, who gets the text then, and the threads that wait for it.

use byo_acp::agents::{self, Agent};
use byo_kit::address::Address;
use byo_kit::tr;

use crate::agent::{self, Outcome, What};
use crate::engines::{self, ENGINES, Engine};
use crate::local::{self, Model, Server};
use crate::prompts::Prompt;
use crate::web::{Stop, Trouble, Web};

/// What someone has agreed to for models of Ollama that don't run here
pub const OLLAMA_CLOUD: &str = "ollama-cloud";

#[derive(Debug, Clone, PartialEq)]
pub enum Provider {
    Agent(Agent),
    Engine(&'static Engine),
    Server(Address),
}

/// Someone who gets text
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    /// What is written down if someone agrees
    pub id: String,
    /// As in “Send text to …?”
    pub name: String,
    /// What happens with it, in a sentence
    pub how: String,
}

pub fn ollama_cloud() -> Who {
    Who {
        id: OLLAMA_CLOUD.to_owned(),
        name: "Ollama".to_owned(),
        how: tr!("This model runs on servers of Ollama (ollama.com), not on this computer.")
            .to_owned(),
    }
}

impl Provider {
    /// `None` if there is none, which is so until someone has chosen one
    pub fn read(id: &str, address: &str, agents: &[Agent]) -> Option<Self> {
        if let Some(id) = id.strip_prefix("agent:") {
            return agents.iter().find(|a| a.id == id).cloned().map(Self::Agent);
        }
        if let Some(id) = id.strip_prefix("engine:") {
            return engines::find(id).map(Self::Engine);
        }
        (id == "server")
            .then(|| Address::parse(address))
            .flatten()
            .map(Self::Server)
    }

    pub fn name(&self) -> String {
        match self {
            Self::Agent(agent) => agent.name.clone(),
            Self::Engine(engine) => engine.name.to_owned(),
            Self::Server(address) => address.name(),
        }
    }

    /// Who gets the text if it leaves this computer, or could. A model that Ollama only passes on is known later.
    pub fn who(&self) -> Option<Who> {
        match self {
            Self::Agent(agent) => {
                let company = engines::company(&agent.id).filter(|_| !agent.is_own);
                let name = company.unwrap_or(&agent.name).to_owned();
                let how = match company {
                    Some(company) => tr!(
                        "It is sent with {name}, under your account with {company} or the provider that you have set up there.",
                        name = agent.name,
                        company
                    ),
                    None => tr!(
                        "It is sent to the provider that {name} is set up for.",
                        name = agent.name
                    ),
                };
                let id = format!("agent:{}", agent.id);
                Some(Who { id, name, how })
            }
            Self::Engine(engine) if engine.passes_on => Some(Who {
                id: format!("engine:{}", engine.id),
                name: engine.name.to_owned(),
                how: tr!(
                    "{name} runs on this computer, but can send text to other companies, depending on the model and its settings.",
                    name = engine.name
                ),
            }),
            Self::Engine(_) => None,
            Self::Server(address) if address.is_here() => None,
            Self::Server(address) => {
                let how = match address.is_secure {
                    true => tr!("It is sent over an encrypted connection."),
                    false => {
                        tr!("It is sent without encryption, so others in the network can read it.")
                    }
                };
                Some(Who {
                    id: format!("server:{}", address.origin()),
                    name: address.name(),
                    how: how.to_owned(),
                })
            }
        }
    }
}

/// Whether someone has the agent itself. What `npx` would get from the network isn't there yet.
fn is_installed(agent: &Agent) -> bool {
    let is_there = |way: &Vec<String>| {
        let program = way.first().filter(|p| *p != "npx");
        program.is_some_and(|p| agents::find(p).is_some())
    };
    agent.ways.iter().any(is_there)
        || (agents::find(&agent.id).is_some() && agent.launch(None).is_some())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Write {
        provider: Provider,
        model: String,
        effort: String,
        /// Whether it may be one that Ollama passes on
        may_leave: bool,
        prompt: Prompt,
    },
    /// Which engine on this computer could do it instead
    FindHere,
    /// Everything that there is to choose from
    Providers(Vec<Agent>),
    Models(Provider),
}

pub struct Job {
    pub number: u64,
    pub stop: Stop,
    pub task: Task,
}

/// What comes back
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// It was sent to this model now.
    Sent {
        model: String,
        is_remote: bool,
    },
    /// All of the answer that there is by now
    Text(String),
    Done(String),
    Failed(String),
    /// Nothing was sent, as the model isn't on this computer.
    Leaves,
    Here(Option<&'static Engine>),
    /// IDs, names, and what else to say
    Providers(Vec<[String; 3]>),
    Models(Vec<Model>),
}

fn wrong(trouble: Trouble, name: &str) -> Progress {
    Progress::Failed(match trouble {
        Trouble::Nobody => tr!("{name} isn’t responding.", name),
        Trouble::Said(why) => why,
    })
}

/// Do it, and say what comes. This takes long.
pub fn run(job: &Job, web: &dyn Web, tell: &mut dyn FnMut(Progress)) {
    let stop = &job.stop;
    let last = match &job.task {
        Task::FindHere => {
            let can = |e: &&'static Engine| {
                let found = (!e.passes_on).then(|| local::find(e, web, stop)).flatten();
                found.is_some_and(|(_, models)| local::choose(&models, "").is_some())
            };
            Progress::Here(ENGINES.iter().find(can))
        }
        Task::Providers(agents) => Progress::Providers(providers(agents, web, stop)),
        Task::Models(provider) => models(provider, web, stop),
        Task::Write {
            provider: Provider::Agent(agent),
            model,
            effort,
            prompt,
            ..
        } => {
            let what = What::Write {
                model: model.clone(),
                effort: effort.clone(),
                prompt: prompt.clone(),
            };
            let mut tell = |text: &str| tell(Progress::Text(text.to_owned()));
            match agent::run(agent, what, stop, &mut tell) {
                Ok(Outcome::Text(text)) => Progress::Done(text),
                Ok(Outcome::Models(_)) => Progress::Done(String::new()),
                Err(why) => Progress::Failed(why),
            }
        }
        Task::Write {
            provider,
            model,
            effort,
            may_leave,
            prompt,
        } => {
            let sees = !prompt.picture.is_empty();
            let (server, model) = match ready(provider, model, (*may_leave, sees), web, stop) {
                Ok(found) => found,
                Err(progress) => return tell(progress),
            };
            // Without how large it is
            let name = model.name.split(" (").next().unwrap_or_default();
            tell(Progress::Sent {
                model: name.to_owned(),
                is_remote: model.is_remote,
            });
            let model = model.id;
            let mut tell = |text: &str| tell(Progress::Text(text.to_owned()));
            match local::write(&server, &model, effort, prompt, web, stop, &mut tell) {
                Ok(text) => Progress::Done(text),
                Err(trouble) => wrong(trouble, &provider.name()),
            }
        }
    };
    tell(last);
}

fn look(provider: &Provider, web: &dyn Web, stop: &Stop) -> Result<(Server, Vec<Model>), Progress> {
    let name = provider.name();
    match provider {
        Provider::Engine(engine) => local::find(engine, web, stop).ok_or_else(|| {
            Progress::Failed(tr!(
                "{name} isn’t running on this computer, or its server is turned off.",
                name
            ))
        }),
        Provider::Server(address) => {
            let server = Server {
                address: address.clone(),
                engine: None,
            };
            let models = local::models(&server, web, stop).map_err(|e| wrong(e, &name))?;
            Ok((server, models))
        }
        Provider::Agent(_) => Err(Progress::Failed(String::new())),
    }
}

/// The server and the model, right before something is sent, so that what is said about it still is true
fn ready(
    provider: &Provider,
    wanted: &str,
    (may_leave, sees): (bool, bool),
    web: &dyn Web,
    stop: &Stop,
) -> Result<(Server, Model), Progress> {
    let (server, models) = look(provider, web, stop)?;
    let name = provider.name();
    let Some(model) = local::choose(&models, wanted) else {
        return Err(Progress::Failed(match wanted.is_empty() {
            true => tr!(
                "{name} has no models on this computer. Download one in {name} first.",
                name
            ),
            false => tr!(
                "The model “{wanted}” isn’t available in {name}. Choose another one in Settings.",
                wanted,
                name
            ),
        }));
    };
    let mut model = model;
    if sees && local::can_see(&server, model, web, stop) == Some(false) {
        // If nobody has chosen one, another one here may do.
        let others = models.iter().filter(|m| !m.is_remote && wanted.is_empty());
        let mut others = others.filter(|m| local::can_see(&server, m, web, stop) == Some(true));
        model = others.next().ok_or_else(|| {
            Progress::Failed(tr!(
                "The model “{model}” can’t see images. Choose another one in Settings.",
                model = model.name
            ))
        })?;
    }
    if model.is_remote && !may_leave {
        return Err(Progress::Leaves);
    }
    Ok((server, model.clone()))
}

fn models(provider: &Provider, web: &dyn Web, stop: &Stop) -> Progress {
    if let Provider::Agent(agent) = provider {
        return match agent::run(agent, What::Look, stop, &mut |_| ()) {
            Ok(Outcome::Models(models)) => Progress::Models(models),
            Ok(Outcome::Text(_)) => Progress::Models(Vec::new()),
            Err(why) => Progress::Failed(why),
        };
    }
    match look(provider, web, stop) {
        Ok((server, mut models)) => {
            for model in &mut models {
                model.efforts = local::efforts(&server, &model.id, web, stop);
            }
            Progress::Models(models)
        }
        Err(progress) => progress,
    }
}

fn providers(agents: &[Agent], web: &dyn Web, stop: &Stop) -> Vec<[String; 3]> {
    let running = local::find_all(web, stop);
    let engine = |(engine, models): &(&'static Engine, Vec<Model>)| {
        let note = match (engine.passes_on, models.iter().any(|m| !m.is_remote)) {
            (true, _) => tr!("It can send text to other companies, depending on its settings."),
            (_, true) => tr!("It runs on this computer."),
            (_, false) => tr!("It has no models on this computer yet."),
        };
        [
            format!("engine:{}", engine.id),
            engine.name.to_owned(),
            note.to_owned(),
        ]
    };
    let agent = |agent: &Agent| {
        let provider = Provider::Agent(agent.clone());
        let name = provider.who().map(|w| w.name).unwrap_or_default();
        let note = match name == agent.name {
            true => tr!(
                "Text is sent to the provider that {name} is set up for.",
                name
            ),
            false => tr!("Text is sent to {name}.", name),
        };
        [format!("agent:{}", agent.id), agent.name.clone(), note]
    };
    let engines = running.iter().map(engine);
    engines
        .chain(agents.iter().filter(|a| is_installed(a)).map(agent))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::testing::FakeWeb;

    fn all(task: Task, web: &FakeWeb) -> Vec<Progress> {
        let job = Job {
            number: 1,
            stop: Stop::default(),
            task,
        };
        let mut told = Vec::new();
        run(&job, web, &mut |p| told.push(p));
        told
    }

    fn write(provider: &str, model: &str, may_leave: bool) -> Task {
        Task::Write {
            provider: Provider::read(provider, "localhost:9", &[]).unwrap(),
            model: model.into(),
            effort: String::new(),
            may_leave,
            prompt: Prompt {
                system: "Do it".into(),
                text: "Secret".into(),
                picture: Vec::new(),
            },
        }
    }

    fn ollama() -> FakeWeb {
        FakeWeb {
            answers: vec![
                (
                    ":11434/api/tags",
                    r#"{"models": [{"name": "a:cloud"}, {"name": "b", "size": 3000000000}]}"#,
                ),
                (
                    ":11434/api/chat",
                    r#"{"message": {"content": "Yes"}, "done": true}"#,
                ),
            ],
            ..FakeWeb::default()
        }
    }

    #[test]
    fn who_gets_it() {
        let agents = agents::known();
        let who = |id: &str, address: &str| {
            let provider = Provider::read(id, address, &agents).unwrap();
            provider.who().map(|w| (w.id, w.name))
        };
        let some = |id: &str, name: &str| Some((id.to_owned(), name.to_owned()));
        assert_eq!(who("agent:claude", ""), some("agent:claude", "Anthropic"));
        assert_eq!(
            who("agent:opencode", ""),
            some("agent:opencode", "OpenCode")
        );
        assert_eq!(who("engine:ollama", ""), None);
        assert_eq!(who("engine:jan", ""), some("engine:jan", "Jan"));
        assert_eq!(who("server", "localhost:1"), None);
        assert_eq!(
            who("server", "a.org/x"),
            some("server:https://a.org", "a.org")
        );
        // Off, or something that isn't there
        for id in ["off", "", "engine:x", "agent:x", "server"] {
            assert_eq!(Provider::read(id, "", &agents), None);
        }
    }

    #[test]
    fn nothing_leaves_without_being_asked() {
        let web = ollama();
        assert_eq!(
            all(write("engine:ollama", "a:cloud", false), &web),
            [Progress::Leaves]
        );
        assert!(
            web.asked
                .lock()
                .unwrap()
                .iter()
                .all(|(_, body)| body.is_empty())
        );
        let yes = |model: &str, is_remote| {
            let model = model.to_owned();
            let sent = Progress::Sent { model, is_remote };
            [
                sent,
                Progress::Text("Yes".into()),
                Progress::Done("Yes".into()),
            ]
        };
        let expected = yes("a:cloud", true);
        assert_eq!(all(write("engine:ollama", "a:cloud", true), &web), expected);
        // The one that is here is used by itself.
        let expected = yes("b", false);
        assert_eq!(all(write("engine:ollama", "", false), &web), expected);
        let asked = web.asked.lock().unwrap();
        assert!(asked.last().unwrap().1.contains("\"model\":\"b\""));
    }

    #[test]
    fn what_there_is() {
        let web = ollama();
        let ollama = engines::find("ollama");
        assert_eq!(all(Task::FindHere, &web), [Progress::Here(ollama)]);
        let none = FakeWeb::default();
        assert_eq!(all(Task::FindHere, &none), [Progress::Here(None)]);
        let found = all(Task::Providers(Vec::new()), &web);
        let [Progress::Providers(found)] = found.as_slice() else {
            panic!("{found:?}");
        };
        assert_eq!((found.len(), found[0][0].as_str()), (1, "engine:ollama"));
        let found = all(write("engine:llama", "", false), &none);
        assert!(
            matches!(&found[..], [Progress::Failed(why)] if why.contains("llama.cpp isn’t running"))
        );
        let found = all(write("engine:ollama", "gone", false), &web);
        assert!(matches!(&found[..], [Progress::Failed(why)] if why.contains("“gone”")));
        let models = Task::Models(Provider::Engine(ollama.unwrap()));
        assert!(matches!(&all(models, &web)[..], [Progress::Models(m)] if m.len() == 2));
    }
}
