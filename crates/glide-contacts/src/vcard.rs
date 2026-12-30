use std::borrow::Cow;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mobile,
    Work,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub number: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Birthday {
    pub year: Option<i32>,
    pub month: u8,
    pub day: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    pub name: String,
    pub organisation: String,
    pub title: String,
    pub numbers: Vec<Number>,
    pub mails: Vec<String>,
    pub addresses: Vec<String>,
    pub birthday: Option<Birthday>,
    pub note: String,
    pub has_photo: bool,
}

struct Property {
    name: String,
    params: Vec<String>,
    value: Vec<u8>,
}

impl Property {
    fn has(&self, wanted: &str) -> bool {
        self.params.iter().any(|param| {
            let value = param.split_once('=').map_or(param.as_str(), |(_, value)| value);
            value.split(',').any(|part| part.trim_matches('"') == wanted)
        })
    }

    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find_map(|param| param.strip_prefix(name)?.strip_prefix('='))
            .map(|text| text.trim_matches('"'))
    }

    fn text(&self) -> String {
        let bytes: Cow<'_, [u8]> =
            if self.has("QUOTED-PRINTABLE") { unquoted(&self.value).into() } else { (&self.value).into() };
        // shortcut: only UTF-8 and Latin-1, which is all Android writes; add a decoder crate for other sources.
        if self.param("CHARSET").is_some_and(|name| name.starts_with("ISO-8859-1") || name == "LATIN1") {
            return bytes.iter().map(|byte| char::from(*byte)).collect();
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn photo(&self) -> Option<Vec<u8>> {
        let inline = self.value.strip_prefix(b"data:").and_then(|uri| uri.splitn(2, |byte| *byte == b',').nth(1));
        let encoded = match inline {
            Some(data) => data,
            None if self.has("BASE64") || self.has("B") => &self.value,
            None => return None,
        };
        let clean: Vec<u8> = encoded.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
        let lenient = GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::Indifferent);
        GeneralPurpose::new(&alphabet::STANDARD, lenient).decode(clean).ok().filter(|photo| !photo.is_empty())
    }
}

fn unquoted(value: &[u8]) -> Vec<u8> {
    let digit = |byte: Option<&u8>| byte.and_then(|byte| char::from(*byte).to_digit(16));
    let mut out = Vec::with_capacity(value.len());
    let mut index = 0;
    while let Some(byte) = value.get(index) {
        match (digit(value.get(index + 1)), digit(value.get(index + 2))) {
            (Some(high), Some(low)) if *byte == b'=' => {
                out.push((high * 16 + low) as u8);
                index += 3;
            }
            _ => {
                out.push(*byte);
                index += 1;
            }
        }
    }
    out
}

/// Where `wanted` first stands outside double quotes.
fn outside_quotes(bytes: &[u8], wanted: u8) -> Option<usize> {
    let mut quoted = false;
    bytes.iter().position(|byte| {
        quoted ^= *byte == b'"';
        !quoted && *byte == wanted
    })
}

fn property(line: &[u8]) -> Option<Property> {
    let colon = outside_quotes(line, b':')?;
    let (mut head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = Vec::new();
    while let Some(at) = outside_quotes(head, b';') {
        parts.push(&head[..at]);
        head = &head[at + 1..];
    }
    parts.push(head);
    let mut parts = parts.into_iter().map(|part| String::from_utf8_lossy(part).trim().to_uppercase());
    let name = parts.next()?;
    let name = name.rsplit('.').next().unwrap_or_default().to_string();
    Some(Property { name, params: parts.collect(), value: value.to_vec() })
}

fn is_quoted_printable(line: &[u8]) -> bool {
    let head = &line[..outside_quotes(line, b':').unwrap_or(0)];
    head.to_ascii_uppercase().windows(16).any(|part| part == b"QUOTED-PRINTABLE")
}

/// The properties between the first BEGIN:VCARD and its end, unfolded.
fn properties(bytes: &[u8]) -> Vec<Property> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let mut soft_break = false;
    for raw in bytes.split(|byte| *byte == b'\n') {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        match lines.last_mut() {
            Some(line) if soft_break => {
                line.pop();
                line.extend_from_slice(raw);
            }
            Some(line) if matches!(raw.first(), Some(b' ' | b'\t')) => line.extend_from_slice(&raw[1..]),
            _ => lines.push(raw.to_vec()),
        }
        soft_break = lines.last().is_some_and(|line| line.ends_with(b"=") && is_quoted_printable(line));
    }
    let is = |property: &Property, name: &str| property.name == name && property.value.eq_ignore_ascii_case(b"VCARD");
    lines
        .iter()
        .map(|line| line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line))
        .filter_map(property)
        .skip_while(|property| !is(property, "BEGIN"))
        .skip(1)
        .take_while(|property| !is(property, "END"))
        .collect()
}

/// Splits at unescaped semicolons and undoes the escapes. vCard 2.1 only escapes the semicolon, so there any other
/// backslash is part of the text.
fn fields(text: &str, old: bool) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        let part = out.last_mut().expect("there is always a field");
        match (c, next) {
            ('\\', Some(escaped @ (';' | ',' | '\\' | ':'))) if !old || escaped == ';' => {
                part.push(escaped);
                chars.next();
            }
            ('\\', Some('n' | 'N')) if !old => {
                part.push('\n');
                chars.next();
            }
            (';', _) => out.push(String::new()),
            ('\r', _) => {}
            _ => part.push(c),
        }
    }
    out
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>, separator: &str) -> String {
    parts.into_iter().map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(separator)
}

/// The given fields of a structured value, in this order.
fn picked(text: &str, old: bool, order: &[usize], separator: &str) -> String {
    let parts = fields(text, old);
    joined(order.iter().filter_map(|index| parts.get(*index)).map(String::as_str), separator)
}

fn birthday(text: &str) -> Option<Birthday> {
    let date = text.trim().split(['T', ' ']).next()?;
    let digits: String = date.chars().filter(char::is_ascii_digit).collect();
    let (year, rest) = if date.starts_with("--") {
        (None, digits.as_str())
    } else {
        let (year, rest) = digits.split_at_checked(4)?;
        (Some(year.parse().ok()?), rest)
    };
    if rest.len() != 4 {
        return None;
    }
    let (month, day) = (rest[..2].parse().ok()?, rest[2..].parse().ok()?);
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some(Birthday { year, month, day })
}

fn number(property: &Property, text: &str) -> Option<Number> {
    let text = text.trim();
    let is_uri = text.get(..4).is_some_and(|scheme| scheme.eq_ignore_ascii_case("tel:"));
    let number = if is_uri { text[4..].split(';').next().unwrap_or_default() } else { text }.trim();
    let kind = if property.has("CELL") {
        Kind::Mobile
    } else if property.has("WORK") {
        Kind::Work
    } else {
        Kind::Other
    };
    (!number.is_empty()).then(|| Number { number: number.to_string(), kind })
}

/// `None` for a card that is broken or has nothing to call the person by.
#[must_use]
pub fn parse(bytes: &[u8]) -> Option<Card> {
    let mut card = Card::default();
    let mut parts_of_name = String::new();
    let mut old = false;
    for property in properties(bytes) {
        if property.name == "PHOTO" {
            card.has_photo = true;
            continue;
        }
        let text = property.text();
        let whole = || fields(&text, old).join(";").trim().to_string();
        match property.name.as_str() {
            "VERSION" => old = text.trim() == "2.1",
            "FN" if card.name.is_empty() => card.name = whole(),
            "N" => parts_of_name = picked(&text, old, &[3, 1, 2, 0, 4], " "),
            "ORG" if card.organisation.is_empty() => {
                card.organisation = joined(fields(&text, old).iter().map(String::as_str), ", ");
            }
            "TITLE" if card.title.is_empty() => card.title = whole(),
            "TEL" => {
                let known = |new: &Number| card.numbers.iter().any(|old| bare(&old.number) == bare(&new.number));
                if let Some(number) = number(&property, &whole()).filter(|new| !known(new)) {
                    card.numbers.push(number);
                }
            }
            "EMAIL" => {
                let mail = whole();
                if !mail.is_empty() && !card.mails.contains(&mail) {
                    card.mails.push(mail);
                }
            }
            "ADR" => {
                let address = picked(&text, old, &[3, 2, 1, 0, 4, 5, 6], ", ");
                if !address.is_empty() {
                    card.addresses.push(joined(address.lines(), ", "));
                }
            }
            "BDAY" => card.birthday = card.birthday.or_else(|| birthday(&text)),
            "NOTE" => card.note = joined([card.note.as_str(), &whole()], "\n"),
            _ => {}
        }
    }
    if card.name.is_empty() {
        let number = card.numbers.first().map(|number| &number.number);
        let names = [&parts_of_name, &card.organisation].into_iter().chain(number).chain(card.mails.first());
        let name = names.into_iter().find(|name| !name.is_empty())?.clone();
        card.name = name;
    }
    card.name = card.name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!card.name.is_empty()).then_some(card)
}

#[must_use]
pub fn photo(bytes: &[u8]) -> Option<Vec<u8>> {
    properties(bytes).iter().filter(|property| property.name == "PHOTO").find_map(Property::photo)
}

/// A number without the characters that only format it.
fn bare(number: &str) -> String {
    number.chars().filter(|c| !c.is_whitespace() && !"()-./".contains(*c)).collect()
}

#[must_use]
pub fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(body: &str) -> Card {
        parse(format!("BEGIN:VCARD\r\n{body}\r\nEND:VCARD\r\n").as_bytes()).expect("a contact")
    }

    fn numbers(card: &Card) -> Vec<(&str, Kind)> {
        card.numbers.iter().map(|number| (number.number.as_str(), number.kind)).collect()
    }

    #[test]
    fn a_card_as_android_writes_it() {
        let card = card(concat!(
            "VERSION:2.1\r\n",
            "N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=D0=9A=D0=BE=D0=B2=D0=B0=D0=BB=D1=8C;=\r\n",
            "=D0=9E=D0=BB=D0=B5=D0=BD=D0=B0;;;\r\n",
            "FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=D0=9E=D0=BB=D0=B5=D0=BD=D0=B0=20=\r\n",
            "=D0=9A=D0=BE=D0=B2=D0=B0=D0=BB=D1=8C\r\n",
            "TEL;CELL;PREF:+380 00 123 45 67\r\n",
            "TEL;WORK:+380 00 987 65 43\r\n",
            "TEL;HOME:+380001234567\r\n",
            "EMAIL;HOME:olena@example.com\r\n",
            "ADR;HOME;CHARSET=UTF-8:;;вул. Паркова, 12, кв. 7;Київ;;;\r\n",
            "ORG:Studio;Design\r\n",
            "TITLE:Designer\r\n",
            "PHOTO;ENCODING=BASE64;JPEG:/9j/\r\n 4AAQ\r\n\r\n",
            "BDAY:--03-14\r\n",
            "NOTE;ENCODING=QUOTED-PRINTABLE:One=0D=0ATwo C:\\new\\; x\r\n",
            "X-ANDROID-CUSTOM;CHARSET=UTF-8:vnd.android.cursor.item/nickname;Ol;1;;\r\n",
            "X-KDECONNECT-ID-DEV-abc:1\r\n",
            "REV:1700000000",
        ));
        assert_eq!(card.name, "Олена Коваль");
        assert_eq!(numbers(&card), [("+380 00 123 45 67", Kind::Mobile), ("+380 00 987 65 43", Kind::Work)]);
        assert_eq!(card.mails, ["olena@example.com"]);
        assert_eq!(card.addresses, ["Київ, вул. Паркова, 12, кв. 7"]);
        assert_eq!((card.organisation.as_str(), card.title.as_str()), ("Studio, Design", "Designer"));
        assert_eq!(card.birthday, Some(Birthday { year: None, month: 3, day: 14 }));
        assert_eq!(card.note, "One\nTwo C:\\new; x", "2.1 escapes only the semicolon");
        assert!(card.has_photo);
    }

    #[test]
    fn versions_three_and_four_with_groups_folds_and_escapes() {
        let three = card(concat!(
            "VERSION:3.0\nFN:Марта\n  Гнатюк\nitem1.TEL;TYPE=CELL,VOICE:+380 00 135 62 71\n",
            "item1.X-ABLabel:mobile\nitem2.EMAIL;TYPE=INTERNET:marta\n @example.com\n",
            "ADR;TYPE=HOME:;;Садова\\, 4;Львів;;79000;Україна\nNOTE:Раз\\nдва\\; три\\, C\\\\D\nBDAY:1985-03-14T00:00:00Z",
        ));
        assert_eq!(three.name, "Марта Гнатюк");
        assert_eq!(numbers(&three), [("+380 00 135 62 71", Kind::Mobile)]);
        assert_eq!(three.mails, ["marta@example.com"]);
        assert_eq!(three.addresses, ["Львів, Садова, 4, 79000, Україна"]);
        assert_eq!(three.note, "Раз\nдва; три, C\\D");
        assert_eq!(three.birthday, Some(Birthday { year: Some(1985), month: 3, day: 14 }));

        let four = card(concat!(
            "VERSION:4.0\nN:Климчук;Орест;;;\n",
            "TEL;VALUE=uri;PREF=1;TYPE=\"voice,cell\":tel:+380-00-276-90-34;ext=5\n",
            "TEL;LABEL=\"a:b;c\";TYPE=work:0 800 000 000\nBDAY:19850314",
        ));
        assert_eq!(four.name, "Орест Климчук", "without FN the name comes from N");
        assert_eq!(numbers(&four), [("+380-00-276-90-34", Kind::Mobile), ("0 800 000 000", Kind::Work)]);
        assert_eq!(four.birthday, Some(Birthday { year: Some(1985), month: 3, day: 14 }));
    }

    #[test]
    fn a_card_without_a_name_is_called_by_what_it_has() {
        assert_eq!(card("ORG:Аптека на розі\nTEL:1").name, "Аптека на розі");
        assert_eq!(card("FN:\nN:;;;;\nTEL:+380 00 300 11 22").name, "+380 00 300 11 22");
        assert_eq!(card("EMAIL:a@example.com").name, "a@example.com");
    }

    #[test]
    fn a_latin_1_name_reads_right() {
        let bytes = b"BEGIN:VCARD\nFN;CHARSET=ISO-8859-1:Ren\xE9\nEND:VCARD";
        assert_eq!(parse(bytes).unwrap().name, "René");
    }

    #[test]
    fn broken_cards_give_nothing_and_never_panic() {
        for broken in ["", "FN:No envelope", "BEGIN:VCARD\nEND:VCARD", "BEGIN:VCARD\nFN: \nNOTE:x\nEND:VCARD"] {
            assert_eq!(parse(broken.as_bytes()), None, "{broken:?}");
        }
        let whole = concat!(
            "BEGIN:VCARD\r\nVERSION:2.1\r\nFN;ENCODING=QUOTED-PRINTABLE:=D0=9E=\r\n=D0=BB\r\nTEL;CELL:tel:é\r\n",
            "BDAY:--1\r\nADR:\\\r\nPHOTO;ENCODING=B:/9j/4AAQ=\r\nEND:VCARD\r\n"
        )
        .as_bytes();
        for end in 0..=whole.len() {
            for start in [0, end / 2] {
                let _ = (parse(&whole[start..end]), photo(&whole[start..end]));
            }
        }
        assert_eq!(card("FN:A\nBDAY:1985-13-40").birthday, None);
        assert_eq!(card("FN:A\nBDAY:щось").birthday, None);
    }

    #[test]
    fn photos_come_from_base64_and_data_addresses_but_never_from_the_network() {
        let photo = |line: &str| photo(format!("BEGIN:VCARD\n{line}\nEND:VCARD").as_bytes());
        assert_eq!(photo("PHOTO;ENCODING=BASE64;JPEG:aGVs\r\n bG8=\r\n"), Some(b"hello".to_vec()));
        assert_eq!(photo("PHOTO;ENCODING=b;TYPE=JPEG:aGVsbG8"), Some(b"hello".to_vec()));
        assert_eq!(photo("PHOTO:data:image/jpeg;base64,aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(photo("PHOTO;VALUE=uri:https://example.com/a.jpg"), None);
        assert_eq!(photo("PHOTO;ENCODING=b:***"), None);
    }
}
