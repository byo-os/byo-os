//! What kind of file something is, for its color. This only goes by its name, as nobody wants to wait until
//! millions of files were opened.

use std::collections::HashMap;

use byo_kit::tr;
use byo_kit::types;

pub const COUNT: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Videos,
    Audio,
    Images,
    Documents,
    Archives,
    Applications,
    Code,
    Data,
    Other,
}

pub type Color = [u8; 3];

impl Kind {
    /// In the order of their numbers
    pub const ALL: [Self; COUNT] = [
        Self::Videos,
        Self::Audio,
        Self::Images,
        Self::Documents,
        Self::Archives,
        Self::Applications,
        Self::Code,
        Self::Data,
        Self::Other,
    ];

    pub fn bit(self) -> u16 {
        1 << self as u16
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Videos => tr!("Videos"),
            Self::Audio => tr!("Audio"),
            Self::Images => tr!("Images"),
            Self::Documents => tr!("Documents"),
            Self::Archives => tr!("Archives and disk images"),
            Self::Applications => tr!("Applications"),
            Self::Code => tr!("Source code"),
            Self::Data => tr!("Data"),
            Self::Other => tr!("Other"),
        }
    }

    /// The colors of a `share-bar`, which can be told apart by people who see colors differently, and the
    /// class for the same one
    pub fn color(self) -> (Color, &'static str) {
        match self {
            Self::Videos => ([0x8b, 0x5c, 0xf6], "bg-violet-500"),
            Self::Audio => ([0xf4, 0x72, 0xb6], "bg-pink-400"),
            Self::Images => ([0xf5, 0x9e, 0x0b], "bg-amber-500"),
            Self::Documents => ([0x0e, 0xa5, 0xe9], "bg-sky-500"),
            Self::Archives => ([0xfd, 0xe0, 0x47], "bg-yellow-300"),
            Self::Applications => ([0xef, 0x44, 0x44], "bg-red-500"),
            Self::Code => ([0x10, 0xb9, 0x81], "bg-emerald-500"),
            Self::Data => ([0x5e, 0xea, 0xd4], "bg-teal-300"),
            Self::Other => ([0xa1, 0xa1, 0xaa], "bg-zinc-400"),
        }
    }
}

/// Ends of names that the MIME database doesn't know, or not everywhere
const OWN: [(Kind, &str); 6] = [
    (
        Kind::Applications,
        "app exe dll so dylib a o lib rlib rmeta node wasm class jar apk ipa appimage msi ko sys pyc pyd \
         framework bundle",
    ),
    (
        Kind::Archives,
        "zip gz tgz bz2 xz zst 7z rar tar lz4 lzma cab iso dmg img vmdk vdi vhd vhdx qcow qcow2 raw pkg deb \
         rpm crate whl flatpak snap sparsebundle",
    ),
    (
        Kind::Data,
        "db sqlite sqlite3 json jsonl xml yaml yml toml csv tsv parquet npy npz h5 hdf5 bin dat pack idx \
         mdb ldb sst wal log plist safetensors gguf onnx pt pth ckpt pb map",
    ),
    (
        Kind::Code,
        "c h cc cpp cxx hpp hh m mm rs go py js mjs cjs ts tsx jsx java kt swift rb php cs lua sh bash zsh \
         fish pl r scala hs ml ex erl clj dart vue svelte css scss less html htm sql wgsl glsl hlsl metal s \
         asm cmake mk gradle nix",
    ),
    (
        Kind::Documents,
        "pdf doc docx odt rtf txt md tex epub mobi azw3 xls xlsx ods ppt pptx odp pages numbers key djvu ps",
    ),
    (
        Kind::Images,
        "psd xcf ai cr2 cr3 nef arw dng raf orf rw2 heic heif icns",
    ),
];

const CODE: [&str; 3] = ["makefile", "dockerfile", "rakefile"];

/// Longer ones aren't ends of names, but a part of them.
const LONGEST: usize = 12;

fn of_type(mime: &str) -> Kind {
    let is_any = |parts: &[&str]| parts.iter().any(|p| mime.contains(p));
    match mime.split('/').next().unwrap_or_default() {
        "video" => Kind::Videos,
        "audio" => Kind::Audio,
        "image" => Kind::Images,
        _ if is_any(&[
            "officedocument",
            "opendocument",
            "msword",
            "ms-excel",
            "ms-powerpoint",
        ]) =>
        {
            Kind::Documents
        }
        "text" if mime.starts_with("text/x-") => Kind::Code,
        "text" => Kind::Documents,
        _ if is_any(&["executable", "sharedlib", "java-archive", "msdownload"]) => {
            Kind::Applications
        }
        _ if is_any(&["compress", "archive", "disk-image", "-cd-image", "package"]) => {
            Kind::Archives
        }
        _ if is_any(&["script"]) => Kind::Code,
        _ if is_any(&["json", "xml", "sqlite", "database"]) => Kind::Data,
        _ => Kind::Other,
    }
}

/// Knows what it has seen before, as most files are of a few kinds.
#[derive(Default)]
pub struct Kinds {
    known: HashMap<Vec<u8>, Kind>,
}

impl Kinds {
    pub fn of(&mut self, name: &[u8], is_program: bool) -> Kind {
        let end = name.iter().rposition(|b| *b == b'.');
        // A dot at the start says that it is hidden.
        let end = end.filter(|at| *at > 0).map(|at| &name[at + 1..]);
        let is_end = |end: &&[u8]| !end.is_empty() && end.len() <= LONGEST;
        let Some(end) = end.filter(is_end) else {
            let name = name.to_ascii_lowercase();
            return match is_program {
                _ if CODE.iter().any(|c| c.as_bytes() == name) => Kind::Code,
                true => Kind::Applications,
                false => Kind::Other,
            };
        };
        // libfoo.so.6
        if end.iter().all(u8::is_ascii_digit) && name.windows(4).any(|w| w == b".so.") {
            return Kind::Applications;
        }
        let end = end.to_ascii_lowercase();
        if let Some(kind) = self.known.get(&end) {
            return *kind;
        }
        let kind = std::str::from_utf8(&end).map_or(Kind::Other, |end| {
            let own = OWN
                .iter()
                .find(|(_, ends)| ends.split_whitespace().any(|e| e == end));
            let own = own.map(|(kind, _)| *kind);
            let other = || types::by_name(&format!("x.{end}")).map(of_type);
            own.or_else(other).unwrap_or(Kind::Other)
        });
        // Some programs give each of their files another end.
        if self.known.len() < 10_000 {
            self.known.insert(end, kind);
        }
        kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_name() {
        let mut kinds = Kinds::default();
        let mut of = |name: &str| kinds.of(name.as_bytes(), false);
        assert_eq!(of("a.mp4"), Kind::Videos);
        assert_eq!(of("A.FLAC"), Kind::Audio);
        assert_eq!(of("a.jpeg"), Kind::Images);
        assert_eq!(of("a.docx"), Kind::Documents);
        assert_eq!(of("a.tar.gz"), Kind::Archives);
        assert_eq!(of("libc.so.6"), Kind::Applications);
        assert_eq!(of("main.rs"), Kind::Code);
        assert_eq!(of("Makefile"), Kind::Code);
        assert_eq!(of("x.sqlite3"), Kind::Data);
        assert_eq!(of(".gitignore"), Kind::Other);
        assert_eq!(of("a."), Kind::Other);
        assert_eq!(of("v1.a sentence that goes on"), Kind::Other);
        assert_eq!(kinds.of(b"byo-files", true), Kind::Applications);
        assert_eq!(kinds.of(b"\xff.\xff", true), Kind::Other);
    }

    #[test]
    fn by_type() {
        let office = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
        assert_eq!(of_type(office), Kind::Documents);
        assert_eq!(of_type("image/svg+xml"), Kind::Images);
        assert_eq!(of_type("text/x-python"), Kind::Code);
        assert_eq!(of_type("application/x-shellscript"), Kind::Code);
        assert_eq!(of_type("application/x-compressed-tar"), Kind::Archives);
        assert_eq!(of_type("application/json"), Kind::Data);
        assert_eq!(of_type("application/x-foo"), Kind::Other);
    }

    #[test]
    fn each_has_a_number_and_a_color() {
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, i);
            let colors = Kind::ALL.into_iter().filter(|k| k.color() == kind.color());
            assert_eq!(colors.count(), 1);
        }
    }
}
