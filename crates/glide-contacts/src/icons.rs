use iced::widget::svg;
use iced::{Color, Element};

macro_rules! glyph {
    ($body:literal) => {
        concat!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' ",
            "stroke='currentColor' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'><path d='",
            $body,
            "'/></svg>"
        )
        .as_bytes()
    };
}

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Back,
    Call,
    Chat,
    Contacts,
    Mail,
    Sync,
}

impl glide_sdk::widget::Glyph for Icon {
    fn draw<'a, M: 'a>(self, side: f32, tint: Color) -> Element<'a, M> {
        let bytes: &'static [u8] = match self {
            Self::Back => glyph!("M15 5l-7 7 7 7"),
            Self::Call => {
                glyph!("M6 3h3l2 5-2.5 1.5a11 11 0 0 0 6 6L16 13l5 2v3a3 3 0 0 1-3 3A15 15 0 0 1 3 6a3 3 0 0 1 3-3z")
            }
            Self::Chat => glyph!("M4 5h16v11H9l-5 4z"),
            Self::Contacts => glyph!("M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4.5 20a7.5 7.5 0 0 1 15 0"),
            Self::Mail => glyph!("M3 6h18v12H3zM3 7l9 7 9-7"),
            Self::Sync => glyph!("M20 12a8 8 0 0 1-14 5.3M4 12a8 8 0 0 1 14-5.3M18 3v4h-4M6 21v-4h4"),
        };
        glide_sdk::widget::svg_glyph(svg::Handle::from_memory(bytes), side, tint)
    }
}
