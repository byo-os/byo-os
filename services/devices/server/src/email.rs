//! Emails with codes, sent by `curl`. The password goes to it over stdin, so nobody sees it in the list of processes.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use byo_kit::{component, files, web};

use crate::settings::Mail;

/// Only simple ones, as they go into the settings of another program and a header
pub fn is_address(address: &str) -> bool {
    let is_fine =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '%' | '\'');
    let Some((name, host)) = address.split_once('@') else {
        return false;
    };
    let is_host =
        host.contains('.') && !host.starts_with(['.', '-']) && !host.ends_with(['.', '-']);
    address.len() <= 254
        && !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name.chars().all(is_fine)
        && is_host
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

fn message(from: &str, to: &str, host: &str, code: &str) -> String {
    let (first, last) = code.split_at(code.len() / 2);
    format!(
        "From: <{from}>\r\n\
         To: <{to}>\r\n\
         Subject: Code for your account at {host}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Auto-Submitted: auto-generated\r\n\
         \r\n\
         Your code is {first} {last}. It works for 15 minutes.\r\n\
         \r\n\
         A new device wants to get back in to your account at {host}, and has entered your password. If that wasn't you, \
         don't give this code to anyone, and choose another password in Settings on one of your devices.\r\n"
    )
}

fn settings(mail: &Mail, password: Option<&str>, to: &str, file: &Path) -> String {
    let mut lines = vec![
        format!("url = {}", web::quoted(&mail.server)),
        format!("mail-from = {}", web::quoted(&mail.from)),
        format!("mail-rcpt = {}", web::quoted(to)),
        format!("upload-file = {}", web::quoted(&file.to_string_lossy())),
        // Without encryption, it isn't sent at all.
        "ssl-reqd".into(),
        "proto = \"=smtp,smtps\"".into(),
        "connect-timeout = 15".into(),
        "max-time = 60".into(),
        "silent".into(),
        "show-error".into(),
    ];
    if let Some(password) = password {
        let user = format!("{}:{password}", mail.user);
        lines.push(format!("user = {}", web::quoted(&user)));
    }
    lines.join("\n")
}

/// Gone when it is dropped
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Send a code. This waits for the other server.
pub fn send(mail: &Mail, folder: &Path, host: &str, to: &str, code: &str) -> Result<(), String> {
    if !is_address(to) {
        return Err("the address can’t be used".into());
    }
    let password = match &mail.password_file {
        Some(path) => {
            let text = std::fs::read_to_string(path);
            Some(text.map_err(|e| format!("the file with the password can’t be read: {e}"))?)
        }
        None => None,
    };
    let password = password
        .as_deref()
        .map(|p| p.trim_end_matches(['\r', '\n']));
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let draft = Draft(folder.join(format!("mail-{:016x}", u64::from_ne_bytes(random))));
    files::store(&draft.0, message(&mail.from, to, host, code)).map_err(|e| e.to_string())?;
    let curl = component::program("curl").ok_or("the program curl isn’t installed")?;
    let mut child = Command::new(curl)
        // First, so that it reads no other settings
        .args(["--disable", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl can’t be started: {e}"))?;
    let settings = settings(mail, password, to, &draft.0);
    let written = child
        .stdin
        .take()
        .map(|mut i| i.write_all(settings.as_bytes()));
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if let Some(Err(e)) = written {
        return Err(e.to_string());
    }
    match output.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for fine in ["ana@example.org", "a.b+c@mail.example.org"] {
            assert!(is_address(fine), "{fine}");
        }
        for wrong in [
            "",
            "ana",
            "ana@",
            "@example.org",
            "ana@host",
            "a b@example.org",
            "-a@example.org",
        ] {
            assert!(!is_address(wrong), "{wrong}");
        }
        assert!(!is_address("ana@example.org\r\nBcc: eve@example.org"));
        assert!(!is_address("ana@example.org>"));
        assert!(!is_address("a@b@example.org"));
    }

    #[test]
    fn what_curl_gets() {
        let mail = Mail {
            server: "smtps://smtp.example.org".into(),
            from: "devices@example.org".into(),
            user: "devices".into(),
            password_file: None,
        };
        let text = settings(
            &mail,
            Some("a\"b\\c"),
            "ana@example.org",
            Path::new("/tmp/mail"),
        );
        assert!(text.contains("ssl-reqd"), "{text}");
        assert!(text.contains(r#"user = "devices:a\"b\\c""#), "{text}");
        assert!(message("a@b.c", "d@e.f", "h", "12345678").contains("1234 5678"));
    }
}
