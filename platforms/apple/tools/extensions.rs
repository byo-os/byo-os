// Resolve the portable filename database at build time, without consulting
// the build machine's desktop MIME directories.
#[allow(dead_code)]
#[path = "../../../libs/kit/src/types.rs"]
mod types;

fn main() {
    for mime in std::env::args().skip(1) {
        for pattern in types::patterns_of(&mime) {
            if let Some(extension) = pattern.strip_prefix("*.") {
                println!("{extension}\t{mime}");
            }
        }
    }
}
