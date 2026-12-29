//! `byo-store` keeps the backups of others, without being able to read them. It speaks the REST API of restic, on streams that
//! someone else has checked and opened. See “The store” in `BACKUP.md`.

pub mod http;
pub mod names;
pub mod serve;
pub mod shelf;
#[cfg(test)]
mod tests;

/// The hexadecimal digits of something, in small letters
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}
