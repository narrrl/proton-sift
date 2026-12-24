//! The suite's colours and shapes for Iced. Adapted from Proton Gallery.

use std::sync::LazyLock;

use iced::widget::{button, container, progress_bar, svg, text, text_input};
use iced::{Border, Color, Font, Theme, color};

pub const SEMIBOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..Font::with_name("Inter")
};

pub struct Colors {
    pub sidebar: Color,
    pub card: Color,
    pub line: Color,
    pub muted: Color,
    pub hover: Color,
    pub track: Color,
}

pub fn colors(theme: &Theme) -> Colors {
    if theme.extended_palette().is_dark {
        Colors {
            sidebar: color!(0x17141F),
            card: color!(0x1E1A29),
            line: color!(0x2E283D),
            muted: color!(0xAAA4BD),
            hover: color!(0x2E283D),
            track: color!(0x3A324B),
        }
    } else {
        Colors {
            sidebar: color!(0xF4F1FA),
            card: Color::WHITE,
            line: color!(0xE3DEED),
            muted: color!(0x615970),
            hover: color!(0xE3DEED),
            track: color!(0xE9E4F3),
        }
    }
}

pub fn theme(mode: iced::theme::Mode) -> Theme {
    static LIGHT: LazyLock<Theme> = LazyLock::new(|| {
        Theme::custom(
            "Sift light",
            iced::theme::Palette {
                background: color!(0xFAF9FC),
                text: color!(0x1B1340),
                primary: color!(0x6D4AFF),
                success: color!(0x247A61),
                warning: color!(0x8F5940),
                danger: color!(0xBA3450),
            },
        )
    });
    static DARK: LazyLock<Theme> = LazyLock::new(|| {
        Theme::custom(
            "Sift dark",
            iced::theme::Palette {
                background: color!(0x100E17),
                text: color!(0xF4F2FA),
                primary: color!(0x6D4AFF),
                success: color!(0x6EC9A8),
                warning: color!(0xD69B77),
                danger: color!(0xFF93A8),
            },
        )
    });
    if mode == iced::theme::Mode::Light {
        LIGHT.clone()
    } else {
        DARK.clone()
    }
}

pub fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).muted),
    }
}

pub fn sidebar(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(colors(theme).sidebar.into()),
        ..Default::default()
    }
}

pub fn card(theme: &Theme) -> container::Style {
    let c = colors(theme);
    container::Style {
        background: Some(c.card.into()),
        border: Border {
            color: c.line,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    }
}

pub fn bar(theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: colors(theme).track.into(),
        bar: theme.palette().primary.into(),
        border: Border {
            radius: 4.0.into(),
            ..Default::default()
        },
    }
}

pub fn primary(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = button::primary(theme, status);
    style.text_color = Color::WHITE;
    if status == button::Status::Disabled {
        style.text_color = Color::WHITE.scale_alpha(0.6);
    }
    style.border.radius = 8.0.into();
    style
}

pub fn quiet(theme: &Theme, status: button::Status) -> button::Style {
    let c = colors(theme);
    let active = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: active.then(|| c.hover.into()),
        text_color: if status == button::Status::Disabled {
            c.muted
        } else {
            theme.palette().text
        },
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The page that is open.
pub fn selected(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = quiet(theme, status);
    style.background = Some(theme.palette().primary.scale_alpha(0.22).into());
    style
}

fn tile(theme: &Theme, status: button::Status, color: Color) -> button::Style {
    button::Style {
        background: Some(color.into()),
        text_color: theme.palette().text,
        border: Border {
            color: theme.palette().primary,
            width: if status == button::Status::Hovered {
                2.0
            } else {
                0.0
            },
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

/// On the map. A folder can be entered, so it carries the accent.
pub fn folder_tile(theme: &Theme, status: button::Status) -> button::Style {
    let strength = if theme.extended_palette().is_dark {
        0.5
    } else {
        0.25
    };
    tile(theme, status, theme.palette().primary.scale_alpha(strength))
}

pub fn file_tile(theme: &Theme, status: button::Status) -> button::Style {
    tile(theme, status, colors(theme).track)
}

pub fn chosen_tile(theme: &Theme, status: button::Status) -> button::Style {
    marked(theme, file_tile(theme, status))
}

pub fn chosen_folder_tile(theme: &Theme, status: button::Status) -> button::Style {
    marked(theme, folder_tile(theme, status))
}

/// Unlike the frame of the tile under the pointer.
fn marked(theme: &Theme, mut style: button::Style) -> button::Style {
    style.border.width = 3.0;
    style.border.color = theme.palette().text;
    style
}

/// A button that cannot be undone.
pub fn danger(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = primary(theme, status);
    let strength = if status == button::Status::Hovered {
        1.0
    } else {
        0.88
    };
    style.background = Some(color!(0xBA3450).scale_alpha(strength).into());
    style
}

/// Behind a question.
pub fn scrim(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::BLACK.scale_alpha(0.55).into()),
        ..Default::default()
    }
}

/// What was done, with an undo.
pub fn notice(theme: &Theme) -> container::Style {
    let mut style = card(theme);
    style.background = Some(theme.palette().primary.scale_alpha(0.16).into());
    style
}

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    let focused = matches!(status, text_input::Status::Focused { .. });
    style.border = Border {
        color: if focused {
            theme.palette().primary
        } else {
            colors(theme).line
        },
        width: 1.0,
        radius: 8.0.into(),
    };
    style
}

pub fn logo<'a>(size: f32) -> svg::Svg<'a> {
    svg(svg::Handle::from_memory(
        include_bytes!("../../../images/logo.svg").as_slice(),
    ))
    .width(size)
    .height(size)
}
