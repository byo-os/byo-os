//! Where programs can attach themselves that the orchestrator hasn't started, such as those that
//! someone runs in a terminal. They speak the same protocol over a socket, instead of over their
//! stdin and stdout, and have no access to others.
//!
//! Only the same person can connect to it, or root.

use std::io;
use std::path::{Path, PathBuf};

use tokio::net::{UnixListener, UnixStream};

/// The variable that says where it is.
pub const VARIABLE: &str = "BYO_SOCKET";

/// What names of attached programs begin with.
pub const PREFIX: &str = "attached-";

pub struct Door {
    listener: UnixListener,
    path: PathBuf,
}

impl Door {
    /// In the folder for such things, if there is one.
    pub fn open_default() -> io::Result<Self> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let folder = folder.filter(|f| f.is_absolute());
        let folder = folder.ok_or_else(|| io::Error::other("there is no XDG_RUNTIME_DIR"))?;
        Self::open(&folder.join("byo-os"), &std::process::id().to_string())
    }

    pub fn open(folder: &Path, name: &str) -> io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        let path = folder.join(name);
        // One that had the same number before may have left it there.
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o600))?;
        Ok(Self { listener, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Wait for the next one. It can be cancelled.
    pub async fn accept(&self) -> UnixStream {
        // SAFETY: This only returns a number.
        let own = unsafe { libc::geteuid() };
        loop {
            match self.listener.accept().await {
                Ok((stream, _)) => match stream.peer_cred() {
                    Ok(peer) if peer.uid() == own || peer.uid() == 0 => return stream,
                    Ok(peer) => tracing::warn!("user {} may not attach programs", peer.uid()),
                    Err(e) => tracing::warn!("can't tell who attaches a program: {e}"),
                },
                Err(e) => {
                    // There may be too many files open, which takes a while to get better.
                    tracing::warn!("can't attach a program: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
