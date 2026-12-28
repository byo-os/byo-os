//! `&amp;` and so on

/// Those from 160 on, in this order
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 \
    acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig \
    Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave \
    Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave \
    iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";

/// Those from 913 on, in this order. There is nothing at 930.
const GREEK: &str = "Alpha Beta Gamma Delta Epsilon Zeta Eta Theta Iota Kappa Lambda Mu Nu Xi Omicron Pi Rho - Sigma Tau \
    Upsilon Phi Chi Psi Omega - - - - - - - alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron \
    pi rho sigmaf sigma tau upsilon phi chi psi omega";

const OTHERS: [(&str, char); 74] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("AMP", '&'),
    ("LT", '<'),
    ("GT", '>'),
    ("QUOT", '"'),
    ("OElig", 'Œ'),
    ("oelig", 'œ'),
    ("Scaron", 'Š'),
    ("scaron", 'š'),
    ("Yuml", 'Ÿ'),
    ("fnof", 'ƒ'),
    ("circ", 'ˆ'),
    ("tilde", '˜'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("hairsp", '\u{200a}'),
    ("zwnj", '\u{200c}'),
    ("zwj", '\u{200d}'),
    ("lrm", '\u{200e}'),
    ("rlm", '\u{200f}'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("dagger", '†'),
    ("Dagger", '‡'),
    ("bull", '•'),
    ("hellip", '…'),
    ("permil", '‰'),
    ("prime", '′'),
    ("Prime", '″'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("oline", '‾'),
    ("frasl", '⁄'),
    ("euro", '€'),
    ("trade", '™'),
    ("larr", '←'),
    ("uarr", '↑'),
    ("rarr", '→'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("lArr", '⇐'),
    ("rArr", '⇒'),
    ("hArr", '⇔'),
    ("minus", '−'),
    ("infin", '∞'),
    ("asymp", '≈'),
    ("ne", '≠'),
    ("equiv", '≡'),
    ("le", '≤'),
    ("ge", '≥'),
    ("sum", '∑'),
    ("prod", '∏'),
    ("radic", '√'),
    ("part", '∂'),
    ("int", '∫'),
    ("isin", '∈'),
    ("forall", '∀'),
    ("exist", '∃'),
    ("loz", '◊'),
    ("spades", '♠'),
    ("clubs", '♣'),
    ("hearts", '♥'),
    ("diams", '♦'),
];

/// What pages with these numbers mean, from 128 on, which are nothing in Unicode
const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";

fn named(name: &str) -> Option<char> {
    if let Some((_, c)) = OTHERS.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    let within = |list: &str, first: u32| {
        let at = list.split_whitespace().position(|n| n == name)?;
        char::from_u32(first + at as u32)
    };
    within(LATIN, 160).or_else(|| within(GREEK, 913))
}

fn numbered(number: &str) -> Option<char> {
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => number.parse().ok()?,
    };
    match code {
        128..=159 => WINDOWS.chars().nth(code as usize - 128),
        9 | 10 | 13 => char::from_u32(code),
        0..=31 => None,
        _ => char::from_u32(code),
    }
}

/// Text with these as it is meant. What isn't one stays as it is.
pub fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        let inside = &rest[at + 1..];
        let end = inside
            .bytes()
            .take(12)
            .position(|b| !b.is_ascii_alphanumeric() && b != b'#');
        let end = end.unwrap_or(inside.len().min(12));
        let end = inside.floor_char_boundary(end);
        let name = &inside[..end];
        let has_end = inside[end..].starts_with(';');
        let sign = match name.strip_prefix('#') {
            Some(number) => numbered(number),
            // `&copy=1` in an address isn't one.
            None if has_end => named(name),
            None => None,
        };
        match sign {
            Some(sign) => {
                out.push(sign);
                rest = &inside[end + usize::from(has_end)..];
            }
            None => {
                out.push('&');
                rest = inside;
            }
        }
    }
    out + rest
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers() {
        assert_eq!(
            decode("a &amp; b &lt;p&gt; &#228;&#xE4;&auml;"),
            "a & b <p> äää"
        );
        assert_eq!(
            decode("&nbsp;&yuml;&Alpha;&omega;&sigmaf;&Sigma;"),
            "\u{a0}ÿΑως\u{3a3}"
        );
        assert_eq!(decode("don&#146;t &hellip;"), "don’t …");
        assert_eq!(
            decode("?a=1&copy=2 & &; &nothing; &#0; &#x110000;"),
            "?a=1&copy=2 & &; &nothing; &#0; &#x110000;"
        );
        assert_eq!(decode("&äöüäöüäöü &"), "&äöüäöüäöü &");
        // Only once
        assert_eq!(decode("&amp;lt;"), "&lt;");
        assert_eq!(decode(&escape("<a href=\"x\">&")), "<a href=\"x\">&");
    }
}
