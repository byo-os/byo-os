// Compiled into each iOS controller library. One started instance per
// controller, retained across app switches. No process-wide dup2.
mod apple_io {
    use std::{fs::File, sync::OnceLock};
    pub static ARGUMENTS: OnceLock<Vec<String>> = OnceLock::new();
    #[allow(dead_code)]
    pub fn arguments() -> std::vec::IntoIter<String> {
        ARGUMENTS.get().unwrap().clone().into_iter()
    }
    pub static IN: OnceLock<File> = OnceLock::new();
    pub static OUT: OnceLock<File> = OnceLock::new();
    #[allow(dead_code)]
    pub fn exit(status: i32) -> ! {
        std::panic::resume_unwind(Box::new(status))
    }
    pub fn input() -> &'static File {
        IN.get().unwrap()
    }
    pub fn output() -> &'static File {
        OUT.get().unwrap()
    }
}

pub fn run_embedded(input: std::fs::File, output: std::fs::File, args: &[String]) {
    if apple_io::IN.set(input).is_err() || apple_io::OUT.set(output).is_err() {
        return;
    }
    let _ = apple_io::ARGUMENTS.set(args.to_vec());
    let _ = main();
}
