//! New passwords, and those from files that browsers write.

use byo_kit::random;
use zeroize::Zeroizing;

use crate::vault::Change;

/// What a new password is made of
pub struct Kinds {
    pub length: usize,
    pub digits: bool,
    pub symbols: bool,
    /// Without what looks alike, such as l and 1
    pub is_readable: bool,
}

/// A number below another one, with the same chance for each
fn below(count: usize) -> usize {
    let count = count as u32;
    let limit = u32::MAX - u32::MAX % count;
    loop {
        let number = u32::from_ne_bytes(random::bytes());
        if number < limit {
            return (number % count) as usize;
        }
    }
}

/// There is at least one of each kind, as many sites want that.
pub fn generate(kinds: &Kinds) -> Zeroizing<String> {
    let sets = [
        ("abcdefghijklmnopqrstuvwxyz", true),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZ", true),
        ("0123456789", kinds.digits),
        ("!#$%&()*+,-./:;<=>?@[]^_{}~", kinds.symbols),
    ];
    let is_fine = |c: &char| !(kinds.is_readable && "lI1O0o|".contains(*c));
    let sets = sets.iter().filter(|s| s.1);
    let sets: Vec<Vec<char>> = sets
        .map(|s| s.0.chars().filter(is_fine).collect())
        .collect();
    let all: Vec<char> = sets.concat();
    let length = kinds.length.clamp(sets.len(), 256);
    loop {
        let password: Zeroizing<String> =
            Zeroizing::new((0..length).map(|_| all[below(all.len())]).collect());
        if (sets.iter()).all(|set| password.chars().any(|c| set.contains(&c))) {
            return password;
        }
    }
}

/// The cells of a table with commas between them
fn cells(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut is_quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("there is one");
        let cell = row.last_mut().expect("there is one");
        match c {
            '"' if is_quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if is_quoted || cell.is_empty() => is_quoted = !is_quoted,
            ',' if !is_quoted => row.push(String::new()),
            '\r' if !is_quoted && chars.peek() == Some(&'\n') => {}
            '\n' if !is_quoted => rows.push(vec![String::new()]),
            c => cell.push(c),
        }
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

/// What browsers and other password managers call the columns
const COLUMNS: [(&str, &[&str]); 6] = [
    ("title", &["title", "name", "account"]),
    (
        "username",
        &["username", "user name", "login_username", "login", "email"],
    ),
    ("password", &["password", "login_password"]),
    ("url", &["url", "website", "login_uri", "web site"]),
    ("notes", &["note", "notes", "extra", "comments"]),
    ("otp", &["otpauth", "totp", "login_totp", "otp"]),
];

/// `None` if there are no passwords in it
pub fn read_table(text: &str) -> Option<Vec<Change>> {
    let mut rows = cells(text).into_iter();
    let head: Vec<String> = rows
        .next()?
        .iter()
        .map(|c| c.trim().to_lowercase())
        .collect();
    let column = |names: &[&str]| {
        let mut names = names.iter();
        names.find_map(|n| head.iter().position(|h| h == n))
    };
    let columns = COLUMNS.map(|(name, names)| (name, column(names)));
    columns.iter().find(|c| c.0 == "password")?.1?;
    let group = column(&["group", "folder", "grouping"]);
    let read = |row: Vec<String>| {
        let get = |at: Option<usize>| {
            let text = at.and_then(|at| row.get(at)).map(String::as_str);
            text.filter(|t| !t.is_empty())
        };
        let mut change = Change::default();
        for (name, at) in columns {
            if let Some(text) = get(at) {
                let text = Zeroizing::new(text.to_owned());
                change.fields.push((name.to_owned(), Some(text), false));
            }
        }
        let has_title = change.fields.iter().any(|f| f.0 == "title");
        let url = get(columns[3].1).filter(|_| !has_title);
        if let Some(url) = url {
            let site = url.split("://").last().unwrap_or(url);
            let site = site.split(['/', '?', ':']).next().unwrap_or(site);
            let site = site.strip_prefix("www.").unwrap_or(site);
            let title = Zeroizing::new(site.to_owned());
            change.fields.push(("title".into(), Some(title), false));
        }
        change.group = get(group).map(str::to_owned);
        change
    };
    Some(rows.map(read).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_passwords() {
        let mut kinds = Kinds {
            length: 12,
            digits: true,
            symbols: true,
            is_readable: true,
        };
        let all: Vec<_> = (0..50).map(|_| generate(&kinds)).collect();
        for password in &all {
            assert_eq!(password.len(), 12);
            assert!(password.chars().any(|c| c.is_ascii_digit()));
            assert!(password.chars().any(|c| c.is_ascii_punctuation()));
            assert!(!password.contains(['l', 'I', '1', 'O', '0', 'o']));
        }
        assert_ne!(all[0], all[1]);
        (kinds.length, kinds.digits, kinds.symbols) = (1, false, false);
        assert_eq!(generate(&kinds).len(), 2);
        let mut found = [0; 3];
        (0..3000).for_each(|_| found[below(3)] += 1);
        assert!(found.iter().all(|f| (800..1200).contains(f)), "{found:?}");
    }

    #[test]
    fn tables_of_browsers() {
        let text = "name,url,username,password,note\r\nShop,https://a.b/c,ana,\"a\"\",b\",\r\n\
                    ,https://www.x.org:80/l?q,bo,\"two\nlines\",hi\r\n";
        let all = read_table(text).unwrap();
        let show = |change: &Change| {
            let fields = change.fields.iter();
            let fields = fields.map(|(n, v, _)| format!("{n}={}", v.as_ref().unwrap().as_str()));
            fields.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            show(&all[0]),
            "title=Shop username=ana password=a\",b url=https://a.b/c"
        );
        assert!(show(&all[1]).ends_with("notes=hi title=x.org"));
        assert_eq!(all.len(), 2);
        assert!(read_table("a,b\n1,2").is_none() && read_table("").is_none());
    }
}
