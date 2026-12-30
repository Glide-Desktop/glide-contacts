mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use glide_sdk::window::{Action, Window};
use glide_sdk::{Item, Lang, Menu, Shell};
use iced::keyboard::{self, Key as Press, key::Named};
use iced::widget::image::Handle;
use iced::widget::operation;
use iced::{Element, Point, Subscription, Task};

use crate::APP_ID;
use crate::book::{self, Book, Contact, GAP, HEADING, Line, Listing, ROW};
use crate::i18n::{self, Key};
use crate::phones::{self, Phone, Request};
use crate::vcard::Kind;

const LIST: &str = "contacts";
const CARD: &str = "card";
const SEARCH: &str = "search";
const COPIED_FOR: Duration = Duration::from_millis(1400);
/// The sides of a photo in the list and on the card, for screens at a scale of 2.
const PHOTO: [u32; 2] = [64, 160];
const PHOTOS_KEPT: usize = 200;

/// One line of the card.
struct Field {
    label: &'static str,
    value: String,
    is_number: bool,
    /// The name of its copy button; `None` for what nobody copies.
    copy: Option<String>,
}

type Photo = (PathBuf, SystemTime, Option<[Handle; 2]>);

#[derive(Debug, Clone)]
pub enum Message {
    Window(Action),
    Quit,
    FolderChanged,
    Loaded(Option<Arc<Book>>),
    Phones(Vec<Phone>),
    Photos(Vec<Photo>),
    Query(String),
    Find,
    PickPhone(Option<String>),
    Scrolled(f32),
    StripPressed,
    StripMoved(Point),
    StripReleased,
    Select(usize),
    Previous,
    Next,
    Back,
    Copy(usize),
    CopyNumber,
    CopyShown(u64),
    Ask(Request),
    AskFor(Request, String),
    Answered(bool),
    Mail,
    MailTo(String),
    OpenGlidePhone,
    Opened(Result<(), String>),
}

#[derive(Debug, PartialEq, Eq)]
enum Stage<'a> {
    Loading,
    NoPhone,
    /// The phone is paired but has sent no contacts.
    NotShared(&'a str),
    Ready,
}

#[allow(clippy::struct_excessive_bools)] // Independent pieces of state, each driven by its own message
pub struct ContactsApp {
    root: PathBuf,
    window: Window,
    lang: Lang,
    book: Option<Arc<Book>>,
    loading: bool,
    /// The folder changed again while it was being read.
    outdated: bool,
    phones: Option<Vec<Phone>>,
    /// The phones that have contacts here, with how many.
    sources: Vec<(Phone, usize)>,
    /// The folder of the one phone to show.
    pick: Option<String>,
    query: String,
    listing: Listing,
    selected: Option<PathBuf>,
    current: Option<usize>,
    fields: Vec<Field>,
    /// In a narrow window the card replaces the list.
    open: bool,
    scroll: f32,
    strip: bool,
    /// Whether the list is there and narrow; one that comes back starts at its top.
    list: Option<bool>,
    copied: Option<usize>,
    copies: u64,
    photos: HashMap<PathBuf, (SystemTime, Option<[Handle; 2]>)>,
    decoding: bool,
}

fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(Option<T>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(async { tokio::task::spawn_blocking(work).await.ok() }, done)
}

fn thumbnails(path: &Path) -> Option<[Handle; 2]> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(book::photo(path)?)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let photo = reader.decode().ok()?;
    Some(PHOTO.map(|side| {
        let mut round = photo.resize_to_fill(side, side, image::imageops::FilterType::Triangle).into_rgba8();
        // Cut here and not by the widget: the software renderer knows no rounded images.
        let radius = side as f32 / 2.0;
        for (x, y, pixel) in round.enumerate_pixels_mut() {
            let away = (x as f32 + 0.5 - radius).hypot(y as f32 + 0.5 - radius);
            pixel[3] = (f32::from(pixel[3]) * (radius + 0.5 - away).clamp(0.0, 1.0)) as u8;
        }
        Handle::from_rgba(side, side, round.into_raw())
    }))
}

impl ContactsApp {
    fn t(&self, key: Key) -> &'static str {
        key.text(self.lang)
    }

    fn stage(&self) -> Stage<'_> {
        let (Some(_), Some(phones)) = (&self.book, &self.phones) else { return Stage::Loading };
        let Some(phone) = phones.iter().find(|phone| phone.connected).or(phones.first()) else { return Stage::NoPhone };
        if self.sources.is_empty() { Stage::NotShared(&phone.name) } else { Stage::Ready }
    }

    fn contact(&self, index: usize) -> Option<&Arc<Contact>> {
        self.book.as_ref()?.contacts.get(index)
    }

    fn current(&self) -> Option<&Arc<Contact>> {
        self.contact(self.current?)
    }

    fn phone_of(&self, contact: &Contact) -> Option<&Phone> {
        self.sources.iter().map(|(phone, _)| phone).find(|phone| phone.folder() == contact.folder)
    }

    /// The phones whose contacts are in the list now.
    fn shown(&self) -> impl Iterator<Item = &Phone> {
        let picked = |phone: &&Phone| self.pick.as_ref().is_none_or(|pick| phone.folder() == *pick);
        self.sources.iter().map(|(phone, _)| phone).filter(picked)
    }

    fn moment(&self, seconds: u64) -> Option<String> {
        Some(i18n::moment(self.lang, glide_config::local_time_at(seconds)?, glide_config::local_time()?))
    }

    /// When the contacts of this phone were last brought up to date, in words.
    fn updated(&self, phone: &Phone) -> Option<String> {
        self.moment(self.book.as_ref()?.updated(&phone.folder())?)
    }

    fn source(&self) -> Option<String> {
        if self.stage() != Stage::Ready {
            return None;
        }
        let shown: Vec<&Phone> = self.shown().collect();
        let names: Vec<&str> = shown.iter().map(|phone| phone.name.as_str()).collect();
        let listed = i18n::listed(self.lang, &names);
        let [phone] = shown[..] else { return Some(i18n::fill(self.lang, Key::FromSeveral, "{phones}", &listed)) };
        let source = i18n::fill(self.lang, Key::From, "{phone}", &listed);
        match self.updated(phone).filter(|_| !phone.connected) {
            Some(when) => Some(i18n::fill(self.lang, Key::SavedAt, "{when}", &when).replace("{source}", &source)),
            None => Some(source),
        }
    }

    fn footer(&self) -> String {
        if !self.query.trim().is_empty() {
            return i18n::fill(self.lang, Key::Found, "{count}", &self.listing.count.to_string());
        }
        let count = i18n::contacts(self.lang, self.listing.count);
        let latest = self.shown().filter_map(|phone| self.book.as_ref()?.updated(&phone.folder())).max();
        match latest.and_then(|seconds| self.moment(seconds)) {
            Some(when) => i18n::fill(self.lang, Key::UpdatedAt, "{count}", &count).replace("{when}", &when),
            None => count,
        }
    }

    /// Follows a change of the contacts, the phones, the picked phone or the query.
    fn refresh(&mut self) {
        let (Some(book), Some(phones)) = (self.book.clone(), &self.phones) else { return };
        self.sources = phones
            .iter()
            .map(|phone| (phone.clone(), book.count(&phone.folder())))
            .filter(|(_, count)| *count > 0)
            .collect();
        if self.shown().next().is_none() {
            self.pick = None;
        }
        let folders: Vec<String> = self.shown().map(Phone::folder).collect();
        self.listing = Listing::new(&book, &self.query, |folder| folders.iter().any(|shown| shown == folder));
        self.scroll = self.scroll.min(self.furthest());
        self.settle();
    }

    /// Finds the chosen contact in the list, or takes the first one.
    fn settle(&mut self) {
        let Some(book) = &self.book else { return };
        let selected = self.selected.as_ref();
        let chosen = selected.and_then(|path| book.contacts.iter().position(|contact| contact.path == *path));
        self.current = chosen.filter(|index| self.listing.top(*index).is_some()).or_else(|| self.listing.first());
        self.fields = self.current().map(|contact| self.fields_of(contact)).unwrap_or_default();
        self.copied = None;
    }

    fn fields_of(&self, contact: &Contact) -> Vec<Field> {
        let card = &contact.card;
        let copied = |key: Key, value: &str, is_number: bool| Field {
            label: self.t(key),
            value: value.to_string(),
            is_number,
            copy: Some(i18n::fill(self.lang, Key::CopyValue, "{value}", value)),
        };
        let plain = |key: Key, value: String| Field { label: self.t(key), value, is_number: false, copy: None };
        let numbers = card.numbers.iter().map(|number| {
            let label = match number.kind {
                Kind::Mobile => Key::Mobile,
                Kind::Work => Key::Work,
                Kind::Other => Key::Phone,
            };
            copied(label, &number.number, true)
        });
        let mails = card.mails.iter().map(|mail| copied(Key::Mail, mail, false));
        let addresses = card.addresses.iter().map(|address| copied(Key::Address, address, false));
        let birthday =
            card.birthday.map(|date| plain(Key::Birthday, i18n::day(self.lang, date.year, date.month, date.day)));
        let note = Some(&card.note).filter(|note| !note.is_empty()).map(|note| plain(Key::Note, note.clone()));
        let source = self
            .phone_of(contact)
            .map(|phone| plain(Key::Source, i18n::fill(self.lang, Key::SourcePhone, "{phone}", &phone.name)));
        numbers.chain(mails).chain(addresses).chain(birthday).chain(note).chain(source).collect()
    }

    fn is_narrow(&self) -> bool {
        self.window.size.width < 700.0
    }

    /// Whether the card stands where the list was.
    fn shows_card_only(&self) -> bool {
        self.is_narrow() && self.open && self.current.is_some()
    }

    /// The height of the search field and of the phones under it.
    fn search_height(&self) -> f32 {
        if self.sources.len() > 1 { 100.0 } else { 58.0 }
    }

    fn list_height(&self) -> f32 {
        let around = glide_sdk::window::HEADER + 1.0 + self.search_height() + view::FOOTER;
        (self.window.size.height - around).max(0.0)
    }

    fn furthest(&self) -> f32 {
        (self.listing.height - self.list_height()).max(0.0)
    }

    fn scroll_to(&mut self, top: f32) -> Task<Message> {
        self.scroll = top.clamp(0.0, self.furthest());
        operation::scroll_to(LIST, operation::AbsoluteOffset { x: 0.0, y: self.scroll })
    }

    /// Scrolls only as far as it takes to see the current contact.
    fn reveal(&mut self) -> Task<Message> {
        let Some(top) = self.current.and_then(|index| self.listing.top(index)) else { return Task::none() };
        let bottom = top + ROW + GAP - self.list_height();
        if top - HEADING < self.scroll {
            self.scroll_to(top - HEADING)
        } else if bottom > self.scroll {
            self.scroll_to(bottom)
        } else {
            Task::none()
        }
    }

    /// The height of one letter of the strip, and where the first one starts in the window.
    fn strip(&self) -> (f32, f32) {
        let (room, letters) = (self.list_height(), self.listing.letters.len().max(1) as f32);
        let step = (room / letters).min(17.0);
        let top = glide_sdk::window::HEADER + 1.0 + self.search_height();
        (step, top + (room - step * letters) / 2.0)
    }

    fn go_to_letter(&mut self, y: f32) -> Task<Message> {
        let (step, top) = self.strip();
        let last = self.listing.letters.len().saturating_sub(1);
        let index = (((y - top) / step).max(0.0) as usize).min(last);
        match self.listing.letters.get(index) {
            Some(&(_, at)) if at.min(self.furthest()) != self.scroll => self.scroll_to(at),
            _ => Task::none(),
        }
    }

    fn select(&mut self, index: Option<usize>) -> Task<Message> {
        let Some(contact) = index.and_then(|index| self.contact(index)) else { return Task::none() };
        self.selected = Some(contact.path.clone());
        self.settle();
        operation::scroll_to(CARD, operation::AbsoluteOffset { x: 0.0, y: 0.0 })
    }

    fn search(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.refresh();
        if self.query.is_empty() { self.reveal() } else { self.scroll_to(0.0) }
    }

    fn reload(&mut self) -> Task<Message> {
        self.outdated = self.loading;
        if self.loading {
            return Task::none();
        }
        self.loading = true;
        let (root, old) = (self.root.clone(), self.book.clone().unwrap_or_default());
        background(move || Arc::new(Book::load(&root, &old)), Message::Loaded)
    }

    fn copy(&mut self, index: usize) -> Task<Message> {
        let Some(field) = self.fields.get(index) else { return Task::none() };
        let write = iced::clipboard::write(field.value.clone());
        self.copied = Some(index);
        self.copies += 1;
        let shown = self.copies;
        let revert = Task::perform(async { tokio::time::sleep(COPIED_FOR).await }, move |()| Message::CopyShown(shown));
        Task::batch([write, revert])
    }

    /// Does it at once with a single choice, or asks which one.
    fn choose(choices: Vec<String>, then: impl Fn(String) -> Message, shell: &mut Shell<Message>) -> Task<Message> {
        if choices.len() > 1 {
            let items = choices.into_iter().map(|choice| Item::action(choice.clone(), then(choice))).collect();
            shell.context_menu(items);
            return Task::none();
        }
        choices.into_iter().next().map_or_else(Task::none, |choice| Task::done(then(choice)))
    }

    fn numbers(&self) -> Vec<&str> {
        self.current().map(|contact| phones::numbers(&contact.card)).unwrap_or_default()
    }

    /// Decodes the photos that are in view and not known yet, one batch at a time.
    fn load_photos(&mut self) -> Task<Message> {
        if self.decoding {
            return Task::none();
        }
        let wanted: Vec<(PathBuf, SystemTime)> = self
            .contacts_in_view()
            .filter(|contact| contact.card.has_photo)
            .filter(|contact| self.photos.get(&contact.path).is_none_or(|(stamp, _)| *stamp != contact.stamp))
            .map(|contact| (contact.path.clone(), contact.stamp))
            .collect();
        if wanted.is_empty() {
            return Task::none();
        }
        self.decoding = true;
        let decode = move || -> Vec<Photo> {
            let photo = |(path, stamp): (PathBuf, SystemTime)| {
                let photo = thumbnails(&path);
                (path, stamp, photo)
            };
            wanted.into_iter().map(photo).collect()
        };
        background(decode, |photos| Message::Photos(photos.unwrap_or_default()))
    }

    /// What every change ends with.
    fn follow(&mut self) -> Task<Message> {
        let list = (self.stage() == Stage::Ready && !self.shows_card_only()).then(|| self.is_narrow());
        let is_new = list.is_some() && list != self.list;
        self.list = list;
        let place = if is_new { self.scroll_to(self.scroll) } else { Task::none() };
        Task::batch([place, self.load_photos()])
    }

    /// The contacts of the lines in view, and the one on the card.
    fn contacts_in_view(&self) -> impl Iterator<Item = &Arc<Contact>> {
        let lines = self.lines_in_view().1.iter();
        let listed = lines.filter_map(|(_, line)| match line {
            Line::Contact(index) => self.contact(*index),
            Line::Letter(_) => None,
        });
        listed.chain(self.current())
    }

    fn lines_in_view(&self) -> (f32, &[(f32, Line)], f32) {
        let spare = 4.0 * ROW;
        self.listing.between(self.scroll - spare, self.scroll + self.list_height() + spare)
    }

    #[allow(clippy::too_many_lines)] // One arm per message; each is short
    fn handle(&mut self, message: Message, shell: &mut Shell<Message>) -> Task<Message> {
        match message {
            Message::Window(action) => shell.window_action(action),
            Message::Quit => shell.exit(),
            Message::FolderChanged => return self.reload(),
            Message::Loaded(book) => {
                self.loading = false;
                if book.is_some() {
                    self.book = book;
                    self.refresh();
                }
                if self.outdated {
                    return self.reload();
                }
            }
            Message::Phones(phones) => {
                self.phones = Some(phones);
                self.refresh();
            }
            Message::Photos(photos) => {
                // Nothing at all means that a photo broke the decoder: leave photos alone from here on.
                self.decoding = photos.is_empty();
                if self.photos.len() + photos.len() > PHOTOS_KEPT {
                    let near: Vec<PathBuf> = self.contacts_in_view().map(|contact| contact.path.clone()).collect();
                    self.photos.retain(|path, _| near.contains(path));
                }
                self.photos.extend(photos.into_iter().map(|(path, stamp, photo)| (path, (stamp, photo))));
            }
            Message::Query(query) => return self.search(query),
            Message::Find => {
                self.open = false;
                return Task::batch([operation::focus(SEARCH), operation::select_all(SEARCH)]);
            }
            Message::PickPhone(pick) => {
                self.pick = pick;
                self.refresh();
                return self.scroll_to(0.0);
            }
            Message::Scrolled(top) => self.scroll = top,
            Message::StripPressed => {
                self.strip = true;
                return self.go_to_letter(shell.pointer().y);
            }
            Message::StripMoved(at) => return self.go_to_letter(at.y),
            Message::StripReleased => self.strip = false,
            Message::Select(index) => {
                self.open = true;
                return self.select(Some(index));
            }
            Message::Previous | Message::Next => {
                let step = if matches!(message, Message::Next) { Listing::next } else { Listing::previous };
                let index = self.current.and_then(|index| step(&self.listing, index));
                return Task::batch([self.select(index), self.reveal()]);
            }
            Message::Back => self.open = false,
            Message::Copy(index) => return self.copy(index),
            Message::CopyNumber => {
                let number = self.numbers().first().map(ToString::to_string);
                let index = number.and_then(|number| self.fields.iter().position(|field| field.value == number));
                return index.map_or_else(Task::none, |index| self.copy(index));
            }
            Message::CopyShown(shown) => {
                if shown == self.copies {
                    self.copied = None;
                }
            }
            Message::Ask(request) => {
                let numbers = self.numbers().into_iter().map(str::to_string).collect();
                return Self::choose(numbers, move |number| Message::AskFor(request, number), shell);
            }
            Message::AskFor(request, number) => {
                let Some(phone) = self.current().and_then(|contact| self.phone_of(contact)) else {
                    return Task::none();
                };
                return Task::perform(phones::ask(request, phone.id.clone(), number), Message::Answered);
            }
            Message::Answered(taken) => {
                if !taken {
                    shell.toast(self.t(Key::PhoneRefused));
                }
            }
            Message::Mail => {
                let mails = self.current().map(|contact| contact.card.mails.clone()).unwrap_or_default();
                return Self::choose(mails, Message::MailTo, shell);
            }
            Message::MailTo(mail) => {
                let open = move || {
                    let address = glide_config::uri::encode(Path::new(&mail)).replace("%40", "@");
                    glide_sdk::system::open(&format!("mailto:{address}"), APP_ID).map_err(|err| err.to_string())
                };
                return background(open, |done| Message::Opened(done.unwrap_or(Ok(()))));
            }
            Message::OpenGlidePhone => {
                let open = || {
                    let program = std::process::Command::new("glide-phone");
                    glide_sdk::system::spawn_detached(program, APP_ID).map_err(|err| format!("glide-phone: {err}"))
                };
                return background(open, |done| Message::Opened(done.unwrap_or(Ok(()))));
            }
            Message::Opened(done) => {
                if let Err(error) = done {
                    shell.toast(i18n::fill(self.lang, Key::NotOpened, "{error}", &error));
                }
            }
        }
        Task::none()
    }

    fn escape(&mut self, captured: bool) -> Task<Message> {
        if self.shows_card_only() && !captured {
            self.open = false;
        } else if !self.query.is_empty() {
            return self.search(String::new());
        }
        Task::none()
    }

    fn press(&mut self, event: &keyboard::Event, captured: bool, shell: &mut Shell<Message>) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, physical_key, modifiers, text, .. } = event else { return Task::none() };
        if *key == Press::Named(Named::Escape) {
            return self.escape(captured);
        }
        if captured {
            return Task::none();
        }
        let plain = !modifiers.control() && !modifiers.alt() && !modifiers.logo();
        match key {
            Press::Named(Named::Tab) if plain && modifiers.shift() => return operation::focus_previous(),
            Press::Named(Named::Tab) if plain => return operation::focus_next(),
            Press::Named(Named::ArrowUp) if plain => return self.handle(Message::Previous, shell),
            Press::Named(Named::ArrowDown) if plain => return self.handle(Message::Next, shell),
            Press::Named(Named::Enter) if self.is_narrow() && self.current.is_some() => {
                self.open = true;
                return Task::none();
            }
            _ => {}
        }
        if let Some(message) =
            glide_sdk::menu::shortcut(&glide_sdk::App::menus(self, shell), key, *physical_key, *modifiers)
        {
            return self.handle(message, shell);
        }
        match text {
            Some(text) if plain => self.type_to_search(text),
            _ => Task::none(),
        }
    }

    fn type_to_search(&mut self, text: &str) -> Task<Message> {
        let query = format!("{}{text}", self.query);
        if text.contains(char::is_control) || query.trim().is_empty() || self.stage() != Stage::Ready {
            return Task::none();
        }
        self.open = false;
        Task::batch([self.search(query), operation::focus(SEARCH), operation::move_cursor_to_end(SEARCH)])
    }
}

impl glide_sdk::App for ContactsApp {
    type Message = Message;

    fn new(shell: &mut Shell<Message>) -> (Self, Task<Message>) {
        let app = Self {
            root: glide_config::data_home().unwrap_or_default().join("kpeoplevcard"),
            window: *shell.window(),
            lang: shell.lang(),
            book: None,
            loading: false,
            outdated: false,
            phones: None,
            sources: Vec::new(),
            pick: None,
            query: String::new(),
            listing: Listing::default(),
            selected: None,
            current: None,
            fields: Vec::new(),
            open: false,
            scroll: 0.0,
            strip: false,
            list: None,
            copied: None,
            copies: 0,
            photos: HashMap::new(),
            decoding: false,
        };
        (app, Task::none())
    }

    fn title(&self, _: &Shell<Message>) -> String {
        self.t(Key::Title).to_string()
    }

    fn update(&mut self, message: Message, shell: &mut Shell<Message>) -> Task<Message> {
        let task = self.handle(message, shell);
        Task::batch([task, self.follow()])
    }

    fn view<'a>(&'a self, shell: &'a Shell<Message>) -> Element<'a, Message> {
        view::view(self, shell.paint())
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run_with(self.root.clone(), |root| crate::watch::changes(root))
                .map(|()| Message::FolderChanged),
            Subscription::run(phones::changes).map(Message::Phones),
        ])
    }

    fn menus(&self, _: &Shell<Message>) -> Vec<Menu<Message>> {
        let ready = self.stage() == Stage::Ready;
        let near = |step: fn(&Listing, usize) -> Option<usize>| {
            ready && self.current.and_then(|index| step(&self.listing, index)).is_some()
        };
        let mut view = vec![
            Item::action(self.t(Key::PreviousContact), Message::Previous).enabled(near(Listing::previous)),
            Item::action(self.t(Key::NextContact), Message::Next).enabled(near(Listing::next)),
        ];
        if self.sources.len() > 1 {
            view.push(Item::separator());
            view.push(Item::action(self.t(Key::AllPhones), Message::PickPhone(None)).checked(self.pick.is_none()));
            view.extend(self.sources.iter().map(|(phone, _)| {
                let folder = Some(phone.folder());
                let on = self.pick == folder;
                Item::action(phone.name.clone(), Message::PickPhone(folder)).checked(on)
            }));
        }
        vec![
            Menu::new(
                self.t(Key::Title),
                vec![
                    Item::action(self.t(Key::OpenGlidePhone), Message::OpenGlidePhone),
                    Item::separator(),
                    Item::action(self.t(Key::Quit), Message::Quit).shortcut("Ctrl+Q"),
                ],
            ),
            Menu::new(
                self.t(Key::Edit),
                vec![
                    Item::action(self.t(Key::Find), Message::Find).shortcut("Ctrl+F").enabled(ready),
                    Item::action(self.t(Key::CopyNumber), Message::CopyNumber)
                        .shortcut("Ctrl+C")
                        .enabled(!self.numbers().is_empty()),
                ],
            ),
            Menu::new(self.t(Key::View), view),
        ]
    }

    fn look_changed(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.lang = shell.lang();
        self.settle();
        Task::none()
    }

    fn window_changed(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.window = *shell.window();
        self.scroll = self.scroll.min(self.furthest());
        self.follow()
    }

    fn key(&mut self, event: &keyboard::Event, captured: bool, shell: &mut Shell<Message>) -> Task<Message> {
        let task = self.press(event, captured, shell);
        Task::batch([task, self.follow()])
    }
}
