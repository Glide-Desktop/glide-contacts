use std::path::PathBuf;
use std::sync::Arc;

use glide_sdk::app::Event;
use glide_sdk::{Chrome, Harness, Lang, Look};
use iced::Size;
use iced::keyboard::{self, Key as Press, Modifiers, key::Named};
use iced::widget::image::Handle;

use super::{ContactsApp, Message, Stage};
use crate::book::{Contact, INDEX, tests::Folder};
use crate::phones::{Request, paired};

const PEOPLE: [(&str, &str); 11] = [
    (
        "Андрій Бондар",
        "ORG:Столярна майстерня\r\nTEL;CELL:+380 00 214 70 15\r\nTEL;WORK:+380 00 555 01 20\r\nEMAIL:bondar@example.com",
    ),
    ("Аптека на розі", "TEL:+380 00 300 11 22\r\nADR:;;вул. Садова, 4;;;;"),
    ("Богдан Левчук", "TEL;CELL:+380 00 418 33 90"),
    ("Вікторія Савчук", "ORG:Викладачка музики\r\nTEL;CELL:+380 00 767 24 08\r\nEMAIL:savchuk@example.com"),
    ("Ганна Мельник", "TEL;CELL:+380 00 902 15 47\r\nBDAY:--05-02"),
    ("Дмитро Ткач", "ORG:Сервіс велосипедів\r\nTEL;WORK:+380 00 641 08 08"),
    ("Марта Гнатюк", "TEL;CELL:+380 00 135 62 71\r\nEMAIL:marta@example.com"),
    (
        "Олена Коваль",
        "ORG:Студія «Лінія»\r\nTITLE:дизайнерка\r\nTEL;WORK:+380 00 987 65 43\r\nTEL;CELL:+380 00 123 45 67\r\nEMAIL:olena@example.com\r\nADR:;;вул. Паркова, 12, кв. 7;Київ;;;\r\nBDAY:--03-14\r\nNOTE:Краще писати, ніж дзвонити. Ключ від майстерні лишила в сусідів.",
    ),
    ("Орест Климчук", "TEL;CELL:+380 00 276 90 34"),
    ("Софія Руденко", "ORG:Бібліотека\r\nTEL;WORK:+380 00 480 12 12\r\nEMAIL:rudenko@example.com"),
    ("Тарас Шевчик", "TEL;CELL:+380 00 819 44 03"),
];

const BOTH: &str = r#"[
    {"id":"p6","name":"Pixel 6","pair_state":"Paired","connected":true,"can_dial":true,"can_sms":true},
    {"id":"tab","name":"Galaxy Tab","pair_state":"Paired","connected":true}
]"#;
const AWAY: &str = r#"[{"id":"p6","name":"Pixel 6","pair_state":"Paired","connected":false,"can_sms":true}]"#;

/// The PHOTO line of a landscape picture.
fn photo() -> String {
    use base64::Engine as _;
    let mut png = std::io::Cursor::new(Vec::new());
    let picture = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x / 2) as u8, 120, y as u8]));
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    format!("PHOTO;ENCODING=BASE64;PNG:{}", base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
}

struct Test {
    folder: Folder,
    app: Harness<ContactsApp>,
}

impl Test {
    /// The first eight people are on one phone, the rest on another.
    fn new(name: &str, look: Look, size: Size) -> Self {
        let folder = Folder::new(name);
        for (index, (name, lines)) in PEOPLE.iter().enumerate() {
            folder.save(if index < 8 { "p6" } else { "tab" }, &index.to_string(), &format!("FN:{name}\r\n{lines}"));
        }
        let (name, lines) = PEOPLE[6];
        folder.save("p6", "6", &format!("FN:{name}\r\n{lines}\r\n{}", photo()));
        std::fs::write(folder.0.join("glide-phone-p6").join(INDEX), "{}").unwrap();
        let mut app = Harness::new(crate::APP_ID, look, size).chrome(Chrome::Own);
        app.message(Message::Loaded(Some(Arc::new(folder.load()))));
        Self { folder, app }
    }

    fn wide(name: &str) -> Self {
        Self::new(name, ukrainian(), Size::new(1040.0, 728.0)).phones(BOTH)
    }

    fn phones(mut self, json: &str) -> Self {
        self.app.message(Message::Phones(paired(json)));
        self
    }

    fn press(&mut self, key: Press, text: Option<&str>, modifiers: Modifiers) {
        self.app.send(Event::Key(
            keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                key,
                physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers,
                text: text.map(Into::into),
                repeat: false,
            },
            false,
        ));
    }

    fn named(&mut self, key: Named) {
        self.press(Press::Named(key), None, Modifiers::empty());
    }

    fn name(&self) -> &str {
        self.app.app().current().map_or("", |contact| &contact.card.name)
    }
}

fn ukrainian() -> Look {
    Look { language: Some(Lang::Uk), ..Look::default() }
}

#[test]
fn what_the_window_shows_follows_the_phones_and_their_contacts() {
    let mut test = Test::new("stages", ukrainian(), Size::new(1040.0, 728.0));
    assert_eq!(test.app.app().stage(), Stage::Loading, "nothing is claimed before the phones are known");
    test = test.phones("[]");
    assert_eq!((test.app.app().stage(), test.app.app().source()), (Stage::NoPhone, None));
    test = test.phones(r#"[{"id":"new","name":"Nokia","pair_state":"Paired","connected":true}]"#);
    assert_eq!(test.app.app().stage(), Stage::NotShared("Nokia"));

    test = test.phones(BOTH);
    let app = test.app.app();
    assert_eq!(app.stage(), Stage::Ready);
    assert_eq!(app.source().as_deref(), Some("З телефонів Pixel 6 і Galaxy Tab"));
    assert!(app.footer().starts_with("11 контактів, оновлено о "), "{}", app.footer());

    test = test.phones(AWAY);
    let app = test.app.app();
    assert_eq!(app.listing.count, 8, "a phone that is no longer paired is not shown");
    assert!(app.source().unwrap().starts_with("З телефона Pixel 6, збережено о "));
    let _ = test.app.view();
    test.app.message(Message::Loaded(Some(Arc::default())));
    assert_eq!(test.app.app().stage(), Stage::NotShared("Pixel 6"));
    let _ = test.app.view();
}

#[test]
fn one_phone_can_be_picked_and_the_choice_goes_with_its_contacts() {
    let mut test = Test::wide("pick");
    test.app.message(Message::PickPhone(Some("glide-phone-tab".into())));
    assert_eq!((test.app.app().listing.count, test.name()), (3, "Орест Климчук"));
    assert_eq!(test.app.app().source().as_deref(), Some("З телефона Galaxy Tab"));
    assert_eq!(test.app.app().footer(), "3 контакти", "this phone left no time");
    test = test.phones(AWAY);
    assert_eq!((test.app.app().listing.count, &test.app.app().pick), (8, &None));
}

#[test]
fn typing_searches_escape_clears_and_arrows_move() {
    let mut test = Test::wide("keys");
    assert_eq!(test.name(), "Андрій Бондар", "the first contact is open");
    test.named(Named::ArrowUp);
    test.named(Named::ArrowDown);
    test.named(Named::ArrowDown);
    assert_eq!(test.name(), "Богдан Левчук", "a letter between them is stepped over");

    test.press(Press::Named(Named::Space), Some(" "), Modifiers::empty());
    assert_eq!(test.app.app().query, "", "a space starts no search");
    for letter in ["о", "л", "е"] {
        test.press(Press::Character(letter.into()), Some(letter), Modifiers::empty());
    }
    assert_eq!((test.app.app().query.as_str(), test.name()), ("оле", "Олена Коваль"));
    assert_eq!(test.app.app().footer(), "Знайдено: 1");
    test.press(Press::Character("q".into()), Some("q"), Modifiers::ALT);
    assert_eq!(test.app.app().query, "оле");
    test.app.message(Message::Query("Зорян".into()));
    assert!(test.app.app().current().is_none());
    let _ = test.app.view();
    test.named(Named::Escape);
    assert_eq!((test.app.app().query.as_str(), test.name()), ("", "Богдан Левчук"), "the choice from before is back");
}

#[test]
fn a_narrow_window_shows_the_list_and_then_the_card() {
    let mut test = Test::new("narrow", ukrainian(), Size::new(420.0, 720.0)).phones(BOTH);
    assert!(!test.app.app().shows_card_only());
    test.app.message(Message::Select(2));
    assert!(test.app.app().shows_card_only());
    let _ = test.app.view();
    assert_eq!(test.app.app().list, None);
    test.named(Named::Escape);
    assert!(!test.app.app().shows_card_only());
    assert_eq!(test.app.app().list, Some(true), "the list is back, at the place it was left");
    test.named(Named::Enter);
    assert!(test.app.app().shows_card_only());
    test.press(Press::Character("м".into()), Some("м"), Modifiers::empty());
    assert!(!test.app.app().shows_card_only(), "typing goes back to the list");
}

#[test]
fn copying_shows_a_check_until_its_own_time_is_up() {
    let mut test = Test::wide("copy");
    test.app.message(Message::Copy(0));
    test.app.message(Message::Copy(1));
    test.app.message(Message::CopyShown(1));
    assert_eq!(test.app.app().copied, Some(1), "the end of the first copy leaves the second one alone");
    test.app.message(Message::CopyShown(2));
    assert_eq!(test.app.app().copied, None);
}

#[test]
fn the_card_lists_every_field_and_ends_with_its_phone() {
    let mut test = Test::wide("fields");
    test.app.message(Message::Select(7));
    let fields: Vec<_> = test.app.app().fields.iter().map(|field| (field.label, field.value.as_str())).collect();
    assert_eq!(
        fields,
        [
            ("Робочий", "+380 00 987 65 43"),
            ("Мобільний", "+380 00 123 45 67"),
            ("Пошта", "olena@example.com"),
            ("Адреса", "Київ, вул. Паркова, 12, кв. 7"),
            ("День народження", "14 березня"),
            ("Нотатка", "Краще писати, ніж дзвонити. Ключ від майстерні лишила в сусідів."),
            ("Звідки", "Телефон Pixel 6"),
        ]
    );
    let copied: Vec<_> = test.app.app().fields.iter().map(|field| field.copy.is_some()).collect();
    assert_eq!(copied, [true, true, true, true, false, false, false]);
    assert_eq!(test.app.app().numbers(), ["+380 00 123 45 67", "+380 00 987 65 43"]);
    test.app.message(Message::Ask(Request::Sms));
    test.app.message(Message::CopyNumber);
    assert_eq!(test.app.app().copied, Some(1), "the mobile number is the one that is copied");
}

#[test]
fn a_letter_of_the_strip_scrolls_to_its_contacts() {
    let mut test = Test::new("strip", ukrainian(), Size::new(1040.0, 400.0)).phones(BOTH);
    let (step, top) = test.app.app().strip();
    let furthest = test.app.app().furthest();
    test.app.message(Message::StripMoved(iced::Point::new(0.0, top + step * 1.5)));
    let app = test.app.app();
    assert_eq!((app.listing.letters[1].0, app.scroll), ('Б', app.listing.letters[1].1));
    for (y, scroll) in [(-50.0, 0.0), (9000.0, furthest)] {
        test.app.message(Message::StripMoved(iced::Point::new(0.0, y)));
        assert_eq!(test.app.app().scroll, scroll);
    }
}

#[test]
fn a_photo_becomes_a_small_round_and_a_broken_one_nothing() {
    let folder = Folder::new("photo");
    let good = folder.save("p6", "1", &format!("FN:А\r\n{}", photo()));
    let broken = folder.save("p6", "2", "FN:Б\r\nPHOTO;ENCODING=BASE64;JPEG:/9j/4AAQ");
    let photos = super::thumbnails(&good).expect("a decoded photo");
    for (photo, side) in photos.into_iter().zip(super::PHOTO) {
        let Handle::Rgba { width, height, pixels, .. } = photo else { panic!("pixels") };
        assert_eq!((width, height), (side, side));
        let middle = (side * side / 2 + side / 2) as usize * 4;
        assert_eq!((pixels[3], pixels[middle + 3]), (0, 255), "the corners are cut off");
    }
    assert!(super::thumbnails(&broken).is_none() && super::thumbnails(&PathBuf::from("/nowhere.vcf")).is_none());
}

/// `GLIDE_CONTACTS_PREVIEW=<folder> cargo test preview -- --ignored` draws every state into that folder.
#[test]
#[ignore = "writes preview images for visual inspection"]
fn preview() {
    use glide_sdk::theme::Appearance;
    use iced::advanced::renderer::{self, Headless as _};
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Shell, clipboard, layout};
    use iced::{Color, Font, Pixels, Rectangle, Renderer, mouse, window};

    glide_sdk::theme::use_ui_family(None);
    let out = PathBuf::from(std::env::var_os("GLIDE_CONTACTS_PREVIEW").expect("a folder for the images"));
    let look = |appearance| Look { appearance, motion_scale: 0.0, ..ukrainian() };
    let (dark, light) = (look(Appearance::Dark), look(Appearance::Light));
    let (wide, narrow) = (Size::new(1040.0, 728.0), Size::new(420.0, 720.0));
    let one = r#"[{"id":"p6","name":"Pixel 6","pair_state":"Paired","connected":true,"can_dial":true,"can_sms":true}]"#;
    let select = Message::Select(7);
    let boards = [
        ("main", dark.clone(), wide, one, vec![select.clone(), Message::Copy(2)]),
        ("light", light.clone(), wide, one, vec![Message::Select(6)]),
        ("not-found", dark.clone(), wide, one, vec![Message::Query("Зорян".into())]),
        ("offline", light.clone(), wide, AWAY, vec![select.clone()]),
        ("two-phones", dark.clone(), wide, BOTH, vec![Message::Select(8)]),
        ("not-shared", dark.clone(), wide, one, vec![Message::Loaded(Some(Arc::default()))]),
        ("no-phone", light, wide, "[]", vec![]),
        ("narrow-list", dark.clone(), narrow, one, vec![]),
        ("narrow-card", dark, narrow, one, vec![select]),
    ];
    for (name, look, size, phones, messages) in boards {
        let mut test = Test::new("preview", look, size).phones(phones);
        for message in messages {
            test.app.message(message);
        }
        let contacts = &test.app.app().book.as_ref().unwrap().contacts;
        let photo = |contact: &Arc<Contact>| (contact.path.clone(), contact.stamp, super::thumbnails(&contact.path));
        let photos = contacts.iter().map(photo).collect();
        test.app.message(Message::Photos(photos));
        let bounds = Rectangle::with_size(size);
        let mut element = test.app.view();
        let mut tree = Tree::new(&element);
        let mut renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT, Pixels(14.0)));
        let node = element.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(size, size));
        element.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(std::time::Instant::now())),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut Vec::new()),
            &bounds,
        );
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &test.app.theme(),
            &renderer::Style { text_color: test.app.shell().paint().fg_1() },
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &bounds,
        );
        let Renderer::Secondary(renderer) = &mut renderer else { unreachable!() };
        let (width, height) = (size.width as u32, size.height as u32);
        let rgba = renderer.screenshot(Size::new(width, height), 1.0, Color::BLACK);
        let file = out.join(format!("{name}.png"));
        image::save_buffer(file, &rgba, width, height, image::ColorType::Rgba8).expect("the preview is saved");
        assert!(test.folder.0.exists());
    }
}
