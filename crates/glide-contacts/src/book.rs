use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::vcard::{self, Card, digits};

/// Rewritten by glide-phone after every sync, so its age is the age of the contacts.
pub const INDEX: &str = ".timestamps.json";
const LARGEST: u64 = 2 * 1024 * 1024;
const ALPHABET: &str = "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя";

pub const HEADING: f32 = 26.0;
pub const ROW: f32 = 48.0;
pub const GAP: f32 = 2.0;
const END: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Script {
    Cyrillic,
    Latin,
    Other,
}

fn script(c: char) -> Script {
    match c {
        '\u{400}'..='\u{52F}' => Script::Cyrillic,
        _ if c.is_alphabetic() && c < '\u{250}' => Script::Latin,
        _ => Script::Other,
    }
}

/// The place of a lowercase character in the order of names; `None` for an apostrophe, which does not count.
fn rank(c: char) -> Option<u32> {
    if "'’ʼ`".contains(c) {
        return None;
    }
    let code = u32::from(c);
    Some(match script(c) {
        Script::Cyrillic => 1000 + ALPHABET.chars().position(|letter| letter == c).map_or(code, |place| place as u32),
        // shortcut: accented Latin letters stand after Z; give them the rank of their base letter if that annoys.
        Script::Latin => 3000 + code,
        Script::Other if c.is_whitespace() => 0,
        Script::Other if !c.is_alphanumeric() => 1,
        Script::Other => 4000 + code,
    })
}

#[derive(Debug)]
pub struct Contact {
    pub path: PathBuf,
    pub stamp: SystemTime,
    pub folder: String,
    pub letter: char,
    pub card: Card,
    order: (Script, Vec<u32>),
    text: String,
    digits: Vec<String>,
}

impl Contact {
    fn new(path: PathBuf, stamp: SystemTime, folder: String, card: Card) -> Self {
        let name = card.name.to_lowercase();
        let first = name.chars().next().unwrap_or('#');
        let script = script(first);
        let letter = if script == Script::Other { '#' } else { first.to_uppercase().next().unwrap_or(first) };
        let numbers = card.numbers.iter().map(|number| number.number.as_str());
        let searched: Vec<&str> = [card.name.as_str(), &card.organisation, &card.title]
            .into_iter()
            .chain(card.mails.iter().map(String::as_str))
            .chain(numbers.clone())
            .collect();
        Self {
            path,
            stamp,
            folder,
            letter,
            order: (script, name.chars().filter_map(rank).collect()),
            text: searched.join("\n").to_lowercase(),
            digits: numbers.map(digits).collect(),
            card,
        }
    }

    /// What stands in the round of a contact without a photo.
    #[must_use]
    pub fn initial(&self) -> char {
        let first = self.card.name.chars().find(|c| c.is_alphanumeric());
        first.and_then(|c| c.to_uppercase().next()).unwrap_or('#')
    }

    /// Always the same number for the same name.
    #[must_use]
    pub fn tint(&self) -> usize {
        let sum = self.card.name.bytes().fold(0_u32, |sum, byte| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193));
        (sum >> 16) as usize
    }

    #[must_use]
    pub fn work(&self) -> String {
        let parts = [self.card.organisation.as_str(), &self.card.title];
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
    }
}

struct File {
    stamp: SystemTime,
    size: u64,
    contact: Option<Arc<Contact>>,
}

/// Every saved contact of every phone, in the order of the alphabet.
#[derive(Default)]
pub struct Book {
    pub contacts: Vec<Arc<Contact>>,
    updated: HashMap<String, u64>,
    files: HashMap<PathBuf, File>,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Book({} contacts)", self.contacts.len())
    }
}

/// The whole file, unless it is too large to be a contact.
fn read(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LARGEST).then_some(bytes)
}

#[must_use]
pub fn photo(path: &Path) -> Option<Vec<u8>> {
    vcard::photo(&read(path)?)
}

impl Book {
    /// Reads the folder; a file that did not change since `old` is not read again.
    #[must_use]
    pub fn load(root: &Path, old: &Self) -> Self {
        let mut book = Self::default();
        for folder in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let Ok(name) = folder.file_name().into_string() else { continue };
            if !name.starts_with("glide-phone-") {
                continue;
            }
            let index = std::fs::metadata(folder.path().join(INDEX)).and_then(|meta| meta.modified()).ok();
            if let Some(age) = index.and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok()) {
                book.updated.insert(name.clone(), age.as_secs());
            }
            for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let path = file.path();
                let Some(meta) = file.metadata().ok().filter(std::fs::Metadata::is_file) else { continue };
                if path.extension().is_none_or(|extension| extension != "vcf") {
                    continue;
                }
                let (stamp, size) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
                let contact = match old.files.get(&path).filter(|file| file.stamp == stamp && file.size == size) {
                    Some(known) => known.contact.clone(),
                    None => read(&path)
                        .and_then(|bytes| vcard::parse(&bytes))
                        .map(|card| Arc::new(Contact::new(path.clone(), stamp, name.clone(), card))),
                };
                book.contacts.extend(contact.clone());
                book.files.insert(path, File { stamp, size, contact });
            }
        }
        book.contacts.sort_by(|a, b| (&a.order, &a.path).cmp(&(&b.order, &b.path)));
        book
    }

    #[must_use]
    pub fn updated(&self, folder: &str) -> Option<u64> {
        self.updated.get(folder).copied()
    }

    #[must_use]
    pub fn count(&self, folder: &str) -> usize {
        self.contacts.iter().filter(|contact| contact.folder == folder).count()
    }
}

struct Query {
    text: String,
    digits: Option<String>,
}

impl Query {
    fn new(typed: &str) -> Self {
        let text = typed.trim().to_lowercase();
        let digits = Some(digits(&text)).filter(|digits| digits.len() > 2 && !text.contains(char::is_alphabetic));
        Self { text, digits }
    }

    fn finds(&self, contact: &Contact) -> bool {
        contact.text.contains(&self.text)
            || self.digits.as_ref().is_some_and(|wanted| contact.digits.iter().any(|digits| digits.contains(wanted)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Line {
    Letter(char),
    /// An index into the contacts of the book.
    Contact(usize),
}

impl Line {
    fn contact(self) -> Option<usize> {
        match self {
            Self::Contact(index) => Some(index),
            Self::Letter(_) => None,
        }
    }
}

/// The lines of the list with the place of each, so that only the visible ones are built.
#[derive(Debug, Default)]
pub struct Listing {
    lines: Vec<(f32, Line)>,
    pub letters: Vec<(char, f32)>,
    pub height: f32,
    pub count: usize,
}

impl Listing {
    #[must_use]
    pub fn new(book: &Book, query: &str, shown: impl Fn(&str) -> bool) -> Self {
        let query = Query::new(query);
        let mut list = Self::default();
        for (index, contact) in book.contacts.iter().enumerate() {
            if !shown(&contact.folder) || !query.finds(contact) {
                continue;
            }
            if list.letters.last().is_none_or(|(letter, _)| *letter != contact.letter) {
                list.letters.push((contact.letter, list.height));
                list.lines.push((list.height, Line::Letter(contact.letter)));
                list.height += HEADING;
            }
            list.lines.push((list.height, Line::Contact(index)));
            list.height += ROW + GAP;
            list.count += 1;
        }
        list.height += END;
        list
    }

    /// The lines between two heights, with the room above the first and below the last one.
    #[must_use]
    pub fn between(&self, top: f32, bottom: f32) -> (f32, &[(f32, Line)], f32) {
        let start = self.lines.partition_point(|(at, _)| *at <= top).saturating_sub(1);
        let end = self.lines.partition_point(|(at, _)| *at < bottom).max(start);
        let above = self.lines.get(start).map_or(0.0, |(at, _)| *at);
        let below = self.lines.get(end).map_or(END, |(at, _)| self.height - *at);
        (above, &self.lines[start..end], below)
    }

    fn place(&self, contact: usize) -> Option<usize> {
        self.lines.iter().position(|(_, line)| *line == Line::Contact(contact))
    }

    #[must_use]
    pub fn top(&self, contact: usize) -> Option<f32> {
        self.place(contact).map(|place| self.lines[place].0)
    }

    #[must_use]
    pub fn first(&self) -> Option<usize> {
        self.lines.iter().find_map(|(_, line)| line.contact())
    }

    #[must_use]
    pub fn next(&self, contact: usize) -> Option<usize> {
        self.lines[self.place(contact)? + 1..].iter().find_map(|(_, line)| line.contact())
    }

    #[must_use]
    pub fn previous(&self, contact: usize) -> Option<usize> {
        self.lines[..self.place(contact)?].iter().rev().find_map(|(_, line)| line.contact())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Folder(pub PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Folder {
        pub fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("glide-contacts-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        pub fn save(&self, phone: &str, uid: &str, lines: &str) -> PathBuf {
            let folder = self.0.join(format!("glide-phone-{phone}"));
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{uid}.vcf"));
            std::fs::write(&path, format!("BEGIN:VCARD\r\nVERSION:2.1\r\n{lines}\r\nEND:VCARD\r\n")).unwrap();
            path
        }

        pub fn load(&self) -> Book {
            Book::load(&self.0, &Book::default())
        }
    }

    fn names(book: &Book, query: &str) -> Vec<String> {
        let list = Listing::new(book, query, |_| true);
        list.lines
            .iter()
            .map(|(_, line)| match line {
                Line::Letter(letter) => letter.to_string(),
                Line::Contact(index) => book.contacts[*index].card.name.clone(),
            })
            .collect()
    }

    #[test]
    fn names_follow_the_ukrainian_alphabet_then_latin_then_the_rest() {
        let folder = Folder::new("order");
        let given =
            ["Zoe", "+380 00 1", "Їжак", "Євген", "Ґудзик", "іван", "Adam", "Ел", "Гай", "Инна", "Дуб", "Яна", "Ел Б"];
        for (uid, name) in given.iter().enumerate() {
            folder.save("p6", &uid.to_string(), &format!("FN:{name}"));
        }
        let ordered = [
            "Г",
            "Гай",
            "Ґ",
            "Ґудзик",
            "Д",
            "Дуб",
            "Е",
            "Ел",
            "Ел Б",
            "Є",
            "Євген",
            "И",
            "Инна",
            "І",
            "іван",
            "Ї",
            "Їжак",
            "Я",
            "Яна",
            "A",
            "Adam",
            "Z",
            "Zoe",
            "#",
            "+380 00 1",
        ];
        assert_eq!(names(&folder.load(), ""), ordered);
    }

    #[test]
    fn search_looks_at_names_work_mail_and_numbers_however_they_are_written() {
        let folder = Folder::new("search");
        folder.save("p6", "1", "FN:Олена Коваль\r\nORG:Студія «Лінія»\r\nTEL;CELL:+380 (00) 123-45-67");
        folder.save("p6", "2", "FN:Марта Гнатюк\r\nEMAIL:marta@example.com\r\nTEL:0 800 300 11 22");
        let book = folder.load();
        let found = |query: &str| -> Vec<String> {
            names(&book, query).into_iter().filter(|name| name.chars().count() > 1).collect()
        };
        for query in ["коваль", " ОЛЕНА ", "лінія", "001234567", "00 123 45", "+38000 1234567", "(00) 123"]
        {
            assert_eq!(found(query), ["Олена Коваль"], "{query}");
        }
        for query in ["MARTA@", "80030011"] {
            assert_eq!(found(query), ["Марта Гнатюк"], "{query}");
        }
        assert_eq!(found("").len(), 2);
        assert!(found("Зорян").is_empty() && found("дім 123").is_empty());
    }

    #[test]
    fn a_reload_reads_only_what_changed_and_skips_what_is_broken() {
        let folder = Folder::new("reload");
        folder.save("p6", "1", "FN:Андрій");
        let second = folder.save("p6", "2", "FN:Богдан");
        let phone = folder.0.join("glide-phone-p6");
        std::fs::write(phone.join("broken.vcf"), b"\xFF\xFEnot a card").unwrap();
        std::fs::write(phone.join("huge.vcf"), vec![b'A'; LARGEST as usize + 1]).unwrap();
        std::fs::write(phone.join(INDEX), "{}").unwrap();
        std::fs::create_dir(folder.0.join("someone-else")).unwrap();
        let book = folder.load();
        assert_eq!((book.contacts.len(), book.count("glide-phone-p6")), (2, 2));
        assert!(book.updated("glide-phone-p6").is_some() && book.updated("glide-phone-tab").is_none());

        std::fs::write(&second, "BEGIN:VCARD\nFN:Богдан Левчук\nEND:VCARD").unwrap();
        let again = Book::load(&folder.0, &book);
        assert!(Arc::ptr_eq(&book.contacts[0], &again.contacts[0]), "an unchanged contact is kept");
        assert_eq!(again.contacts[1].card.name, "Богдан Левчук");
        std::fs::remove_file(&second).unwrap();
        assert_eq!(Book::load(&folder.0, &again).contacts.len(), 1);
    }

    #[test]
    fn only_the_lines_in_view_are_given_and_the_rest_is_room() {
        let folder = Folder::new("lines");
        for uid in 0..300 {
            folder.save("p6", &uid.to_string(), &format!("FN:{} {uid:03}", if uid < 150 { "А" } else { "Б" }));
        }
        let book = folder.load();
        let list = Listing::new(&book, "", |_| true);
        assert_eq!(list.count, 300);
        assert_eq!(list.letters, [('А', 0.0), ('Б', HEADING + 150.0 * (ROW + GAP))]);
        let mut scroll = 0.0;
        while scroll < list.height {
            let (above, lines, below) = list.between(scroll, scroll + 500.0);
            let inside: f32 =
                lines.iter().map(|(_, line)| if matches!(line, Line::Letter(_)) { HEADING } else { ROW + GAP }).sum();
            assert!((above + inside + below - list.height).abs() < 0.5, "at {scroll}");
            assert!(above <= scroll && lines.len() <= 12, "at {scroll}: {} lines", lines.len());
            scroll += 333.0;
        }
        let nobody = Listing::default();
        let (above, lines, _) = nobody.between(0.0, 500.0);
        assert!(above == 0.0 && lines.is_empty());

        assert_eq!((list.first(), list.previous(0)), (Some(0), None));
        assert_eq!((list.next(149), list.previous(150), list.next(299)), (Some(150), Some(149), None));
    }

    #[test]
    fn a_contact_has_a_steady_colour_and_an_initial() {
        let folder = Folder::new("initial");
        folder.save("p6", "1", "FN:«їжак»");
        folder.save("tab", "1", "FN:«їжак»");
        let book = folder.load();
        assert_eq!((book.contacts[0].initial(), book.contacts[0].letter), ('Ї', '#'));
        assert_eq!(book.contacts[0].tint(), book.contacts[1].tint());
    }
}
