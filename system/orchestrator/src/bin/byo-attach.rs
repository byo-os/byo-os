//! `byo-attach program…` runs a program of BYO/OS from a terminal, or anywhere else where the
//! orchestrator hasn't started it. Its stdin and stdout are the socket that `BYO_SOCKET` says,
//! and stderr stays where it is. It works over SSH as well: `byo-attach ssh server ./app`.

use std::process::ExitCode;

#[cfg(unix)]
fn main() -> ExitCode {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let mut words = std::env::args_os().skip(1);
    let program = match words.next() {
        Some(word) if word != "--help" && word != "-h" => word,
        _ => {
            eprintln!("Usage: byo-attach program [arguments…]");
            return ExitCode::from(2);
        }
    };
    let Some(path) = std::env::var_os("BYO_SOCKET") else {
        eprintln!("byo-attach: BYO_SOCKET isn't set, so this isn't in a session of BYO/OS");
        return ExitCode::FAILURE;
    };
    let ends = UnixStream::connect(&path).and_then(|s| Ok((s.try_clone()?, s)));
    let (stdin, stdout) = match ends {
        Ok(ends) => ends,
        Err(e) => {
            eprintln!("byo-attach: can't connect to {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    // This becomes the program, so there is nothing in between.
    let error = Command::new(&program)
        .args(words)
        .stdin(OwnedFd::from(stdin))
        .stdout(OwnedFd::from(stdout))
        .env_remove("BYO_CLIENT")
        .exec();
    eprintln!("byo-attach: can't run {}: {error}", program.display());
    ExitCode::from(127)
}

#[cfg(not(unix))]
fn main() -> ExitCode {
    eprintln!("byo-attach: this only works on Unix");
    ExitCode::FAILURE
}
