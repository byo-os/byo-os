//! What Homebrew knows about what it has installed: the formula as it was then, and a list of parts (`sbom.spdx.json`).

use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Formula {
    pub license: String,
    pub homepage: String,
    pub summary: String,
}

/// How deep a license can be in others
const DEEPEST: usize = 16;

/// The text of the first string in a line of Ruby
fn string(text: &str) -> Option<String> {
    match tokens(text).into_iter().next()? {
        Token::Text(text) => Some(text),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Text(String),
    /// `:public_domain`, `any_of:` or `with:`
    Name(String),
    Sign(char),
}

/// Only what a license can consist of. Everything else ends it.
fn tokens(text: &str) -> Vec<Token> {
    let mut all = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => text.extend(chars.next()),
                        c => text.push(c),
                    }
                }
                all.push(Token::Text(text));
            }
            '[' | ']' | '{' | '}' | '=' => all.push(Token::Sign(c)),
            '#' => while chars.next_if(|c| *c != '\n').is_some() {},
            c if c.is_whitespace() || matches!(c, ',' | ':' | '>') => {}
            c if c.is_ascii_alphabetic() => {
                let mut name = String::from(c);
                while let Some(c) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
                    name.push(c);
                }
                all.push(Token::Name(name));
            }
            _ => break,
        }
    }
    all
}

type Tokens<'a> = std::iter::Peekable<std::slice::Iter<'a, Token>>;

fn all_in_list(tokens: &mut Tokens, operator: &str, depth: usize) -> Option<String> {
    tokens.next_if(|t| **t == Token::Sign('['))?;
    let mut parts = Vec::new();
    while tokens.next_if(|t| **t == Token::Sign(']')).is_none() {
        let part = value(tokens, depth + 1)?;
        parts.push(match part.contains(" OR ") || part.contains(" AND ") {
            true => format!("({part})"),
            false => part,
        });
    }
    (!parts.is_empty()).then(|| parts.join(operator))
}

/// `"MIT"`, `any_of: […]`, `{ all_of: […] }`, `"GPL-2.0-only" => { with: "Classpath-exception-2.0" }` or `:public_domain`
fn value(tokens: &mut Tokens, depth: usize) -> Option<String> {
    if depth > DEEPEST {
        return None;
    }
    match tokens.next()? {
        Token::Text(id) => {
            if tokens.next_if(|t| **t == Token::Sign('=')).is_none() {
                return Some(id.clone());
            }
            tokens.next_if(|t| **t == Token::Sign('{'))?;
            tokens.next_if(|t| **t == Token::Name("with".into()))?;
            let Token::Text(exception) = tokens.next()? else {
                return None;
            };
            tokens.next_if(|t| **t == Token::Sign('}'))?;
            Some(format!("{id} WITH {exception}"))
        }
        Token::Name(name) => match name.as_str() {
            "any_of" => all_in_list(tokens, " OR ", depth),
            "all_of" => all_in_list(tokens, " AND ", depth),
            "public_domain" => Some("public-domain".to_owned()),
            _ => None,
        },
        Token::Sign('{') => {
            let inside = value(tokens, depth + 1)?;
            tokens.next_if(|t| **t == Token::Sign('}'))?;
            Some(inside)
        }
        Token::Sign(_) => None,
    }
}

/// What a formula says at its top. It is a program in Ruby, of which this only looks at a few lines.
pub fn formula(text: &str) -> Formula {
    let mut found = Formula::default();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        // What is further inside is about something else, such as other files that it needs.
        let Some(inside) = line.strip_prefix("  ").filter(|l| !l.starts_with(' ')) else {
            continue;
        };
        let after = |name: &str| inside.strip_prefix(name)?.strip_prefix(' ');
        if let Some(rest) = after("desc").filter(|_| found.summary.is_empty()) {
            found.summary = string(rest).unwrap_or_default();
        } else if let Some(rest) = after("homepage").filter(|_| found.homepage.is_empty()) {
            found.homepage = string(rest).unwrap_or_default();
        } else if after("license").is_some() && found.license.is_empty() {
            // It can have several lines.
            let rest = &text[start + "  license ".len()..];
            let tokens = tokens(rest);
            let mut tokens = tokens.iter().peekable();
            found.license = value(&mut tokens, 0).unwrap_or_default();
        }
    }
    found
}

#[derive(Deserialize)]
struct Parts {
    packages: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    name: String,
    #[serde(default)]
    license_declared: String,
    #[serde(default)]
    license_concluded: String,
}

/// The license of a package in its list of parts, which also has what it was built with
pub fn sbom(text: &str, name: &str) -> Option<String> {
    let all: Parts = serde_json::from_str(text).ok()?;
    let own = all.packages.iter().filter(|p| p.name == name);
    let mut licenses = own.flat_map(|p| [&p.license_declared, &p.license_concluded]);
    let is_one = |l: &&String| !matches!(l.as_str(), "" | "NOASSERTION" | "NONE");
    licenses.find(is_one).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn license(text: &str) -> String {
        formula(&format!(
            "class A < Formula\n  license {text}\n  head \"x\"\nend\n"
        ))
        .license
    }

    #[test]
    fn a_formula() {
        let text = r#"class Jq < Formula
  desc "Lightweight and flexible command-line JSON processor, \"jq\""
  homepage "https://example.org/jq/"
  url "https://example.org/jq.tar.gz"
  license "MIT"

  resource "other" do
    homepage "https://example.org/other"
    license "GPL-3.0-only"
  end
end
"#;
        let found = formula(text);
        assert_eq!(found.license, "MIT");
        assert_eq!(found.homepage, "https://example.org/jq/");
        assert_eq!(
            found.summary,
            "Lightweight and flexible command-line JSON processor, \"jq\""
        );
        assert_eq!(formula(""), Formula::default());
    }

    #[test]
    fn licenses() {
        assert_eq!(
            license(r#"any_of: ["MIT", "Apache-2.0"]"#),
            "MIT OR Apache-2.0"
        );
        assert_eq!(license(":public_domain"), "public-domain");
        assert_eq!(license(":cannot_represent"), "");
        assert_eq!(
            license(r#""GPL-2.0-only" => { with: "Classpath-exception-2.0" }"#),
            "GPL-2.0-only WITH Classpath-exception-2.0"
        );
        let long = r#"all_of: [
    "BSD-3-Clause", # most of it
    { any_of: ["MIT", "ISC"] },
    { "GPL-3.0-or-later" => { with: "GCC-exception-3.1" } },
  ]"#;
        assert_eq!(
            license(long),
            "BSD-3-Clause AND (MIT OR ISC) AND GPL-3.0-or-later WITH GCC-exception-3.1"
        );
        for wrong in [
            "any_of: [",
            "any_of: []",
            "\"A\" => 1",
            "{",
            &"{".repeat(1000),
        ] {
            assert_eq!(license(wrong), "", "{wrong}");
        }
    }

    #[test]
    fn a_list_of_parts() {
        let text = r#"{ "spdxVersion": "SPDX-2.3", "packages": [
            { "name": "clang", "licenseConcluded": "Apache-2.0" },
            { "SPDXID": "SPDXRef-Archive-jq-src", "name": "jq", "versionInfo": "1.7",
              "licenseDeclared": "NOASSERTION", "licenseConcluded": "MIT" } ] }"#;
        assert_eq!(sbom(text, "jq").as_deref(), Some("MIT"));
        assert_eq!(sbom(text, "other"), None);
        assert_eq!(sbom("{", "jq"), None);
    }
}
