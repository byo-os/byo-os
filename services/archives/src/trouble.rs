//! Why something doesn't work, in the words that `byo-files` knows, see "Sources" in `FILES.md`.

use byo_kit::tr;
use std::io;

use zip::result::ZipError;

#[derive(Debug, Clone, PartialEq)]
pub struct Trouble {
    pub word: &'static str,
    pub message: Option<String>,
}

pub type Result<T = ()> = std::result::Result<T, Trouble>;

impl Trouble {
    pub fn new(word: &'static str) -> Self {
        Self {
            word,
            message: None,
        }
    }

    pub fn with(word: &'static str, message: impl Into<String>) -> Self {
        Self {
            word,
            message: Some(message.into()),
        }
    }

    pub fn damaged() -> Self {
        Self::with("damaged", tr!("This archive is damaged or incomplete"))
    }

    pub fn locked() -> Self {
        Self::with("login", tr!("This archive requires a password"))
    }

    pub fn wrong_password() -> Self {
        Self::with("login", tr!("Incorrect password"))
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::with("unsupported", message)
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        // Some decoders put their own errors into these.
        if let Some(inner) = error.get_ref().and_then(|e| e.downcast_ref::<ZipError>()) {
            return match inner {
                ZipError::InvalidPassword => Self::wrong_password(),
                _ => Self::damaged(),
            };
        }
        match error.kind() {
            io::ErrorKind::NotFound => Self::new("gone"),
            io::ErrorKind::AlreadyExists => Self::new("exists"),
            io::ErrorKind::PermissionDenied => Self::new("denied"),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::new("full"),
            io::ErrorKind::ReadOnlyFilesystem => Self::new("read-only"),
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => Self::damaged(),
            _ => Self::with(
                "failed",
                tr!("The operation couldn’t be completed: {error}", error),
            ),
        }
    }
}

impl From<ZipError> for Trouble {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) => error.into(),
            ZipError::InvalidPassword => Self::wrong_password(),
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Self::locked(),
            ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
                Self::unsupported(tr!("This archive uses features that aren’t supported"))
            }
            _ => Self::damaged(),
        }
    }
}

impl From<sevenz_rust2::Error> for Trouble {
    fn from(error: sevenz_rust2::Error) -> Self {
        use sevenz_rust2::Error;
        match error {
            Error::Io(error, _) | Error::FileOpen(error, _) => error.into(),
            Error::PasswordRequired => Self::locked(),
            Error::MaybeBadPassword(_) => Self::wrong_password(),
            Error::UnsupportedVersion { .. }
            | Error::ExternalUnsupported
            | Error::UnsupportedCompressionMethod(_)
            | Error::MaxMemLimited { .. }
            | Error::Unsupported(_) => {
                Self::unsupported(tr!("This archive uses features that aren’t supported"))
            }
            _ => Self::damaged(),
        }
    }
}
