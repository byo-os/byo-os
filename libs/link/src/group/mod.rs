//! Groups that are the same for everyone in them: families, households and teams. See `LINK.md` for the rules.
//!
//! A group is a log like that of an account. Its members are accounts, and devices sign for them. Which devices those are is in the log of
//! the group itself, so all come to the same result, whether or not they know the accounts of each other.

mod all;
mod log;
mod operation;
mod state;
#[cfg(test)]
mod tests;

pub use all::{Groups, Need};
pub use log::{Entry, Group, Me, Sync, What};
pub use operation::{About, Card, Rule};
pub use state::{Invited, Member, Question, State};

/// The most operations of a group. A quarter is kept for what matters most: removing someone, roles and keys.
pub const MOST_OPERATIONS: usize = 2048;
/// All together.
pub const LARGEST_LOG: usize = 24 << 20;
/// Members and those that are invited.
pub const MOST_MEMBERS: usize = 64;
/// Of all members together, and of one.
pub const MOST_DEVICES: usize = 128;
pub const MOST_DEVICES_EACH: usize = 16;
/// Questions of a child that nobody has answered.
pub const MOST_QUESTIONS: usize = 20;
/// Operations of someone who isn't an organizer.
const MOST_EACH: usize = MOST_OPERATIONS / 4;
/// How often one device can take back what others did, and all together.
const MOST_STRIKES: usize = 24;
const MOST_STRIKES_IN_ALL: usize = 256;
