//! The text of notifications can have a few tags, which we leave out.

const TAGS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['<', '&']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let parsed = match rest.starts_with('<') {
            true => tag(rest),
            false => entity(rest),
        };
        // Many apps don't know that it is markup, so this can also be plain text.
        let (new, length) = parsed.unwrap_or((rest.chars().next().expect("it is there"), 1));
        if new != '\0' {
            out.push(new);
        }
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

/// What is there instead (`\0` if nothing is), and how long it is.
fn tag(text: &str) -> Option<(char, usize)> {
    let end = text.find('>')?;
    let name = text[1..end].trim_start_matches('/');
    let name = name.split([' ', '/', '\n']).next()?.to_ascii_lowercase();
    let is_known = TAGS.contains(&name.as_str());
    is_known.then_some((if name == "br" { '\n' } else { '\0' }, end + 1))
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.find(';').filter(|end| *end <= 10)?;
    let new = match &text[1..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        code => {
            let code = code.strip_prefix('#')?;
            let number = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => code.parse(),
            };
            char::from_u32(number.ok()?)?
        }
    };
    Some((new, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_left_out() {
        assert_eq!(plain("<b>Hi</b> <a href=\"x\">you</a>"), "Hi you");
        assert_eq!(
            plain("a &lt;b&gt; &amp;amp; &#39;c&#x27;"),
            "a <b> &amp; 'c'"
        );
        assert_eq!(plain("one<br/>two"), "one\ntwo");
        assert_eq!(plain("1 < 2 & 3 > 2; <html> <"), "1 < 2 & 3 > 2; <html> <");
        assert_eq!(plain("&#0;&ü;"), "&ü;");
    }
}
