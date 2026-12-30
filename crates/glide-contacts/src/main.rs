mod app;
mod book;
mod i18n;
mod icons;
mod phones;
mod vcard;
mod watch;

use glide_sdk::{Chrome, Settings};

pub const APP_ID: &str = "glide-contacts";
const BUS_NAME: &str = "org.glide.Contacts";

fn main() -> iced::Result {
    let settings = Settings::new(APP_ID)
        .size(1040.0, 728.0)
        .min_size(360.0, 480.0)
        .fonts(glide_sdk::theme::MONO_FONTS)
        .single_instance(BUS_NAME)
        .chrome(Chrome::Own);
    glide_sdk::run::<app::ContactsApp>(settings)
}
