//! A web server for one folder, only for this computer. Files opened from a disk can't share memory between threads.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Result;

const ADDRESS: &str = "127.0.0.1:8080";

/// So long may a browser take to say what it wants.
const PATIENCE: Duration = Duration::from_secs(5);

/// What a browser has to know about a file
fn type_of(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

/// The file for an address, if it is in the folder
pub fn file_for(folder: &Path, address: &str) -> Option<PathBuf> {
    let path = address.split(['?', '#']).next()?.strip_prefix('/')?;
    let path = decode(path)?;
    let path = if path.is_empty() { "index.html" } else { &path };
    // Links to outside of it count as outside, too.
    let file = folder.join(path).canonicalize().ok()?;
    let is_inside = file.starts_with(folder.canonicalize().ok()?);
    (is_inside && file.is_file()).then_some(file)
}

/// Takes `%20` and so on apart.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, others)) = rest.split_first() {
        rest = others;
        if first != b'%' {
            bytes.push(first);
            continue;
        }
        let digits = std::str::from_utf8(rest.get(..2)?).ok()?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        rest = &rest[2..];
    }
    String::from_utf8(bytes).ok()
}

fn answer(mut stream: &TcpStream, folder: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    let mut lines = BufReader::new(stream).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    // Without reading all of it, the browser could lose the answer.
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let address = first.strip_prefix("GET ").and_then(|l| l.split(' ').next());
    let file = address.and_then(|a| file_for(folder, a));
    let (status, kind, content) = match file {
        Some(file) => ("200 OK", type_of(&file), std::fs::read(&file)?),
        None => ("404 Not Found", "text/plain", b"Not found".to_vec()),
    };
    // The two in the middle allow it to share memory.
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\n\
         Cache-Control: no-cache\r\nConnection: close\r\n\r\n",
        content.len()
    )?;
    stream.write_all(&content)
}

/// Until someone ends it with Ctrl+C
pub fn serve(folder: &Path) -> Result<()> {
    let wrong = |e| format!("Nothing can be offered at {ADDRESS}: {e}");
    let listener = TcpListener::bind(ADDRESS).map_err(wrong)?;
    println!("Open http://{ADDRESS} in a browser. Ctrl+C ends it.");
    for stream in listener.incoming().flatten() {
        let folder = folder.to_owned();
        std::thread::spawn(move || {
            // The browser has closed it.
            let _ = answer(&stream, &folder);
        });
    }
    Ok(())
}
