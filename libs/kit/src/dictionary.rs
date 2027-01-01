//! What `byo-dictionary` answers to `?define`, and what that looks like. Its small panel next to a word and the app
//! show the same. See `services/dictionary/DICTIONARY.md`.

use byo::Prop;

use crate::out::val;
use crate::page::Page;
use crate::tr;

/// The object that is asked, and told to `.look-up` something
pub const SERVICE: &str = "dictionary:all";

/// What one dictionary says about a word
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Article {
    /// The ID of the dictionary, and what it is called
    pub dictionary: String,
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub word: String,
    /// How it is pronounced, such as `/dɒɡ/`, if the dictionary says that
    pub sound: String,
    pub groups: Vec<Group>,
}

/// All meanings that a word has as a noun, a verb and so on
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    /// Such as `noun`. It can be empty.
    pub class: String,
    pub senses: Vec<Sense>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sense {
    /// The definition or the translation. A thesaurus has none.
    pub text: String,
    /// More about it, such as an explanation of what was translated
    pub notes: Vec<String>,
    pub examples: Vec<String>,
    pub words: Vec<(Relation, Vec<String>)>,
}

/// What other words are to this one
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Relation {
    Synonyms,
    Antonyms,
    Similar,
    Broader,
    Narrower,
    Related,
    SeeAlso,
}

impl Relation {
    const ALL: [Self; 7] = [
        Self::Synonyms,
        Self::Antonyms,
        Self::Similar,
        Self::Broader,
        Self::Narrower,
        Self::Related,
        Self::SeeAlso,
    ];

    /// In an answer
    fn name(self) -> &'static str {
        match self {
            Self::Synonyms => "synonyms",
            Self::Antonyms => "antonyms",
            Self::Similar => "similar",
            Self::Broader => "broader",
            Self::Narrower => "narrower",
            Self::Related => "related",
            Self::SeeAlso => "see-also",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Synonyms => tr!("Synonyms"),
            Self::Antonyms => tr!("Antonyms"),
            Self::Similar => tr!("Similar"),
            Self::Broader => tr!("More general"),
            Self::Narrower => tr!("More specific"),
            Self::Related => tr!("Related"),
            Self::SeeAlso => tr!("See also"),
        }
    }
}

impl Sense {
    /// Add words, without those that are there already.
    pub fn add(&mut self, relation: Relation, words: impl IntoIterator<Item = String>) {
        let at = match self.words.iter().position(|(r, _)| *r == relation) {
            Some(at) => at,
            None => {
                self.words.push((relation, Vec::new()));
                self.words.len() - 1
            }
        };
        let all = &mut self.words[at].1;
        for word in words {
            if !word.is_empty() && !all.contains(&word) {
                all.push(word);
            }
        }
        if all.is_empty() {
            self.words.remove(at);
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A field in a line, which can't have a tab or a line break in it
fn field(text: &str) -> String {
    text.split(['\t', '\n', '\r']).collect::<Vec<_>>().join(" ")
}

/// One line for each thing, which starts with what it is: `dictionary`, `word`, `class`, `sense`, `note`, `example`, or
/// what other words are. Tabs are between the fields.
pub fn write(articles: &[Article]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut line = |fields: &[&str]| {
        let fields: Vec<_> = fields.iter().map(|f| field(f)).collect();
        lines.push(fields.join("\t"));
    };
    for article in articles {
        line(&["dictionary", &article.dictionary, &article.name]);
        for entry in &article.entries {
            line(&["word", &entry.word, &entry.sound]);
            for group in &entry.groups {
                line(&["class", &group.class]);
                for sense in &group.senses {
                    line(&["sense", &sense.text]);
                    sense.notes.iter().for_each(|n| line(&["note", n]));
                    sense.examples.iter().for_each(|e| line(&["example", e]));
                    for (relation, words) in &sense.words {
                        let words = words.iter().map(String::as_str);
                        let all: Vec<_> = [relation.name()].into_iter().chain(words).collect();
                        line(&all);
                    }
                }
            }
        }
    }
    lines.join("\n")
}

/// The other way round. Lines that make no sense are left out.
pub fn read(text: &str) -> Vec<Article> {
    let mut all: Vec<Article> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t').map(str::to_owned);
        let kind = fields.next().unwrap_or_default();
        let mut next = || fields.next().unwrap_or_default();
        if kind == "dictionary" {
            all.push(Article {
                dictionary: next(),
                name: next(),
                entries: Vec::new(),
            });
            continue;
        }
        let Some(article) = all.last_mut() else {
            continue;
        };
        if kind == "word" {
            article.entries.push(Entry {
                word: next(),
                sound: next(),
                groups: Vec::new(),
            });
            continue;
        }
        let Some(entry) = article.entries.last_mut() else {
            continue;
        };
        if kind == "class" {
            entry.groups.push(Group {
                class: next(),
                senses: Vec::new(),
            });
            continue;
        }
        let Some(group) = entry.groups.last_mut() else {
            continue;
        };
        if kind == "sense" {
            let text = next();
            group.senses.push(Sense {
                text,
                ..Sense::default()
            });
            continue;
        }
        let Some(sense) = group.senses.last_mut() else {
            continue;
        };
        let relation = Relation::ALL.iter().find(|r| r.name() == kind);
        match (kind.as_str(), relation) {
            ("note", _) => sense.notes.push(next()),
            ("example", _) => sense.examples.push(next()),
            (_, Some(relation)) => sense.add(*relation, fields),
            _ => {}
        }
    }
    all
}

/// All of it as text, for copying and sharing
pub fn plain(articles: &[Article]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for article in articles {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(article.name.clone());
        for entry in &article.entries {
            lines.push(
                format!("{} {}", entry.word, entry.sound)
                    .trim_end()
                    .to_owned(),
            );
            for group in &entry.groups {
                if !group.class.is_empty() {
                    lines.push(group.class.clone());
                }
                for (i, sense) in group.senses.iter().enumerate() {
                    let start = match group.senses.len() {
                        1 => String::new(),
                        _ => format!("{}. ", i + 1),
                    };
                    let text = format!("{start}{}", sense.text);
                    lines.extend((!text.trim().is_empty()).then(|| text.trim_end().to_owned()));
                    lines.extend(sense.notes.iter().map(|n| format!("   {n}")));
                    lines.extend(sense.examples.iter().map(|e| format!("   “{e}”")));
                    for (relation, words) in &sense.words {
                        lines.push(format!("   {}: {}", relation.label(), words.join(", ")));
                    }
                }
            }
        }
    }
    lines.join("\n")
}

/// One that is on this computer, as `?dictionaries` says it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    /// The languages of its words, and of what it says about them, such as `en`. They can be empty.
    pub from: String,
    pub to: String,
    pub license: String,
    pub website: String,
    /// In bytes
    pub size: u64,
    /// It is in the folder of the user, so it can be removed.
    pub is_own: bool,
    /// Words are looked up in it.
    pub is_on: bool,
}

impl Installed {
    /// One line for each, with tabs between what there is to say
    pub fn write(all: &[Self]) -> Prop {
        let line = |one: &Self| {
            let flag = |is_set: bool| String::from(if is_set { "yes" } else { "" });
            let fields = [
                field(&one.id),
                field(&one.name),
                field(&one.from),
                field(&one.to),
                field(&one.license),
                field(&one.website),
                one.size.to_string(),
                flag(one.is_own),
                flag(one.is_on),
            ];
            fields.join("\t")
        };
        let lines: Vec<_> = all.iter().map(line).collect();
        val("all", lines.join("\n"))
    }

    pub fn read(props: &[Prop]) -> Vec<Self> {
        let all = crate::props::get(props, "all").unwrap_or_default();
        let one = |line: &str| {
            let mut fields = line.split('\t').map(str::to_owned);
            let mut next = || fields.next().unwrap_or_default();
            Self {
                id: next(),
                name: next(),
                from: next(),
                to: next(),
                license: next(),
                website: next(),
                size: next().parse().unwrap_or(0),
                is_own: next() == "yes",
                is_on: next() == "yes",
            }
        };
        all.lines().map(one).filter(|i| !i.id.is_empty()).collect()
    }
}

/// What someone wants to look up, from a URL such as `dict://dog`. RFC 2229 also has `dict://dict.org/d:dog:wn`, whose
/// server isn't asked.
pub fn word_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("dict:")?;
    let rest = rest.trim_start_matches('/').trim_end_matches('/');
    let command = rest.split_once('/').map(|(_, path)| path);
    let command = command.and_then(|p| p.strip_prefix("d:").or_else(|| p.strip_prefix("m:")));
    let word = match command {
        Some(command) => command.split(':').next().unwrap_or_default(),
        None => rest,
    };
    let word = crate::uri::decode(word).trim().to_owned();
    (!word.is_empty()).then_some(word)
}

pub fn url_of(word: &str) -> String {
    // There, a slash would be the end of the name of a server.
    let word = crate::uri::encode_part(word);
    format!("dict://{word}")
}

/// How much of it is shown
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// The first meanings, in a small panel
    Short,
    Full,
}

impl Size {
    /// How many entries of a dictionary
    fn entries(self) -> usize {
        match self {
            Self::Short => 3,
            Self::Full => usize::MAX,
        }
    }

    /// How many meanings, examples and words of each kind
    fn most(self) -> (usize, usize, usize) {
        match self {
            Self::Short => (4, 1, 8),
            Self::Full => (usize::MAX, usize::MAX, 60),
        }
    }
}

const LABEL: &str = "text-xs font-semibold text-fg-muted w-full";
const NOTE: &str = "text-sm text-fg-muted w-full break-words";

/// Writes one after the other, with IDs that are different
struct Drawing<'a> {
    page: &'a mut Page,
    start: &'a str,
    next: usize,
    links: Vec<String>,
    size: Size,
}

/// Draw articles below each other. All IDs start with `start`. The words that one can press are views called `{start}-go`
/// with their number, which get `!pointerdown`. They are returned in this order.
pub fn draw(start: &str, articles: &[Article], size: Size, page: &mut Page) -> Vec<String> {
    let mut drawing = Drawing {
        page,
        start,
        next: 0,
        links: Vec::new(),
        size,
    };
    for article in articles {
        drawing.article(article);
    }
    drawing.links
}

impl Drawing<'_> {
    fn id(&mut self) -> String {
        self.next += 1;
        format!("{}-{}", self.start, self.next)
    }

    fn text(&mut self, content: &str, class: &str) {
        let id = self.id();
        self.page.text(&id, content, class);
    }

    fn inside(&mut self, class: &str, f: impl FnOnce(&mut Drawing)) {
        let id = self.id();
        let (start, size) = (self.start, self.size);
        let (mut next, mut links) = (self.next, std::mem::take(&mut self.links));
        self.page.view(&id, class, |page| {
            let mut inner = Drawing {
                page,
                start,
                next,
                links: std::mem::take(&mut links),
                size,
            };
            f(&mut inner);
            (next, links) = (inner.next, inner.links);
        });
        (self.next, self.links) = (next, links);
    }

    fn article(&mut self, article: &Article) {
        let class = match self.size {
            Size::Short => "w-full shrink-0 flex-col gap-1.5 pb-3",
            Size::Full => "w-full shrink-0 flex-col gap-2 pb-8",
        };
        self.inside(class, |this| {
            this.text(&article.name, LABEL);
            let mut last = None;
            for entry in article.entries.iter().take(this.size.entries()) {
                // Some dictionaries have one entry for each meaning.
                let head = (&entry.word, &entry.sound);
                if last != Some(head) {
                    this.head(entry);
                }
                last = Some(head);
                entry.groups.iter().for_each(|g| this.group(g));
            }
        });
    }

    fn head(&mut self, entry: &Entry) {
        let large = match self.size {
            Size::Short => "text-lg",
            Size::Full => "text-2xl",
        };
        self.inside("w-full flex-row flex-wrap items-baseline gap-x-2", |this| {
            this.text(&entry.word, &format!("{large} font-semibold text-fg"));
            if !entry.sound.is_empty() {
                this.text(&entry.sound, "text-sm text-fg-muted");
            }
        });
    }

    fn group(&mut self, group: &Group) {
        self.inside("w-full flex-col gap-1.5", |this| {
            if !group.class.is_empty() {
                this.text(&group.class, "text-sm italic text-fg-muted w-full");
            }
            let (most, ..) = this.size.most();
            for (i, sense) in group.senses.iter().take(most).enumerate() {
                let number = (group.senses.len() > 1).then(|| i + 1);
                this.sense(number, sense);
            }
        });
    }

    fn sense(&mut self, number: Option<usize>, sense: &Sense) {
        let (_, examples, _) = self.size.most();
        self.inside("w-full flex-row items-start gap-2", |this| {
            if let Some(number) = number {
                let class = "text-sm text-fg-muted w-5 shrink-0 text-end";
                this.text(&number.to_string(), class);
            }
            this.inside("flex-1 min-w-0 flex-col gap-0.5", |this| {
                if !sense.text.is_empty() {
                    this.text(&sense.text, "text-sm text-fg w-full break-words");
                }
                sense.notes.iter().for_each(|n| this.text(n, NOTE));
                for example in sense.examples.iter().take(examples) {
                    this.text(&format!("“{example}”"), &format!("{NOTE} italic"));
                }
                for (relation, words) in &sense.words {
                    // In a small panel, there is only space for what someone writes instead.
                    let is_short = this.size == Size::Short;
                    if !is_short || matches!(relation, Relation::Synonyms | Relation::Antonyms) {
                        this.words(*relation, words);
                    }
                }
            });
        });
    }

    fn words(&mut self, relation: Relation, words: &[String]) {
        let (.., most) = self.size.most();
        self.inside(
            "w-full flex-row flex-wrap items-baseline gap-x-0.5",
            |this| {
                this.text(relation.label(), "text-xs text-fg-muted pe-1");
                for word in words.iter().take(most) {
                    let id = format!("{}-go{}", this.start, this.links.len());
                    this.links.push(word.clone());
                    link(&id, word, this.page);
                }
            },
        );
    }
}

/// Words that may have been meant, after there was nothing. They have the same IDs as those of `draw`, in the order that
/// they are in.
pub fn draw_near(start: &str, near: &[String], page: &mut Page) {
    if near.is_empty() {
        return;
    }
    let class = "w-full flex-row flex-wrap items-baseline gap-x-0.5";
    page.view(&format!("{start}-near"), class, |page| {
        let class = "text-xs text-fg-muted pe-1";
        page.text(&format!("{start}-near-label"), tr!("Did you mean"), class);
        for (i, word) in near.iter().enumerate() {
            link(&format!("{start}-go{i}"), word, page);
        }
    });
}

/// A word that can be pressed
fn link(id: &str, word: &str, page: &mut Page) {
    let props = [
        val("class", "rounded-control px-1 hover:bg-hover"),
        val("events", "pointerdown"),
        val("cursor", "pointer"),
    ];
    page.put_with("view", id, &props, |page| {
        page.text(&format!("{id}-text"), word, "text-sm text-accent");
    });
}

/// Which of the words that [`draw`] has returned was pressed, by the ID of what got the `!pointerdown`
pub fn pressed<'a>(
    start: &str,
    links: &'a [String],
    id: &str,
    props: &[Prop],
) -> Option<&'a String> {
    let number = id.strip_prefix(start)?.strip_prefix("-go")?;
    let is_first = crate::props::get(props, "button").is_none_or(|b| b == "0");
    links
        .get(number.parse::<usize>().ok()?)
        .filter(|_| is_first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dog() -> Vec<Article> {
        let mut sense = Sense {
            text: "a member of the genus Canis".to_owned(),
            notes: vec!["with\ttab".to_owned()],
            examples: vec!["the dog barked".to_owned()],
            ..Sense::default()
        };
        sense.add(Relation::Synonyms, ["domestic dog".to_owned()]);
        sense.add(Relation::Broader, ["canine", "canine"].map(str::to_owned));
        sense.add(Relation::Antonyms, [String::new()]);
        let other = Sense {
            text: "a hinged catch".to_owned(),
            ..Sense::default()
        };
        vec![Article {
            dictionary: "wordnet".to_owned(),
            name: "English".to_owned(),
            entries: vec![Entry {
                word: "dog".to_owned(),
                sound: "/dɒɡ/".to_owned(),
                groups: vec![Group {
                    class: "noun".to_owned(),
                    senses: vec![sense, other],
                }],
            }],
        }]
    }

    #[test]
    fn there_and_back() {
        let mut dog = dog();
        let text = write(&dog);
        assert!(
            text.starts_with(
                "dictionary\twordnet\tEnglish\nword\tdog\t/dɒɡ/\nclass\tnoun\nsense\ta member"
            ),
            "{text}"
        );
        assert!(text.contains("\nsynonyms\tdomestic dog\nbroader\tcanine\nsense"));
        dog[0].entries[0].groups[0].senses[0].notes = vec!["with tab".to_owned()];
        assert_eq!(read(&text), dog);
        // Something that isn't in anything
        assert!(read("sense\tx\nword\ty").is_empty());
        assert_eq!(read("dictionary\ta\tb\nword\tx\nfoo\ty").len(), 1);
    }

    #[test]
    fn as_text() {
        let text = plain(&dog());
        let start = "English\ndog /dɒɡ/\nnoun\n1. a member of the genus Canis\n";
        assert!(text.starts_with(start), "{text}");
        assert!(text.contains("\n   “the dog barked”\n   Synonyms: domestic dog\n"));
        assert!(text.ends_with("\n2. a hinged catch"));
    }

    #[test]
    fn what_is_installed() {
        let one = Installed {
            id: "deu-eng".to_owned(),
            name: "German – English".to_owned(),
            from: "de".to_owned(),
            size: 12,
            is_on: true,
            ..Installed::default()
        };
        let all = [
            one.clone(),
            Installed {
                is_own: true,
                ..one
            },
        ];
        assert_eq!(Installed::read(&[Installed::write(&all)]), all);
        assert!(Installed::read(&[Installed::write(&[])]).is_empty());
    }

    #[test]
    fn urls() {
        assert_eq!(word_of("dict://dog").as_deref(), Some("dog"));
        assert_eq!(word_of("dict:dog").as_deref(), Some("dog"));
        let word = word_of("dict://dict.org/d:ice%20cream:wn");
        assert_eq!(word.as_deref(), Some("ice cream"));
        assert_eq!(word_of("dict://"), None);
        assert_eq!(word_of("https://a"), None);
        for word in ["schön", "and/or", "a b"] {
            assert_eq!(word_of(&url_of(word)).as_deref(), Some(word));
        }
    }

    #[test]
    fn what_can_be_pressed() {
        let mut page = Page::new(());
        let links = draw("a", &dog(), Size::Full, &mut page);
        assert_eq!(links, ["domestic dog", "canine"]);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("+view a-go1 "), "{out}");
        assert!(out.contains("content=\"“the dog barked”\""), "{out}");
        assert_eq!(pressed("a", &links, "a-go1", &[]), Some(&links[1]));
        assert_eq!(pressed("a", &links, "a-go2", &[]), None);
        let second = [val("button", "2")];
        assert_eq!(pressed("a", &links, "a-go1", &second), None);
        // All IDs are different.
        let ids = |out: &str| -> Vec<String> {
            let lines = out.lines().filter(|l| l.starts_with('+'));
            lines
                .filter_map(|l| l.split(' ').nth(1).map(str::to_owned))
                .collect()
        };
        let mut all = ids(&out);
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);

        let mut page = Page::new(());
        let links = draw("a", &dog(), Size::Short, &mut page);
        assert_eq!(links, ["domestic dog"]);
    }
}
