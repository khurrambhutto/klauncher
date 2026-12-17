//! Shared components drawn from the design tokens in `theme.rs`.

use crate::theme::{Theme, radius, size, space, text};
use gpui::{Div, IntoElement, ParentElement, SharedString, Styled, div, prelude::FluentBuilder};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastStyle {
    /// Neutral information, such as a step the user still has to take.
    Info,
    Success,
    Failure,
}

/// A short message shown in the bottom-left pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub style: ToastStyle,
    pub text: String,
}

impl Toast {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            style: ToastStyle::Info,
            text: text.into(),
        }
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self {
            style: ToastStyle::Success,
            text: text.into(),
        }
    }

    pub fn failure(text: impl Into<String>) -> Self {
        Self {
            style: ToastStyle::Failure,
            text: text.into(),
        }
    }

    pub fn render(&self, theme: &Theme) -> impl IntoElement {
        let dot = match self.style {
            ToastStyle::Info => None,
            ToastStyle::Success => Some(theme.green),
            ToastStyle::Failure => Some(theme.red),
        };
        pill(theme).max_w(size::TOAST_MAX_WIDTH).child(
            div()
                .h(size::BUTTON_HEIGHT)
                .min_w_0()
                .px(space::M)
                .flex()
                .items_center()
                .gap(space::M)
                .text_size(text::SMALL)
                .text_color(theme.text())
                .when_some(dot, |toast, color| {
                    toast.child(
                        div()
                            .flex_shrink_0()
                            .size(size::STATUS_DOT)
                            .rounded_full()
                            .bg(color),
                    )
                })
                .child(div().min_w_0().truncate().child(self.text.clone())),
        )
    }
}
