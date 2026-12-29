//! What `ffprobe` says about music and videos.

use serde_json::Value;

use super::Extract;

pub fn read(data: &[u8]) -> Result<Extract, String> {
    let all: Value = serde_json::from_slice(data).map_err(|_| "ffprobe said nothing".to_owned())?;
    let format = &all["format"];
    let seconds = format["duration"]
        .as_str()
        .and_then(|d| d.parse::<f64>().ok());
    let mut found = Extract {
        seconds: seconds
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(|s| s as i64),
        ..Extract::default()
    };
    let tags = format["tags"].as_object();
    for (name, value) in tags.into_iter().flatten().take(100) {
        let Some(value) = value.as_str() else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "title" => value.clone_into(&mut found.title),
            "artist" | "author" | "album_artist" | "composer" => {
                if !found.author.contains(value) {
                    found.author += value;
                    found.author.push('\n');
                }
            }
            "album" | "show" | "genre" | "comment" | "description" | "synopsis" => {
                found.text += value;
                found.text.push('\n');
            }
            _ => {}
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        let found = read(
            br#"{"format":{"duration":"61.5","tags":{"TITLE":"Song","artist":"Ana","album_artist":"Ana","album":"All","n":1}}}"#,
        )
        .unwrap();
        assert_eq!((found.seconds, found.title.as_str()), (Some(61), "Song"));
        assert_eq!(
            (found.author.as_str(), found.text.as_str()),
            ("Ana\n", "All\n")
        );
        assert!(read(b"").is_err());
        assert_eq!(read(b"[]").unwrap(), Extract::default());
    }
}
