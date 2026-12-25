//! Design tokens. Every color, size, radius and text size in the UI comes from
//! here; docs/design.md explains the rules behind them.

use gpui::{App, Global, Hsla, Pixels, Rgba, WindowAppearance, px, rgb};

/// The colors for one appearance. Text, borders, selection and hover are the
/// foreground color at fixed alphas, so a theme is two surfaces, a foreground,
/// an accent and the status colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub appearance: Appearance,
    foreground: Rgba,
    /// The window background.
    pub surface: Hsla,
    /// Opaque layers that float over the list, such as the bottom pills.
    pub surface_raised: Hsla,
    pub accent: Hsla,
    pub red: Hsla,
    pub green: Hsla,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

impl Global for Theme {}

impl Theme {
    pub fn profile_color(name: &str) -> Hsla {
        const COLORS: [u32; 6] = [0xaecaff, 0xa7e6ca, 0xffcf98, 0xccb9fc, 0xffb9cd, 0xf2e294];
        let index = name
            .bytes()
            .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
        rgb(COLORS[index % COLORS.len()]).into()
    }
    /// A swatch is clipboard content, not a theme accent.
    pub fn swatch(value: u32) -> Hsla {
        rgb(value).into()
    }
    pub fn dark() -> Self {
        Self {
            appearance: Appearance::Dark,
            foreground: rgb(0xffffff),
            surface: rgb(0x1e1e21).into(),
            surface_raised: rgb(0x2a2a2e).into(),
            accent: rgb(0x4fa3f8).into(),
            red: rgb(0xff6363).into(),
            green: rgb(0x59d499).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            appearance: Appearance::Light,
            foreground: rgb(0x000000),
            surface: rgb(0xf5f5f7).into(),
            surface_raised: rgb(0xffffff).into(),
            accent: rgb(0x138af2).into(),
            red: rgb(0xb12424).into(),
            green: rgb(0x006b4f).into(),
        }
    }

    /// GPUI reads the XDG settings portal's `color-scheme`. A desktop without
    /// a preference reports light.
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    /// Installs or replaces the app-wide theme. Returns whether it changed.
    pub fn apply(appearance: WindowAppearance, cx: &mut App) -> bool {
        let theme = Self::for_appearance(appearance);
        let changed = cx.try_global::<Self>() != Some(&theme);
        if changed {
            cx.set_global(theme);
        }
        changed
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    fn foreground_alpha(&self, alpha: f32) -> Hsla {
        Rgba {
            a: alpha,
            ..self.foreground
        }
        .into()
    }

    /// Titles, the query and other primary text: foreground at 100%.
    pub fn text(&self) -> Hsla {
        self.foreground_alpha(1.0)
    }

    /// Labels, accessories and secondary text: foreground at 60%.
    pub fn text_secondary(&self) -> Hsla {
        self.foreground_alpha(0.6)
    }

    /// Placeholders and disabled text: foreground at 40%.
    pub fn text_tertiary(&self) -> Hsla {
        self.foreground_alpha(0.4)
    }

    /// Keycap outlines and other strong borders: foreground at 20%.
    pub fn border_strong(&self) -> Hsla {
        self.foreground_alpha(0.2)
    }

    /// The window outline, pill outlines and dividers: foreground at 10%.
    pub fn border(&self) -> Hsla {
        self.foreground_alpha(0.1)
    }

    /// The selected row: foreground at 10%, with no border.
    pub fn selection(&self) -> Hsla {
        self.foreground_alpha(0.1)
    }

    /// A row under the pointer: foreground at 5%.
    pub fn hover(&self) -> Hsla {
        self.foreground_alpha(0.05)
    }

    /// Selected text in the search field: the accent at 30%.
    pub fn text_selection(&self) -> Hsla {
        Hsla {
            a: 0.3,
            ..self.accent
        }
    }
}

/// Fonts bundled into the binary, so text looks the same on every distribution.
pub mod font {
    use std::borrow::Cow;

    pub const FAMILY: &str = "Inter";

    pub fn load(cx: &mut gpui::App) {
        let fonts = vec![
            Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Medium.ttf").as_slice()),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            log::warn!("Could not load the bundled Inter font: {error}");
        }
    }
}

/// Text sizes. Body text is 14 px; the scale is 11, 12, 13, 14, 17 and 20.
pub mod text {
    use super::*;
    /// The query in the search field.
    pub const SEARCH: Pixels = px(20.);
    /// The empty-state title.
    pub const TITLE: Pixels = px(17.);
    /// Row titles, accessories and descriptions.
    pub const BODY: Pixels = px(14.);
    /// Pill buttons and toasts.
    pub const SMALL: Pixels = px(13.);
    /// Section labels.
    pub const CAPTION: Pixels = px(12.);
    /// Keycap glyphs.
    pub const KEYCAP: Pixels = px(11.);
}

/// Spacing steps. Use these for padding, margins and gaps.
pub mod space {
    use super::*;
    pub const XXS: Pixels = px(2.);
    pub const XS: Pixels = px(4.);
    pub const S: Pixels = px(6.);
    pub const M: Pixels = px(8.);
    pub const L: Pixels = px(12.);
    pub const XL: Pixels = px(16.);
}

/// Corner radii. Nested shapes use a smaller radius than their container.
pub mod radius {
    use super::*;
    pub const WINDOW: Pixels = px(20.);
    pub const ROW: Pixels = px(12.);
    pub const ICON_FALLBACK: Pixels = px(8.);
    pub const KEYCAP: Pixels = px(6.);
}

/// Component sizes.
pub mod size {
    use super::*;
    pub const WINDOW_WIDTH: Pixels = px(780.);
    pub const WINDOW_HEIGHT: Pixels = px(510.);
    /// Where the window's top edge sits within the free space above and below
    /// it, as in Raycast: the window opens in the upper third of the screen.
    pub const WINDOW_TOP_FRACTION: f32 = 0.27;
    pub const CLIP_LIST: f32 = 0.41;
    pub const SWATCH: Pixels = px(96.);
    pub const HEADER_HEIGHT: Pixels = px(68.);
    pub const SEARCH_FIELD_HEIGHT: Pixels = px(36.);
    pub const SEARCH_LINE_HEIGHT: Pixels = px(28.);
    pub const SECTION_HEIGHT: Pixels = px(22.);
    pub const CARET_WIDTH: Pixels = px(2.);
    pub const UNDERLINE: Pixels = px(1.);
    pub const ROW_HEIGHT: Pixels = px(44.);
    pub const RESULT_TITLE_LINE: Pixels = px(20.);
    pub const RESULT_DETAIL_LINE: Pixels = px(16.);
    pub const ICON: Pixels = px(28.);
    pub const UPDATE_WIDTH: Pixels = px(320.);
    pub const PILL_HEIGHT: Pixels = px(40.);
    pub const BUTTON_HEIGHT: Pixels = px(32.);
    pub const KEYCAP: Pixels = px(20.);
    pub const STATUS_DOT: Pixels = px(8.);
    pub const TOAST_MAX_WIDTH: Pixels = px(460.);
    pub const BORDER: Pixels = px(1.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearances_map_to_palettes() {
        assert_eq!(Theme::for_appearance(WindowAppearance::Dark), Theme::dark());
        assert_eq!(
            Theme::for_appearance(WindowAppearance::VibrantLight),
            Theme::light()
        );
    }

    #[test]
    fn derived_colors_are_the_foreground_at_fixed_alphas() {
        for theme in [Theme::dark(), Theme::light()] {
            let alphas = [
                theme.text().a,
                theme.text_secondary().a,
                theme.text_tertiary().a,
                theme.border_strong().a,
                theme.selection().a,
                theme.hover().a,
            ];
            assert_eq!(alphas, [1.0, 0.6, 0.4, 0.2, 0.1, 0.05]);
            let hues: Vec<_> = [theme.text(), theme.hover()]
                .iter()
                .map(|color| (color.h, color.s, color.l))
                .collect();
            assert_eq!(hues[0], hues[1]);
        }
    }

    /// UI code takes every color, size and font from this module. A literal
    /// here means a new token belongs in this file and in docs/design.md.
    #[test]
    fn ui_code_uses_tokens() {
        let sources = [
            ("clipboard_ui.rs", include_str!("clipboard_ui.rs")),
            ("main.rs", include_str!("main.rs")),
            ("input.rs", include_str!("input.rs")),
            ("ui.rs", include_str!("ui.rs")),
            ("update_ui.rs", include_str!("update_ui.rs")),
            ("search_ui.rs", include_str!("search_ui.rs")),
        ];
        for (file, source) in sources {
            for (number, line) in source.lines().enumerate() {
                for banned in ["rgb(", "rgba(", "hsla(", ".font_family(\""] {
                    assert!(
                        !line.contains(banned),
                        "{file}:{}: `{banned}` bypasses src/theme.rs",
                        number + 1
                    );
                }
                let literal_px = line
                    .match_indices("px(")
                    .any(|(at, _)| line[at + 3..].starts_with(|c: char| c.is_ascii_digit()));
                assert!(
                    !literal_px,
                    "{file}:{}: a literal px() size bypasses src/theme.rs",
                    number + 1
                );
            }
        }
    }
}
