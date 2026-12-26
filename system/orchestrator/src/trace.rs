//! Where a program was when it crashed, if `systemd-coredump` has kept that.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// It has to read all that the program had in memory first.
const PATIENCE: Duration = Duration::from_secs(60);

/// The stack of the thread that crashed. This waits until there is one, and calls `wait` once
/// if it isn't there at once.
pub fn of_process(pid: u32, wait: impl FnOnce()) -> Option<String> {
    let until = Instant::now() + PATIENCE;
    let mut wait = Some(wait);
    loop {
        let mut command = Command::new("coredumpctl");
        // Others may have had the same ID before.
        command.args(["info", "--no-pager", "-1", "--since=-5min"]);
        command.arg(pid.to_string());
        let output = command.stdin(Stdio::null()).output().ok()?;
        let info = String::from_utf8_lossy(&output.stdout);
        if info.contains(" PID: ") {
            return stack(&info);
        }
        if Instant::now() > until {
            return None;
        }
        if let Some(wait) = wait.take() {
            wait();
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The first one is that of the thread that crashed. The rest is about the computer, and other
/// threads.
fn stack(info: &str) -> Option<String> {
    let lines = info.lines().map(str::trim);
    let lines = lines.skip_while(|l| !l.starts_with("Stack trace of thread"));
    let frames: Vec<&str> = lines.skip(1).take_while(|l| l.starts_with('#')).collect();
    (!frames.is_empty()).then(|| frames.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_thread_that_crashed() {
        let info = "           PID: 1377 (lin)
       Message: Process 1377 (lin) of user 0 dumped core.
                
                Module libx.so from deb x-1.0
                Stack trace of thread 1377:
                #0  0x0000555ffd36e214 n/a (/x/lin + 0x1214)
                #1  0x00007f2a7362a1ca __libc_start_call_main (libc.so.6 + 0x2a1ca)
                
                Stack trace of thread 1378:
                #0  0x00007f2a73698d71 n/a (libc.so.6 + 0x98d71)
                ELF object binary architecture: AMD x86-64
";
        assert_eq!(
            stack(info).unwrap(),
            "#0  0x0000555ffd36e214 n/a (/x/lin + 0x1214)\n\
             #1  0x00007f2a7362a1ca __libc_start_call_main (libc.so.6 + 0x2a1ca)"
        );
        // The core was too large, or is gone.
        assert_eq!(
            stack("PID: 1 (x)\nMessage: Process 1 (x) dumped core."),
            None
        );
    }
}
