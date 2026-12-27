//! Programs that run models on this computer, and where to find them, from their documentation in December 2026.

/// How they are talked to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// With its own API, which says more
    Ollama,
    /// That of OpenAI with `/v1`, which nearly all have
    OpenAi,
}

#[derive(Debug, PartialEq)]
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub ports: &'static [u16],
    /// What its list of models says who has them. Without it, something else could be at a port that many use.
    pub owner: Option<&'static str>,
    /// It can also pass text on to companies, and nobody can see from outside whether it does.
    pub passes_on: bool,
    pub website: &'static str,
}

const fn engine(
    id: &'static str,
    name: &'static str,
    ports: &'static [u16],
    owner: Option<&'static str>,
    website: &'static str,
) -> Engine {
    Engine {
        id,
        name,
        kind: Kind::OpenAi,
        ports,
        owner,
        passes_on: false,
        website,
    }
}

pub static ENGINES: [Engine; 6] = [
    Engine {
        kind: Kind::Ollama,
        ..engine("ollama", "Ollama", &[11434], None, "https://ollama.com")
    },
    engine(
        "lmstudio",
        "LM Studio",
        &[1234],
        None,
        "https://lmstudio.ai",
    ),
    engine(
        "llama",
        "llama.cpp",
        // The second one was its port for years, and still is in many guides.
        &[9931, 8080],
        Some("llamacpp"),
        "https://github.com/ggml-org/llama.cpp",
    ),
    Engine {
        passes_on: true,
        ..engine("jan", "Jan", &[1337], None, "https://jan.ai")
    },
    engine(
        "mlx",
        "MLX LM",
        &[8080],
        Some(""),
        "https://github.com/ml-explore/mlx-lm",
    ),
    engine(
        "vllm",
        "vLLM",
        &[8000],
        Some("vllm"),
        "https://docs.vllm.ai",
    ),
];

pub fn find(id: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|e| e.id == id)
}

/// Which company gets what is said to an agent. Agents can be set up for others, which nobody can see from outside.
pub fn company(agent: &str) -> Option<&'static str> {
    Some(match agent {
        "claude" => "Anthropic",
        "codex" => "OpenAI",
        "agy" => "Google",
        "grok" => "xAI",
        _ => return None,
    })
}
