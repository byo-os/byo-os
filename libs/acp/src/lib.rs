//! Talking to agents with the Agent Client Protocol, for whoever has them do something: `byo-assistant`, which
//! runs them, and `byo-agents`, which shows what they do. See `apps/agents/AGENTS-APP.md`.

pub mod agents;
pub mod asks;
pub mod compose;
pub mod engine;
mod link;
pub mod mcp;
pub mod news;
pub mod paths;
pub mod pty;
pub mod rpc;
pub mod session;
pub mod store;
pub mod tools;
pub mod words;

pub use link::{is_website, terminal_number};
