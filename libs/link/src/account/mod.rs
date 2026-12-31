//! Accounts: which devices belong together, as a log of signed operations. See `LINK.md` for the rules.

mod log;
mod operation;
mod state;
#[cfg(test)]
mod tests;

pub use log::{Entry, Era, Inserted, Log, Packed, Report, Sync, What};
pub(crate) use operation::Aim;
pub use operation::{Added, Certificate, Change, Device, Info, KINDS, Server, Signer};
pub use operation::{TRIAL, TRIAL_HOST, is_relay, url_of};
pub use state::{KeyState, State};

/// The most operations of an era, of which a quarter is kept for removing devices and for new keys. So nobody can keep a device from being
/// removed by filling the log.
pub const MOST_OPERATIONS: usize = 1024;
/// How often someone can get back in to an account.
pub const MOST_ERAS: usize = 16;
/// The most devices that an account can have.
pub const MOST_DEVICES: usize = 64;
/// How often one device can take back what others did: remove them, or exchange its own keys. Each has to be weighed against all others.
pub const MOST_STRIKES: usize = 24;
/// How often all devices together can, in an era.
pub const MOST_STRIKES_IN_ALL: usize = 256;
/// The largest operation, without its signature: the key of an account with 64 devices has about 110 KB.
pub const LARGEST_OPERATION: usize = 160 << 10;
/// With it. Those of the recovery key have 30 KB.
pub const LARGEST_SIGNED: usize = LARGEST_OPERATION + (32 << 10);
/// All of an era together.
pub const LARGEST_LOG: usize = 12 << 20;
