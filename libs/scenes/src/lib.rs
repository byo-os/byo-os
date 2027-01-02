//! Pictures that are drawn by code: [`walls`] for behind everything, and [`savers`] for when nobody is there.
//!
//! It knows nothing about the protocol, files or the network, so the same code draws them full screen, in the
//! settings, and in the tests. See `SCENES.md`.

/// A text for people, which `byo-strings` finds by this. Whoever shows it gets the translation from the domain `byo-scenes`.
macro_rules! tr_later {
    ($text:literal) => {
        $text
    };
    // What it is, if the English word alone could be something else, as in `byo-kit`
    ($context:literal, $text:literal) => {
        concat!($context, "\u{4}", $text)
    };
}

/// The same for one and for several, whose number is `{count}`
macro_rules! trn {
    ($one:literal, $many:literal) => {
        ($one, $many)
    };
}

pub mod draw;
pub mod logo;
pub mod noise;
pub mod pictures;
pub mod savers;
pub mod solid;
pub mod text;
pub mod walls;
