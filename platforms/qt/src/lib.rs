//! Qt Quick host for one embedded application. Call run on the GUI thread.
#[cfg(feature = "qt")]
mod quick;
#[cfg(feature = "qt")]
pub use quick::run;

// Qt creates and destroys its event dispatcher on the process main thread.
#[cfg(test)]
fn main() {
    #[cfg(feature = "qt")]
    quick::check();
}
