//! Shared components drawn from the design tokens in `theme.rs`.

use crate::theme::{Theme, radius, size, space, text};
use gpui::{Div, ParentElement, SharedString, Styled, div};

/// One key of a shortcut, such as `↵` or `Ctrl`: an outlined 18 px cap.
pub fn keycap(label: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .min_w(size::KEYCAP)
        .h(size::KEYCAP)
        .px(space::XS)
        .rounded(radius::KEYCAP)
        .border(size::BORDER)
        .border_color(theme.border_strong())
        .flex()
        .items_center()
        .justify_center()
        .text_size(text::KEYCAP)
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.text_secondary())
        .child(label.into())
}

/// A shortcut as separate keycaps, 2 px apart.
pub fn shortcut(keys: &[&'static str], theme: &Theme) -> Div {
    div()
        .flex()
        .gap(space::XXS)
        .children(keys.iter().map(|key| keycap(*key, theme)))
}

/// A floating, fully rounded container for buttons and toasts.
pub fn pill(theme: &Theme) -> Div {
    div()
        .h(size::PILL_HEIGHT)
        .p(space::XS)
        .rounded_full()
        .border(size::BORDER)
        .border_color(theme.border())
        .bg(theme.surface_raised)
        .flex()
        .items_center()
        .gap(space::XXS)
}

/// A labelled action inside a pill, followed by its shortcut.
pub fn action_button(label: &'static str, keys: &[&'static str], theme: &Theme) -> Div {
    div()
        .h(size::BUTTON_HEIGHT)
        .pl(space::M)
        .pr(space::S)
        .rounded_full()
        .flex()
        .items_center()
        .gap(space::M)
        .text_size(text::SMALL)
        .text_color(theme.text())
        .child(label)
        .child(shortcut(keys, theme))
}
