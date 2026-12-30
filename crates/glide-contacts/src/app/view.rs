use glide_sdk::glide_iced::{self, style};
use glide_sdk::theme::{R2, R3, SP2, SP3, SP4, TextStyle};
use glide_sdk::widget::{self as ui, Glyph, Size, Tone, Wrapping};
use glide_sdk::window::{self, Header, Side};
use glide_sdk::{Icon as SdkIcon, Paint};
use iced::border::Radius;
use iced::widget::{Column, Row, Space, button, column, container, mouse_area, row, stack, text_input};
use iced::{Alignment, Color, ContentFit, Element, Fill, Length, Padding, color};

use super::{CARD, ContactsApp, Field, LIST, Message, SEARCH, Stage};
use crate::book::{Contact, GAP, HEADING, Line, ROW};
use crate::i18n::{self, Key};
use crate::icons::Icon;
use crate::phones::Request;

const LIST_WIDTH: f32 = 300.0;
const STRIP: f32 = 20.0;
/// The line above the footer, its text and the room around it.
pub const FOOTER: f32 = 35.0;

const NAME: TextStyle = TextStyle { weight: 580, ..TextStyle::HEAD };
const LETTER: TextStyle = TextStyle { weight: 640, ..TextStyle::CAP };
const LABEL: TextStyle = TextStyle { line_height_px: 20.0, ..TextStyle::CALL };

const TINTS: [Color; 8] = [
    color!(0x3f_9639),
    color!(0x6a_6459),
    color!(0xcf_6524),
    color!(0x7a_4dbb),
    color!(0x12_8b7e),
    color!(0x2f_6fd0),
    color!(0xc8_483c),
    color!(0xb5_7e10),
];

/// A choice of the phone picker: the folder of a phone, or all of them.
#[derive(Clone, PartialEq)]
struct Choice {
    folder: Option<String>,
    name: String,
    count: usize,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

pub fn view<'a>(app: &'a ContactsApp, paint: &'a Paint) -> Element<'a, Message> {
    let corner = app.window.corner();
    let bottom = |side: Side| window::side_corners(side, corner);
    let content: Element<'a, Message> = match app.stage() {
        Stage::Loading => Space::new().width(Fill).height(Fill).into(),
        Stage::NoPhone => no_phone(app, paint),
        Stage::NotShared(phone) => not_shared(app, paint, phone),
        Stage::Ready if app.shows_card_only() => card_side(app, paint),
        Stage::Ready if app.is_narrow() => list_side(app, paint, app.window.size.width, bottom(Side::Bottom)),
        Stage::Ready => row![
            list_side(app, paint, LIST_WIDTH - 1.0, bottom(Side::BottomLeft)),
            ui::vertical_separator(paint),
            card_side(app, paint)
        ]
        .into(),
    };
    let body = column![header(app, paint), ui::separator(paint), content];
    let mut layers: Vec<Element<'a, Message>> = vec![ui::pane(paint.win_bg(), corner, body).into()];
    if !app.window.edge_to_edge() {
        layers.push(window::resize_handles(Message::Window));
    }
    if app.strip {
        // Over the whole window, so that a drag along the narrow strip may wander off it.
        let everywhere = mouse_area(Space::new().width(Fill).height(Fill))
            .on_move(Message::StripMoved)
            .on_release(Message::StripReleased)
            .on_exit(Message::StripReleased);
        layers.push(everywhere.into());
    }
    stack(layers).into()
}

fn header<'a>(app: &'a ContactsApp, paint: &Paint) -> Element<'a, Message> {
    let mut header =
        Header::new(app.t(Key::Title)).subtitle(app.source()).labels(app.t(Key::Maximize), app.t(Key::Close));
    if app.shows_card_only() {
        header = header.leading(ui::icon_button(paint, Icon::Back, app.t(Key::Back), Some(Message::Back), false));
    }
    window::header(paint, &app.window, header, Message::Window, Message::Quit, 0.0)
}

fn list_side<'a>(app: &'a ContactsApp, paint: &'a Paint, width: f32, corners: Radius) -> Element<'a, Message> {
    let input = text_input(app.t(Key::SearchHint), &app.query).id(SEARCH).on_input(Message::Query);
    let clear = (!app.query.is_empty()).then(|| Message::Query(String::new()));
    let mut search = column![ui::search_input(paint, input, clear, app.t(Key::ClearSearch))].spacing(SP2);
    if app.sources.len() > 1 {
        search = search.push(phone_picker(app, paint));
    }

    let (above, lines, below) = app.lines_in_view();
    let mut list = column![Space::new().height(above)].width(Fill).padding([0.0, SP2]);
    for (_, line) in lines {
        list = list.push(match line {
            Line::Letter(letter) => heading(paint, *letter),
            Line::Contact(index) => contact_row(app, paint, *index, width - 2.0 * SP2 - STRIP),
        });
    }
    if app.listing.count == 0 {
        let nobody = i18n::fill(app.lang, Key::NobodyFor, "{query}", app.query.trim());
        let nobody = ui::text(nobody, TextStyle::CALL).color(paint.fg_2()).align_x(Alignment::Center).width(Fill);
        list = list.push(container(nobody).padding([24.0, SP3]));
    }
    let list = ui::overlay_scrollable(paint, list.push(Space::new().height(below)))
        .id(LIST)
        .on_scroll(|view| Message::Scrolled(view.absolute_offset().y))
        .width(Fill)
        .height(Fill);

    let footer = ui::text(app.footer(), TextStyle::CAP).color(paint.fg_2()).wrapping(Wrapping::None);
    let background = paint.bar_bg();
    container(column![
        container(search).padding(SP3).height(app.search_height()),
        row![list, letter_strip(app, paint)].height(Fill),
        ui::separator(paint),
        container(footer).padding([9.0, 20.0]).height(FOOTER - 1.0).width(Fill).clip(true),
    ])
    .width(width)
    .height(Fill)
    .style(move |_| style::rounded(background, corners))
    .into()
}

fn phone_picker<'a>(app: &'a ContactsApp, paint: &Paint) -> Element<'a, Message> {
    let all = app.sources.iter().map(|(_, count)| count).sum();
    let mut choices = vec![Choice { folder: None, name: app.t(Key::AllPhones).to_string(), count: all }];
    choices.extend(app.sources.iter().map(|(phone, count)| Choice {
        folder: Some(phone.folder()),
        name: phone.name.clone(),
        count: *count,
    }));
    let chosen = choices.iter().find(|choice| choice.folder == app.pick).cloned();
    let picker = ui::dropdown_decorated(
        paint,
        Some(ui::icon(SdkIcon::Phone, 16.0, paint.fg_2())),
        TextStyle::MENU_ITEM,
        choices,
        chosen,
        |choice| Message::PickPhone(choice.folder),
        |choice| (None, Some(choice.count.to_string())),
        None,
    );
    ui::tooltip(paint, picker, app.t(Key::PickPhone))
}

fn heading<'a>(paint: &Paint, letter: char) -> Element<'a, Message> {
    container(ui::text(letter.to_string(), LETTER).color(paint.fg_2()))
        .padding(Padding { top: 7.0, right: SP3, bottom: 0.0, left: SP3 })
        .height(HEADING)
        .into()
}

fn avatar<'a>(app: &ContactsApp, contact: &Contact, side: f32, letter: TextStyle) -> Element<'a, Message> {
    if let Some((_, Some([small, large]))) = app.photos.get(&contact.path).filter(|_| contact.card.has_photo) {
        let photo = if side > 32.0 { large } else { small };
        return ui::picture(photo.clone(), side, side, ContentFit::Cover, 0.0);
    }
    let tint = TINTS[contact.tint() % TINTS.len()];
    container(ui::text(contact.initial().to_string(), letter).color(Color::WHITE))
        .center(side)
        .style(move |_| style::rounded(tint, side / 2.0))
        .into()
}

fn contact_row<'a>(app: &ContactsApp, paint: &Paint, index: usize, width: f32) -> Element<'a, Message> {
    let Some(contact) = app.contact(index) else { return Space::new().height(ROW + GAP).into() };
    let paint = *paint;
    let selected = app.current == Some(index);
    let ink = if selected { paint.acc_soft_fg() } else { paint.fg_1() };
    let work = contact.work();
    let second = match contact.card.numbers.first() {
        Some(number) if work.is_empty() => number.number.clone(),
        _ => work,
    };
    let letter = TextStyle { size_px: 14.0, line_height_px: 16.0, weight: 640, ..TextStyle::CAP };
    let room = width - 2.0 * 10.0 - 32.0 - SP3;
    let line = |content: &str, style: TextStyle, color: Color| {
        ui::text(ui::elide_end(content, room, style), style).color(color).wrapping(Wrapping::None)
    };
    let mut words = column![line(&contact.card.name, NAME, ink)];
    if !second.is_empty() {
        words = words.push(line(&second, TextStyle::CAP, paint.fg_2()));
    }
    let content = row![avatar(app, contact, 32.0, letter), words].spacing(SP3).align_y(Alignment::Center).height(Fill);
    let control = button(content).on_press(Message::Select(index)).padding([0.0, 10.0]).width(Fill).height(ROW);
    let control = glide_iced::widgets::button(control, move |status| {
        let base = if selected { paint.acc_soft() } else { Color::TRANSPARENT };
        style::flat(paint.layered(base, status), ink, R2)
    });
    container(control).height(ROW + GAP).into()
}

fn letter_strip<'a>(app: &ContactsApp, paint: &Paint) -> Element<'a, Message> {
    let (step, _) = app.strip();
    // shortcut: with very many letters in a low window they only get smaller; drop every other one if that is unreadable.
    let size = (step * 0.65).clamp(5.0, 11.0);
    let style = TextStyle { size_px: size, line_height_px: step, weight: 600, ..TextStyle::CAP };
    let ink = paint.fg_2();
    let letters = app.listing.letters.iter().map(|(letter, _)| {
        container(ui::text(letter.to_string(), style).color(ink).wrapping(Wrapping::None)).height(step).into()
    });
    let letters = Column::with_children(letters).align_x(Alignment::Center);
    mouse_area(container(letters).center_x(STRIP).center_y(Fill)).on_press(Message::StripPressed).into()
}

fn card_side<'a>(app: &'a ContactsApp, paint: &'a Paint) -> Element<'a, Message> {
    let Some(contact) = app.current() else { return nobody_found(app, paint) };
    let mut side = column![];
    if let Some(phone) = app.phone_of(contact).filter(|phone| !phone.connected) {
        let said = match app.updated(phone) {
            Some(when) => i18n::fill(app.lang, Key::OfflineSaved, "{when}", &when),
            None => app.t(Key::Offline).to_string(),
        };
        side = side.push(offline(paint, said.replace("{phone}", &phone.name)));
    }
    side.push(card(app, paint, contact)).width(Fill).height(Fill).into()
}

fn offline<'a>(paint: &Paint, said: String) -> Element<'a, Message> {
    let background = paint.warn_soft();
    let said = ui::text(said, TextStyle::CALL).color(paint.fg_1()).width(Fill);
    container(row![ui::icon(SdkIcon::Phone, 16.0, paint.warn()), said].spacing(10).align_y(Alignment::Center))
        .padding([10.0, 20.0])
        .width(Fill)
        .style(move |_| style::rounded(background, 0.0))
        .into()
}

fn card<'a>(app: &'a ContactsApp, paint: &Paint, contact: &'a Contact) -> Element<'a, Message> {
    let letter = TextStyle { size_px: 32.0, line_height_px: 36.0, weight: 640, ..TextStyle::T1 };
    let mut words = column![ui::text(contact.card.name.as_str(), TextStyle::T1).wrapping(Wrapping::WordOrGlyph)];
    let work = contact.work();
    if !work.is_empty() {
        words = words.push(ui::text(work, TextStyle::BODY).color(paint.fg_2())).spacing(2);
    }
    let head = row![avatar(app, contact, 80.0, letter), words.width(Fill)].spacing(20).align_y(Alignment::Center);

    let phone = app.phone_of(contact);
    let mut actions = Vec::new();
    let action = |glyph: Icon, label: Key, tone: Tone, message: Option<Message>| {
        ui::glyph_button(paint, glyph, app.t(label), tone, Size::Medium, message)
    };
    if !app.numbers().is_empty() {
        let write = phone.is_some_and(|phone| phone.can_sms).then_some(Message::Ask(Request::Sms));
        actions.push(action(Icon::Chat, Key::WriteSms, Tone::Accent, write));
        if phone.is_some_and(|phone| phone.can_dial) {
            actions.push(action(Icon::Call, Key::CallFromPhone, Tone::Neutral, Some(Message::Ask(Request::Dial))));
        }
    }
    if !contact.card.mails.is_empty() {
        actions.push(action(Icon::Mail, Key::WriteMail, Tone::Neutral, Some(Message::Mail)));
    }
    let actions = Row::with_children(actions).spacing(SP2).wrap().vertical_spacing(SP2);

    let fields = app.fields.iter().enumerate().map(|(index, field)| field_row(app, paint, index, field)).collect();
    let note = ui::text(app.t(Key::ReadOnly), TextStyle::CAP).color(paint.fg_2());
    let content = column![
        head,
        container(actions).padding(Padding { top: 20.0, right: 0.0, bottom: 24.0, left: 0.0 }),
        ui::list(paint, fields),
        container(note).padding(Padding { top: SP3, right: 2.0, bottom: 0.0, left: 2.0 }),
    ]
    .width(Fill)
    .max_width(600);
    let room = if app.is_narrow() { [24.0, 20.0] } else { [32.0, 40.0] };
    ui::overlay_scrollable(paint, container(content).center_x(Fill).padding(room))
        .id(CARD)
        .width(Fill)
        .height(Fill)
        .into()
}

fn field_row<'a>(app: &'a ContactsApp, paint: &Paint, index: usize, field: &'a Field) -> Element<'a, Message> {
    let label = ui::text(field.label, LABEL).color(paint.fg_2()).width(128);
    let mut value = ui::text(field.value.as_str(), TextStyle::BODY).wrapping(Wrapping::WordOrGlyph).width(Fill);
    if field.is_number {
        value = value.font(glide_iced::font::TABULAR);
    }
    let mut line = row![container(label).padding(Padding::ZERO.top(4)), container(value).padding([4.0, 0.0])]
        .spacing(SP4)
        .width(Fill);
    if let Some(name) = &field.copy {
        line = line.push(if app.copied == Some(index) {
            let check = container(ui::icon(SdkIcon::Check, 16.0, paint.ok())).center(28);
            ui::tooltip(paint, check, app.t(Key::Copied))
        } else {
            ui::copy_button(paint, name, Message::Copy(index))
        });
    }
    container(line).padding(Padding { top: 9.5, right: 10.0, bottom: 9.5, left: SP4 }).width(Fill).into()
}

/// The middle of the window when there is nothing else to show: a glyph, a title, a sentence and what follows it.
fn empty<'a>(
    paint: &Paint, glyph: impl Glyph, title: Key, hint: Key, app: &ContactsApp, rest: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let well = paint.fill_1();
    let glyph = container(ui::icon(glyph, 30.0, paint.fg_2())).center(64).style(move |_| style::rounded(well, 18.0));
    let title = ui::text(app.t(title), TextStyle::T2).align_x(Alignment::Center);
    let hint = ui::text(app.t(hint), TextStyle::BODY).color(paint.fg_2()).align_x(Alignment::Center);
    let content = column![glyph, container(title).padding(Padding::ZERO.top(4)), container(hint).max_width(420)];
    let content = rest.into_iter().fold(content, Column::push).spacing(SP3).align_x(Alignment::Center);
    container(content).center(Fill).padding(24).into()
}

fn nobody_found<'a>(app: &ContactsApp, paint: &Paint) -> Element<'a, Message> {
    let all = ui::secondary(paint, app.t(Key::ShowAll), Message::Query(String::new()));
    empty(paint, SdkIcon::Search, Key::NobodyFound, Key::NobodyFoundHint, app, vec![all])
}

fn no_phone<'a>(app: &ContactsApp, paint: &Paint) -> Element<'a, Message> {
    let open = ui::primary(paint, app.t(Key::OpenGlidePhone), Message::OpenGlidePhone);
    let open = container(open).padding(Padding::ZERO.top(4)).into();
    empty(paint, SdkIcon::Phone, Key::NoPhoneTitle, Key::NoPhoneHint, app, vec![open])
}

fn not_shared<'a>(app: &ContactsApp, paint: &Paint, phone: &str) -> Element<'a, Message> {
    let soft = paint.acc_soft();
    let steps =
        [Key::NotSharedStep1, Key::NotSharedStep2, Key::NotSharedStep3].into_iter().zip(1..).map(|(step, number)| {
            let number = ui::text(number.to_string(), LETTER).color(paint.acc_soft_fg());
            let number = container(number).center(22).style(move |_| style::rounded(soft, 11.0));
            let said = ui::text(i18n::fill(app.lang, step, "{phone}", phone), TextStyle::BODY).width(Fill);
            row![number, said].spacing(SP3).into()
        });
    let card = *paint;
    let steps = container(Column::with_children(steps).spacing(SP3))
        .padding([SP4, 20.0])
        .width(Fill)
        .style(move |_| ui::card_style(&card));
    let steps = glide_iced::widgets::surface(steps, paint, glide_sdk::theme::Level::El1, R3);
    let steps = container(steps).max_width(440).padding(Padding::ZERO.top(4)).into();
    let wait = ui::text(app.t(Key::NotSharedWait), TextStyle::CALL).color(paint.fg_2());
    let wait = row![ui::icon(Icon::Sync, 15.0, paint.fg_2()), wait].spacing(SP2).align_y(Alignment::Center);
    let wait = container(wait).padding(Padding::ZERO.top(4)).width(Length::Shrink).into();
    empty(paint, Icon::Contacts, Key::NotSharedTitle, Key::NotSharedHint, app, vec![steps, wait])
}
