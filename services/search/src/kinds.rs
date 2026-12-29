//! What kinds of things there are, and how the text in a file can be read.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Kind {
    Other = 0,
    Folder = 1,
    Text = 2,
    Code = 3,
    Pdf = 4,
    Document = 5,
    Sheet = 6,
    Slides = 7,
    Book = 8,
    Image = 9,
    Music = 10,
    Video = 11,
    Archive = 12,
    Font = 13,
    // Those of apps
    Mail = 20,
    Contact = 21,
    Event = 22,
    Reminder = 23,
    Bookmark = 24,
    History = 25,
    Setting = 26,
    Message = 27,
    Item = 28,
}

const ALL: [Kind; 23] = [
    Kind::Other,
    Kind::Folder,
    Kind::Text,
    Kind::Code,
    Kind::Pdf,
    Kind::Document,
    Kind::Sheet,
    Kind::Slides,
    Kind::Book,
    Kind::Image,
    Kind::Music,
    Kind::Video,
    Kind::Archive,
    Kind::Font,
    Kind::Mail,
    Kind::Contact,
    Kind::Event,
    Kind::Reminder,
    Kind::Bookmark,
    Kind::History,
    Kind::Setting,
    Kind::Message,
    Kind::Item,
];

impl Kind {
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: i64) -> Self {
        let found = ALL.iter().find(|k| i64::from(k.code()) == code);
        found.copied().unwrap_or(Self::Other)
    }

    /// What it is called in the protocol
    pub fn name(self) -> &'static str {
        match self {
            Self::Other => "file",
            Self::Folder => "folder",
            Self::Text => "text",
            Self::Code => "code",
            Self::Pdf => "pdf",
            Self::Document => "document",
            Self::Sheet => "spreadsheet",
            Self::Slides => "presentation",
            Self::Book => "book",
            Self::Image => "image",
            Self::Music => "music",
            Self::Video => "video",
            Self::Archive => "archive",
            Self::Font => "font",
            Self::Mail => "mail",
            Self::Contact => "contact",
            Self::Event => "event",
            Self::Reminder => "reminder",
            Self::Bookmark => "bookmark",
            Self::History => "history",
            Self::Setting => "setting",
            Self::Message => "message",
            Self::Item => "item",
        }
    }

    /// That of something that an app has. Apps can't have files.
    pub fn of_item(name: &str) -> Self {
        let found = ALL.iter().find(|k| !k.is_file() && k.name() == name);
        found.copied().unwrap_or(Self::Item)
    }

    pub fn is_file(self) -> bool {
        self.code() < 20
    }

    /// By the end of its name
    pub fn of_file(name: &str) -> Self {
        let Some(end) = end_of(name) else {
            return Self::Other;
        };
        match end.as_str() {
            "txt" | "md" | "markdown" | "rst" | "org" | "tex" | "log" | "rtf" | "srt" | "vtt"
            | "adoc" => Self::Text,
            "rs" | "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" | "m" | "mm" | "py" | "js" | "mjs"
            | "cjs" | "ts" | "tsx" | "jsx" | "go" | "java" | "kt" | "kts" | "swift" | "rb"
            | "php" | "pl" | "lua" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "sql"
            | "css" | "scss" | "less" | "json" | "jsonl" | "toml" | "yaml" | "yml" | "xml"
            | "ini" | "conf" | "cfg" | "cmake" | "mk" | "cs" | "fs" | "hs" | "ml" | "ex"
            | "exs" | "erl" | "clj" | "scala" | "r" | "jl" | "dart" | "zig" | "nim" | "vim"
            | "el" | "lisp" | "asm" | "s" | "glsl" | "wgsl" | "diff" | "patch" | "proto"
            | "graphql" | "vue" | "svelte" | "nix" | "tf" | "gradle" | "desktop" | "service" => {
                Self::Code
            }
            "pdf" => Self::Pdf,
            "docx" | "doc" | "odt" | "ott" | "pages" | "html" | "htm" | "xhtml" => Self::Document,
            "xlsx" | "xls" | "ods" | "numbers" | "csv" | "tsv" => Self::Sheet,
            "pptx" | "ppt" | "odp" | "key" => Self::Slides,
            "epub" | "mobi" | "azw3" | "fb2" | "djvu" => Self::Book,
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "tif" | "tiff"
            | "bmp" | "svg" | "ico" | "jxl" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf"
            | "psd" | "xcf" | "kra" => Self::Image,
            "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "wma" | "aiff"
            | "m4b" => Self::Music,
            "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "mpg" | "mpeg" | "ogv" | "wmv"
            | "3gp" => Self::Video,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "iso" | "dmg"
            | "cab" => Self::Archive,
            "ttf" | "otf" | "ttc" | "woff" | "woff2" => Self::Font,
            _ => Self::Other,
        }
    }

    /// What people write after `kind:`, also in the plural
    pub fn parse(word: &str) -> Option<&'static [Self]> {
        let word = word.to_lowercase();
        Some(match word.as_str() {
            "folder" | "folders" => &[Self::Folder],
            "text" | "texts" | "txt" | "note" | "notes" => &[Self::Text],
            "code" | "source" => &[Self::Code],
            "pdf" | "pdfs" => &[Self::Pdf],
            "document" | "documents" | "doc" | "docs" => {
                &[Self::Document, Self::Pdf, Self::Text, Self::Book]
            }
            "spreadsheet" | "spreadsheets" | "sheet" | "sheets" | "table" | "tables" => {
                &[Self::Sheet]
            }
            "presentation" | "presentations" | "slides" => &[Self::Slides],
            "book" | "books" | "ebook" | "ebooks" => &[Self::Book],
            "image" | "images" | "picture" | "pictures" | "photo" | "photos" => &[Self::Image],
            "music" | "song" | "songs" | "audio" => &[Self::Music],
            "video" | "videos" | "movie" | "movies" => &[Self::Video],
            "archive" | "archives" => &[Self::Archive],
            "font" | "fonts" => &[Self::Font],
            "mail" | "mails" | "email" | "emails" => &[Self::Mail],
            "contact" | "contacts" | "person" | "people" => &[Self::Contact],
            "event" | "events" | "appointment" | "appointments" => &[Self::Event],
            "reminder" | "reminders" | "todo" | "todos" => &[Self::Reminder],
            "bookmark" | "bookmarks" => &[Self::Bookmark],
            "history" | "website" | "websites" => &[Self::History, Self::Bookmark],
            "setting" | "settings" => &[Self::Setting],
            "message" | "messages" => &[Self::Message],
            _ => return None,
        })
    }

    /// How much more or less it is wanted than others that fit as well
    pub fn bonus(self) -> f64 {
        match self {
            Self::Setting | Self::Contact => 15.0,
            Self::Folder => 5.0,
            Self::Code => -10.0,
            _ => 0.0,
        }
    }
}

/// What is after the last dot, in small letters
pub fn end_of(name: &str) -> Option<String> {
    let (start, end) = name.rsplit_once('.')?;
    (!start.is_empty() && !end.is_empty() && end.len() <= 14).then(|| end.to_ascii_lowercase())
}

/// How the text of a file is read. Its number is kept with what was read, and so is its version: if it reads more than
/// before, only its files are read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Plain,
    Html,
    Office,
    Book,
    Pdf,
    Image,
    Media,
}

pub const READERS: [Reader; 7] = [
    Reader::Plain,
    Reader::Html,
    Reader::Office,
    Reader::Book,
    Reader::Pdf,
    Reader::Image,
    Reader::Media,
];

impl Reader {
    pub fn number(self) -> u8 {
        match self {
            Self::Plain => 1,
            Self::Html => 2,
            Self::Office => 3,
            Self::Book => 4,
            Self::Pdf => 5,
            Self::Image => 6,
            Self::Media => 7,
        }
    }

    pub fn from_number(number: u8) -> Option<Self> {
        READERS.into_iter().find(|r| r.number() == number)
    }

    /// The number, and which version of it this is
    pub fn stamp(self) -> i64 {
        let version = 1;
        i64::from(self.number()) * 1000 + version
    }

    /// The program that it needs
    pub fn program(self) -> Option<&'static str> {
        match self {
            Self::Pdf => Some("pdftotext"),
            Self::Media => Some("ffprobe"),
            _ => None,
        }
    }

    /// Whether the text is kept, as it takes too long to read it again for the words around what was found
    pub fn keeps_text(self) -> bool {
        matches!(self, Self::Html | Self::Office | Self::Book | Self::Pdf)
    }

    /// Whether only some facts are read, so it doesn't matter how large the file is
    pub fn is_quick(self) -> bool {
        matches!(self, Self::Image | Self::Media)
    }

    pub fn of_file(name: &str) -> Option<Self> {
        let end = end_of(name);
        let kind = Kind::of_file(name);
        Some(match (kind, end.as_deref()) {
            // Their raw text is full of codes.
            (_, Some("rtf" | "doc" | "xls" | "ppt" | "pages" | "numbers" | "key")) => return None,
            (_, Some("html" | "htm" | "xhtml")) => Self::Html,
            (_, Some("docx" | "odt" | "ott" | "xlsx" | "ods" | "pptx" | "odp")) => Self::Office,
            (_, Some("epub")) => Self::Book,
            (_, Some("csv" | "tsv")) | (Kind::Text | Kind::Code, _) => Self::Plain,
            (Kind::Pdf, _) => Self::Pdf,
            (_, Some("jpg" | "jpeg" | "tif" | "tiff" | "dng" | "png" | "webp")) => Self::Image,
            (Kind::Music | Kind::Video, _) => Self::Media,
            (Kind::Other, None) if is_known(name) => Self::Plain,
            _ => return None,
        })
    }
}

/// Files with text that have no ending
fn is_known(name: &str) -> bool {
    matches!(
        name,
        "README"
            | "LICENSE"
            | "COPYING"
            | "Makefile"
            | "Dockerfile"
            | "TODO"
            | "CHANGELOG"
            | "NOTES"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_files() {
        assert_eq!(Kind::of_file("a.TXT"), Kind::Text);
        assert_eq!(Kind::of_file("a.tar.gz"), Kind::Archive);
        assert_eq!(Kind::of_file(".pdf"), Kind::Other);
        assert_eq!(Kind::of_file("pdf"), Kind::Other);
        for kind in ALL {
            assert_eq!(Kind::from_code(i64::from(kind.code())), kind);
        }
        // An app can't pretend to have files.
        assert_eq!(Kind::of_item("pdf"), Kind::Item);
        assert_eq!(Kind::of_item("mail"), Kind::Mail);
    }

    #[test]
    fn who_reads_them() {
        assert_eq!(Reader::of_file("a.md"), Some(Reader::Plain));
        assert_eq!(Reader::of_file("Makefile"), Some(Reader::Plain));
        assert_eq!(Reader::of_file("a.html"), Some(Reader::Html));
        assert_eq!(Reader::of_file("a.xlsx"), Some(Reader::Office));
        for name in ["a.zip", "a.cue", "a.doc", "secrets.kdbx", "a", "a.key"] {
            assert_eq!(Reader::of_file(name), None, "{name}");
        }
        for reader in READERS {
            assert_eq!(Reader::from_number(reader.number()), Some(reader));
        }
    }
}
