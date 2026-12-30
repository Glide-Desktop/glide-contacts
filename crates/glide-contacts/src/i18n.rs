use glide_config::LocalTime;
use glide_sdk::Lang;

glide_sdk::catalogue! {
    Title => "Contacts", "Контакти";
    From => "From {phone}", "З телефона {phone}";
    FromSeveral => "From {phones}", "З телефонів {phones}";
    And => "and", "і";
    SavedAt => "{source}, saved {when}", "{source}, збережено {when}";
    Today => "at {time}", "о {time}";
    OtherDay => "on {day} at {time}", "{day} о {time}";

    SearchHint => "Name, number or e-mail", "Ім’я, номер або пошта";
    ClearSearch => "Clear the search", "Стерти запит";
    PickPhone => "Which phone to show", "З якого телефона показувати";
    AllPhones => "All phones", "Усі телефони";
    ContactOne => "contact", "контакт";
    ContactFew => "contacts", "контакти";
    ContactMany => "contacts", "контактів";
    UpdatedAt => "{count}, updated {when}", "{count}, оновлено {when}";
    Found => "Found: {count}", "Знайдено: {count}";
    NobodyFor => "Nobody matches “{query}”.", "За запитом «{query}» нікого немає.";
    NobodyFound => "Nobody found", "Нікого не знайдено";
    NobodyFoundHint =>
        "Check the spelling, or search by part of a number.",
        "Перевірте написання або шукайте за частиною номера.";
    ShowAll => "Show all contacts", "Показати всі контакти";

    WriteSms => "Write a text message", "Написати SMS";
    CallFromPhone => "Call from the phone", "Подзвонити з телефона";
    WriteMail => "Write an e-mail", "Написати листа";
    Mobile => "Mobile", "Мобільний";
    Work => "Work", "Робочий";
    Phone => "Phone", "Телефон";
    Mail => "E-mail", "Пошта";
    Address => "Address", "Адреса";
    Birthday => "Birthday", "День народження";
    Note => "Note", "Нотатка";
    Source => "Source", "Звідки";
    SourcePhone => "Phone {phone}", "Телефон {phone}";
    CopyValue => "Copy: {value}", "Скопіювати: {value}";
    Copied => "Copied", "Скопійовано";
    ReadOnly =>
        "Contacts are changed on the phone itself, here you only look at them.",
        "Змінити контакт можна на самому телефоні, тут лише перегляд.";
    Back => "Back to the list", "До списку";

    OfflineSaved =>
        "{phone} is not connected. The contacts were saved {when}, text messages can be sent once it connects.",
        "{phone} не на зв’язку. Контакти збережено {when}, SMS можна буде надіслати після підключення.";
    Offline =>
        "{phone} is not connected. Text messages can be sent once it connects.",
        "{phone} не на зв’язку. SMS можна буде надіслати після підключення.";

    NotSharedTitle => "The phone does not share its contacts yet", "Телефон ще не передає контакти";
    NotSharedHint => "Allow it once on the phone.", "Дозвольте це один раз на телефоні.";
    NotSharedStep1 =>
        "Open Glide Phone on {phone} and go to its settings.",
        "Відкрийте Glide Phone на {phone} і зайдіть у налаштування.";
    NotSharedStep2 =>
        "Choose “Privacy” and turn on “Share contacts”.",
        "Виберіть «Приватність», увімкніть «Передавати контакти».";
    NotSharedStep3 =>
        "Tap “Allow” and give access to the contacts if Android asks for it.",
        "Натисніть «Дозволити» і дайте доступ до контактів, якщо Android про нього спитає.";
    NotSharedWait => "The contacts will appear here on their own.", "Контакти з’являться тут самі.";

    NoPhoneTitle => "Pair a phone", "Сполучіть телефон";
    NoPhoneHint =>
        "Contacts come from the phone. Pair it in Glide Phone, and they will appear here.",
        "Контакти беруться з телефона. Сполучіть його в програмі Glide Phone, і вони з’являться тут.";
    OpenGlidePhone => "Open Glide Phone", "Відкрити Glide Phone";

    PhoneRefused =>
        "The phone did not take the request. Check that it is connected.",
        "Телефон не прийняв запит. Перевірте, чи він на зв’язку.";
    NotOpened => "Could not open: {error}", "Не вдалося відкрити: {error}";

    Edit => "Edit", "Редагування";
    View => "View", "Вигляд";
    Find => "Find", "Знайти";
    CopyNumber => "Copy the number", "Скопіювати номер";
    PreviousContact => "Previous contact", "Попередній контакт";
    NextContact => "Next contact", "Наступний контакт";
    Quit => "Quit", "Вийти";
    Maximize => "Maximize", "Розгорнути";
    Close => "Close", "Закрити";
}

#[must_use]
pub fn fill(lang: Lang, key: Key, slot: &str, value: &str) -> String {
    key.text(lang).replace(slot, value)
}

#[must_use]
pub fn contacts(lang: Lang, count: usize) -> String {
    let forms = [Key::ContactOne, Key::ContactFew, Key::ContactMany].map(|key| key.text(lang));
    glide_sdk::i18n::count(count as u64, lang, forms)
}

#[must_use]
pub fn day(lang: Lang, year: Option<i32>, month: u8, day: u8) -> String {
    let month = lang.month_of_date(usize::from(month.saturating_sub(1)));
    year.map_or_else(|| format!("{day} {month}"), |year| format!("{day} {month} {year}"))
}

#[must_use]
pub fn moment(lang: Lang, at: LocalTime, today: LocalTime) -> String {
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        return fill(lang, Key::Today, "{time}", &time);
    }
    let year = (at.year != today.year).then_some(at.year);
    fill(lang, Key::OtherDay, "{day}", &day(lang, year, at.month, at.day)).replace("{time}", &time)
}

#[must_use]
pub fn listed(lang: Lang, names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => (*name).to_string(),
        [first @ .., last] => format!("{} {} {last}", first.join(", "), Key::And.text(lang)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_take_the_right_plural() {
        let uk = |count| contacts(Lang::Uk, count);
        assert_eq!([1, 21].map(uk), ["1 контакт", "21 контакт"]);
        assert_eq!([2, 24].map(uk), ["2 контакти", "24 контакти"]);
        assert_eq!([0, 11, 12, 114].map(uk), ["0 контактів", "11 контактів", "12 контактів", "114 контактів"]);
        assert_eq!(contacts(Lang::En, 1), "1 contact");
        assert_eq!(contacts(Lang::En, 11), "11 contacts");
    }

    #[test]
    fn a_moment_names_its_day_only_when_it_is_not_today() {
        let time = |year, month, day| LocalTime { year, month, day, hour: 9, minute: 5 };
        let today = time(2026, 12, 30);
        assert_eq!(moment(Lang::Uk, today, today), "о 09:05");
        assert_eq!(moment(Lang::Uk, time(2026, 3, 14), today), "14 березня о 09:05");
        assert_eq!(moment(Lang::Uk, time(2025, 3, 14), today), "14 березня 2025 о 09:05");
        assert_eq!(moment(Lang::En, today, today), "at 09:05");
    }

    #[test]
    fn phones_are_listed_in_words() {
        assert_eq!(listed(Lang::Uk, &["Pixel 6"]), "Pixel 6");
        assert_eq!(listed(Lang::Uk, &["Pixel 6", "Galaxy Tab"]), "Pixel 6 і Galaxy Tab");
        assert_eq!(listed(Lang::En, &["A", "B", "C"]), "A, B and C");
    }
}
