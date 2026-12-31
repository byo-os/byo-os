/// What programs say with `ESC ] 9 ; 4 ; state ; percent ST`, as cargo and systemd do: the state,
/// and how far it is
pub type Progress = (&'static str, Option<u8>);

/// The emulator doesn't know that sequence, so this looks for it.
#[derive(Debug, Default)]
pub struct ProgressReader {
    /// The beginning of one that isn't complete yet
    seen: Vec<u8>,
    pub new: Option<Progress>,
}

impl ProgressReader {
    const START: &'static [u8] = b"\x1b]9;4;";
    const MOST: usize = 24;

    pub fn read(&mut self, data: &[u8]) {
        // Nearly everything has none.
        if self.seen.is_empty() && !data.contains(&0x1b) {
            return;
        }
        for &byte in data {
            let at = self.seen.len();
            if at < Self::START.len() {
                if byte != Self::START[at] {
                    self.seen.clear();
                }
                if byte == Self::START[self.seen.len()] {
                    self.seen.push(byte);
                }
            } else if matches!(byte, 0x07 | 0x1b) {
                let text = String::from_utf8_lossy(&self.seen[Self::START.len()..]).into_owned();
                self.new = parse_progress(&text).or(self.new);
                self.seen.clear();
                if byte == 0x1b {
                    self.seen.push(byte);
                }
            } else if at < Self::MOST {
                self.seen.push(byte);
            } else {
                self.seen.clear();
            }
        }
    }
}

fn parse_progress(text: &str) -> Option<Progress> {
    let (state, percent) = text.split_once(';').unwrap_or((text, ""));
    let percent = percent.parse().ok().map(|p: u32| p.min(100) as u8);
    Some(match state {
        "0" => ("none", None),
        "1" => ("running", Some(percent.unwrap_or(0))),
        "2" => ("failed", percent),
        "3" => ("running", None),
        "4" => ("paused", percent),
        _ => return None,
    })
}
