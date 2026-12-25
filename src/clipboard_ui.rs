//! Clipboard mode shares the focused input but never the app query or ranking.
use crate::clipboard::extension::{Request, Stage};
use crate::{
    Launcher,
    clipboard::{self, Command, Entry, Kind, State},
    search_ui::{Choice, Menu, SearchAction},
    theme::{Theme, font, radius, size, space, text},
    ui,
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, KeyBinding, Role, ScrollStrategy,
    UniformListScrollHandle, Window, div, img, prelude::*, relative, uniform_list,
};
use std::sync::{Arc, mpsc::SyncSender};

#[derive(Clone, Copy, Debug, PartialEq, gpui::Action)]
#[action(namespace = clipboard, no_json)]
pub enum Action {
    Up,
    Down,
    Enter,
    Back,
    Exit,
    Actions,
    Filter,
    Type(Option<Kind>),
    Enable,
    Extension(Request),
    Pause,
    TimedPause(u64),
    Save,
    Copy,
    Pin,
    Delete,
    Rename,
    Edit,
    Clear,
    Confirm(Option<u64>),
    Cancel,
    Recognize,
    CopyRecognized,
    Mark,
    Join,
    CopyRgb,
    CopyHex,
}
impl Action {
    pub fn keys(self) -> &'static [&'static str] {
        use Action::*;
        match self {
            Mark => &["Ctrl", "Space"],
            Copy => &["Ctrl", "↵"],
            Pin => &["Ctrl", "."],
            Delete => &["Ctrl", "Del"],
            Rename => &["Ctrl", "E"],
            Clear => &["Ctrl", "Shift", "Del"],
            Save => &["Ctrl", "Shift", "V"],
            Filter => &["Ctrl", "P"],
            Cancel => &["Esc"],
            _ => &[],
        }
    }
}
pub fn bind_keys(cx: &mut App) {
    use Action::*;
    cx.bind_keys(
        [
            ("up", Up),
            ("down", Down),
            ("escape", Back),
            ("enter", Enter),
            ("ctrl-k", Actions),
            ("ctrl-space", Mark),
            ("ctrl-p", Filter),
            ("ctrl-.", Pin),
            ("ctrl-delete", Delete),
            ("ctrl-shift-delete", Clear),
            ("ctrl-enter", Copy),
            ("ctrl-e", Rename),
            ("ctrl-shift-v", Save),
        ]
        .map(|(key, a)| KeyBinding::new(key, a, Some("Clipboard"))),
    );
}

pub struct History {
    pub send: SyncSender<Command>,
    pub open: bool,
    pub state: State,
    marked: Vec<u64>,
    recognizing: bool,
    query: String,
    filter: Option<Kind>,
    rows: Vec<Arc<Entry>>,
    selected: usize,
    scroll: UniformListScrollHandle,
    editing: Option<(u64, bool)>,
    message: Option<&'static str>,
}
impl History {
    pub fn new(send: SyncSender<Command>) -> Self {
        Self {
            send,
            open: false,
            state: State::default(),
            marked: Vec::new(),
            recognizing: false,
            query: String::new(),
            filter: None,
            rows: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            editing: None,
            message: None,
        }
    }
    pub fn reset(&mut self) {
        self.open = false;
        self.marked.clear();
        self.rows.clear();
        self.query.clear();
        self.filter = None;
        self.selected = 0;
        self.editing = None;
        self.message = None;
    }
    fn current(&self) -> Option<&Arc<Entry>> {
        self.rows.get(self.selected)
    }
    fn command(&mut self, c: Command) -> bool {
        if self.send.try_send(c).is_err() {
            self.message = Some("Clipboard busy · try again");
            false
        } else {
            true
        }
    }
    fn refresh(&mut self, keep: Option<u64>) {
        self.marked
            .retain(|id| self.state.items.iter().any(|e| e.id == *id));
        let query = self.query.to_lowercase();
        let mut terms = query.split_whitespace().collect::<Vec<_>>();
        terms.sort_unstable();
        terms.dedup();
        self.rows = self
            .state
            .items
            .iter()
            .filter(|e| {
                (self.filter.is_none_or(|k| k == e.kind))
                    && terms.iter().all(|term| e.index.contains(term))
            })
            .cloned()
            .collect();
        self.selected = keep
            .and_then(|id| self.rows.iter().position(|e| e.id == id))
            .unwrap_or(0);
        self.scroll
            .scroll_to_item(self.visual_row(), ScrollStrategy::Top);
    }
    fn recent_header(&self) -> Option<usize> {
        let n = self.rows.partition_point(|e| e.pinned);
        (n > 0 && n < self.rows.len()).then_some(n)
    }
    fn visual_row(&self) -> usize {
        self.selected + usize::from(self.recent_header().is_some_and(|n| self.selected >= n))
    }
    fn menu(&self) -> Menu {
        use Action::*;
        let mut items = Vec::new();
        if let Some(e) = self.current() {
            items.extend([
                choice("Copy to Clipboard", Copy),
                choice(if e.pinned { "Unpin Entry" } else { "Pin Entry" }, Pin),
                choice("Rename Entry", Rename),
            ]);
            if e.kind.plain() && !e.text().contains(['\n', '\r']) && e.data.len() <= 4096 {
                items.push(choice("Edit and Copy", Edit));
            }
            if e.kind == Kind::Image {
                if e.recognized.is_empty() {
                    items.push(choice("Recognize Text with Tesseract", Recognize));
                } else {
                    items.push(choice("Copy Recognized Text", CopyRecognized));
                }
            }
            if e.kind.plain() {
                items.push(choice(
                    if self.marked.contains(&e.id) {
                        "Unmark Text"
                    } else {
                        "Mark Text to Combine"
                    },
                    Mark,
                ));
            }
            if !self.marked.is_empty() {
                items.push(choice("Copy Marked Text Together", Join));
            }
            if e.kind == Kind::Color {
                items.extend([choice("Copy RGB", CopyRgb), choice("Copy HEX", CopyHex)]);
            }
            items.push(choice("Delete Entry", Delete));
        }
        if let Some(stage) = self.state.extension.filter(|s| *s != Stage::Active) {
            items.push(choice(stage.instructions().2, Extension(stage.request())));
        }
        items.push(choice("Filter by Type", Filter));
        if !self.state.paused {
            items.push(choice("Save Current Clipboard Text", Save));
        }
        items.push(choice(
            if self.state.paused {
                "Resume Recording"
            } else {
                "Pause Recording…"
            },
            Pause,
        ));
        if !self.state.items.is_empty() {
            items.push(choice("Clear Clipboard History…", Clear));
        }
        items.push(choice("Back to Applications", Exit));
        Menu::new("Clipboard actions", items)
    }
}
fn choice(label: &str, a: Action) -> Choice {
    Choice::new(label, SearchAction::Clip(a))
}

const PROMPT: &str = "Search clipboard history…";
impl Launcher {
    pub fn open_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clip.open {
            return;
        }
        self.editing_alias = None;
        self.updates.open = false;
        self.menu = None;
        self.clip.open = true;
        if self.clip.state.extension.is_some() {
            self.clip.command(Command::Extension(Request::Check));
        }
        self.clip.refresh(None);
        self.clip_input("", PROMPT, window, cx);
        cx.notify();
    }
    fn clip_input(
        &mut self,
        value: &str,
        prompt: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |input, cx| {
            input.set_alias_mode(false);
            input.clipboard_prompt = Some(prompt);
            input.set_text(value, w, cx);
        });
    }
    pub fn clip_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.clip.editing.is_none() && query != self.clip.query {
            self.clip.query = query;
            self.menu = None;
            self.clip.message = None;
            self.clip.refresh(None);
            cx.notify();
        }
    }
    pub fn clip_update(&mut self, state: State, cx: &mut Context<Self>) {
        let keep = self.clip.current().map(|e| e.id);
        self.clip.state = state;
        if self.clip.open {
            self.clip.refresh(keep);
            if keep != self.clip.current().map(|e| e.id) {
                self.menu = None;
            }
            cx.notify();
        } else {
            self.clip.rows.clear();
        }
    }
    pub fn clip_action(&mut self, a: &Action, w: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        if !self.clip.open {
            return;
        }
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        self.clip.message = None;
        if let Some((id, edit)) = self.clip.editing {
            if !matches!(a, Enter | Back | Exit) {
                return;
            }
            self.clip.editing = None;
            if *a == Enter {
                let value = self.input.read(cx).text().to_owned();
                if edit {
                    cx.write_to_clipboard(ClipboardItem::new_string(value));
                    self.close(w, cx);
                    return;
                } else {
                    self.clip.command(Command::Rename(id, value));
                }
            }
            self.clip_input(&self.clip.query.clone(), PROMPT, w, cx);
            cx.notify();
            return;
        }
        if !self.clip.state.enabled && !matches!(a, Back | Exit | Enable | Enter) {
            return;
        }
        let current = self.clip.current().cloned();
        let a = match *a {
            Enter if !self.clip.state.enabled => Enable,
            Enter if self.menu.is_some() => match self.menu.as_ref().and_then(Menu::current) {
                Some(SearchAction::Clip(a)) => a,
                _ => return,
            },
            Enter
                if current.is_none()
                    && !self.clip.state.paused
                    && self.clip.state.items.is_empty() =>
            {
                Save
            }
            Enter if !self.clip.marked.is_empty() => Join,
            Enter => Copy,
            Back | Actions if self.menu.is_some() => Cancel,
            Back if self.clip.query.is_empty() && self.clip.filter.is_none() => Exit,
            other => other,
        };
        if !matches!(a, Up | Down) {
            self.menu = None;
        }
        match a {
            Up | Down => {
                if let Some(menu) = &mut self.menu {
                    menu.navigate(a == Down);
                } else {
                    let h = &mut self.clip;
                    h.selected = if a == Down {
                        (h.selected + 1).min(h.rows.len().saturating_sub(1))
                    } else {
                        h.selected.saturating_sub(1)
                    };
                    h.scroll.scroll_to_item(
                        h.visual_row(),
                        if a == Down {
                            ScrollStrategy::Bottom
                        } else {
                            ScrollStrategy::Top
                        },
                    );
                }
            }
            Back => {
                self.clip.filter = None;
                self.clip_input("", PROMPT, w, cx);
                self.clip.query.clear();
                self.clip.refresh(None);
            }
            Exit => self.set_query(self.query.clone(), w, cx),
            Actions => self.menu = Some(self.clip.menu()),
            Filter => {
                self.menu = Some(Menu::new(
                    "Filter clipboard history",
                    std::iter::once(choice("All Types", Type(None)))
                        .chain(
                            Kind::ALL
                                .into_iter()
                                .map(|k| choice(k.label(), Type(Some(k)))),
                        )
                        .collect(),
                ))
            }
            Type(i) => {
                self.clip.filter = i;
                self.clip.refresh(None);
            }
            Enable => {
                self.clip.command(Command::Enable);
            }
            Extension(request) => {
                self.clip.command(Command::Extension(request));
            }
            Pause if !self.clip.state.paused => {
                self.menu = Some(Menu::new(
                    "Pause clipboard recording",
                    vec![
                        choice("5 Minutes", TimedPause(300)),
                        choice("15 Minutes", TimedPause(900)),
                        choice("1 Hour", TimedPause(3600)),
                        choice("Until I Resume", TimedPause(u64::MAX)),
                    ],
                ));
            }
            Pause => {
                self.clip.command(Command::Pause(false));
            }
            TimedPause(seconds) => {
                self.clip.command(Command::PauseFor(seconds));
            }
            Save if !self.clip.state.paused => {
                if let Some(value) = cx.read_from_clipboard().and_then(|v| v.text())
                    && !value.trim().is_empty()
                    && value.len() <= clipboard::TEXT_LIMIT
                {
                    self.clip.command(Command::Capture(
                        "text/plain".into(),
                        value.into_bytes(),
                        None,
                    ));
                } else {
                    self.clip.message = Some("No clipboard text under 1 MiB");
                }
            }
            Clear => {
                self.menu = Some(Menu::new(
                    "Delete clipboard entries, including pins?",
                    vec![
                        choice("Cancel", Cancel),
                        choice("Delete Last 5 Minutes", Confirm(Some(300))),
                        choice("Delete Last Hour", Confirm(Some(3600))),
                        choice("Delete All Entries", Confirm(None)),
                    ],
                ))
            }
            Confirm(seconds) => {
                self.clip.command(Command::Clear(seconds));
            }
            Mark => {
                if let Some(e) = current
                    && e.kind.plain()
                {
                    if self.clip.marked.contains(&e.id) {
                        self.clip.marked.retain(|id| *id != e.id);
                    } else {
                        self.clip.marked.push(e.id);
                    }
                }
            }
            Join => {
                let mut value = String::new();
                for id in &self.clip.marked {
                    if let Some(e) = self.clip.state.items.iter().find(|e| e.id == *id) {
                        if !value.is_empty() {
                            value.push('\n');
                        }
                        value.push_str(e.text());
                        if value.len() > clipboard::TEXT_LIMIT {
                            self.clip.message = Some("Combined text exceeds 1 MiB");
                            cx.notify();
                            return;
                        }
                    }
                }
                if !value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(value));
                    self.close(w, cx);
                }
            }
            Recognize => {
                if let Some(e) = current
                    && e.kind == Kind::Image
                    && !self.clip.recognizing
                {
                    self.clip.recognizing = true;
                    let id = e.id;
                    let task = cx.background_executor().spawn(async move { e.recognize() });
                    cx.spawn(async move |view, cx| {
                        let result = task.await;
                        let _ = view.update(cx, |this, cx| {
                            this.clip.recognizing = false;
                            match result {
                                Ok(text) => {
                                    this.clip.command(Command::Recognized(id, text));
                                }
                                Err(_) => {
                                    this.clip.message =
                                        Some("No text found · check Tesseract installation")
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            CopyRecognized => {
                if let Some(e) = current
                    && !e.recognized.is_empty()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(e.recognized.clone()));
                    self.close(w, cx);
                }
            }
            Pin | Delete | Rename | Edit | Copy | CopyHex | CopyRgb => {
                let Some(e) = current else { return };
                match a {
                    Pin => {
                        self.clip.command(Command::Pin(e.id));
                    }
                    Delete => {
                        self.clip.command(Command::Delete(e.id));
                    }
                    Rename | Edit => {
                        self.clip.editing = Some((e.id, a == Edit));
                        if a == Edit {
                            self.clip_input(e.text(), "Edit and copy…", w, cx)
                        } else {
                            self.clip_input(&e.name, "Name this entry…", w, cx)
                        }
                    }
                    Copy if !e.kind.plain() => {
                        self.clip.command(Command::Restoring(e.id));
                        let handle = w.window_handle().downcast::<Launcher>().unwrap();
                        let task = cx.background_executor().spawn(async move { e.publish() });
                        cx.spawn(async move |_, cx| {
                            let ok = task.await.is_ok();
                            let _ = handle.update(cx, |view, w, cx| {
                                if !view.clip.open {
                                    return;
                                }
                                if ok {
                                    view.close(w, cx)
                                } else {
                                    view.clip.message =
                                        Some("Copy failed · check wl-copy or xclip");
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    _ => {
                        let value = if let Some(c) = e.swatch()
                            && a != Copy
                        {
                            if a == CopyHex {
                                format!("#{c:06X}")
                            } else {
                                e.rgb_text().unwrap()
                            }
                        } else {
                            e.text().to_owned()
                        };
                        self.clip.command(Command::Restoring(e.id));
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        self.close(w, cx);
                    }
                }
            }
            Cancel | Save | Enter => {}
        }
        cx.notify();
    }
    fn clip_button(
        &self,
        label: &'static str,
        keys: &[&'static str],
        action: Action,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        ui::action_button(label, keys, t)
            .id(label)
            .role(Role::Button)
            .aria_label(label)
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                let _ = weak.update(cx, |this, cx| this.clip_action(&action, w, cx));
            })
            .cursor_pointer()
            .hover(|s| s.bg(t.hover()))
            .on_click(cx.listener(move |this, _, w, cx| this.clip_action(&action, w, cx)))
    }
    fn clip_row(&self, i: usize, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.clip.rows.get(i) else {
            return div().h(size::ROW_HEIGHT).into_any_element();
        };
        let id = e.id;
        let label = e.label();
        let selected = self.clip.selected == i;
        let icon = div()
            .size(size::ICON)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.text_secondary());
        let icon = if let Some(image) = &e.preview {
            icon.child(
                img(image.clone())
                    .size(size::ICON)
                    .object_fit(gpui::ObjectFit::Contain),
            )
        } else if let Some(c) = e.swatch() {
            icon.child(swatch(c, size::KEYCAP, t))
        } else {
            icon.child(match e.kind {
                Kind::Email => "@",
                Kind::Link => "↗",
                Kind::Files => "▤",
                _ => "Aa",
            })
        };
        div()
            .id(("clip", id))
            .w_full()
            .role(Role::ListBoxOption)
            .aria_label(label.clone())
            .on_a11y_action(gpui::AccessibleAction::Click, {
                let weak = cx.weak_entity();
                move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(i) = this.clip.rows.iter().position(|e| e.id == id) {
                            this.clip.selected = i;
                            cx.notify();
                        }
                    });
                }
            })
            .aria_selected(selected)
            .h(size::ROW_HEIGHT)
            .px(space::M)
            .rounded(radius::ROW)
            .flex()
            .items_center()
            .gap(space::M)
            .when(selected, |r| r.bg(t.selection()))
            .when(!selected, |r| r.hover(|s| s.bg(t.hover())))
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when_some(self.clip.marked.iter().position(|x| *x == id), |row, n| {
                row.child(ui::keycap((n + 1).to_string(), &t))
            })
            .when(e.pinned, |r| {
                r.child(div().text_color(t.text_secondary()).child("★"))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, w, cx| {
                if this.menu.is_none()
                    && let Some(i) = this.clip.rows.iter().position(|e| e.id == id)
                {
                    this.clip.selected = i;
                    if event.click_count() == 2 {
                        this.clip_action(&Action::Copy, w, cx)
                    }
                    cx.notify();
                }
            }))
            .into_any_element()
    }
    fn clip_list(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let h = &self.clip;
        let header = h.recent_header();
        let list = uniform_list(
            "clips",
            h.rows.len() + usize::from(header.is_some()),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| match header {
                        Some(n) if i == n => div()
                            .h(size::ROW_HEIGHT)
                            .px(space::M)
                            .flex()
                            .items_center()
                            .text_size(text::CAPTION)
                            .text_color(t.text_secondary())
                            .child("Recent")
                            .into_any_element(),
                        Some(n) if i > n => this.clip_row(i - 1, t, cx),
                        _ => this.clip_row(i, t, cx),
                    })
                    .collect()
            }),
        )
        .track_scroll(&h.scroll)
        .px(space::M)
        .flex_1();
        let label = if h.rows.iter().any(|e| e.pinned) {
            "Pinned"
        } else {
            "Recent"
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                div()
                    .w(relative(size::CLIP_LIST))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(size::SECTION_HEIGHT)
                            .px(space::XL)
                            .text_size(text::CAPTION)
                            .text_color(t.text_secondary())
                            .child(label),
                    )
                    .child(list),
            )
            .child(preview(h.current().unwrap(), t))
    }
    pub fn render_clipboard(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use Action::*;
        let t = *Theme::global(cx);
        let h = &self.clip;
        let s = &h.state;
        let editing = h.editing.is_some();
        let body =
            if let Some(menu) = &self.menu {
                menu.render(t, cx)
            } else if !s.enabled {
                empty(
                "Remember what you copy",
                "Clips may include passwords. History stays local for 7 days, or longer if pinned.",
                t,
            )
            .child(div().text_color(t.text_secondary()).child(
                "Uses encrypted storage when your keyring is available. Otherwise, memory only.",
            ))
            .child(
                div()
                    .mt(space::L)
                    .rounded_full()
                    .bg(t.selection())
                    .child(self.clip_button("Enable Clipboard History", &["↵"], Enable, &t, cx)),
            )
            } else if h.rows.is_empty() {
                if !s.items.is_empty() {
                    empty(
                        "No matching clips",
                        "Try another search or change the type filter.",
                        t,
                    )
                } else if s.paused {
                    empty(
                        "Recording paused",
                        "Resume recording from Actions to save new clips.",
                        t,
                    )
                } else if let Some(stage) = s.extension.filter(|s| *s != Stage::Active) {
                    let (title, detail, label) = stage.instructions();
                    empty(title, detail, t)
                        .child(
                            div()
                                .text_color(t.text_secondary())
                                .child("Press Ctrl Shift V to save clipboard text manually."),
                        )
                        .child(div().mt(space::M).rounded_full().bg(t.selection()).child(
                            self.clip_button(label, &[], Extension(stage.request()), &t, cx),
                        ))
                } else if s.backend.starts_with("Manual") {
                    empty(
                        "Background history unavailable",
                        "Press Ctrl Shift V to save the current clipboard text.",
                        t,
                    )
                } else {
                    empty(
                        "No clips yet",
                        "Copy text, a link, an image or a file to see it here.",
                        t,
                    )
                }
            } else {
                self.clip_list(t, cx)
            };
        let status = if let Some(message) = h.message.or(s.warning) {
            message.to_owned()
        } else if h.recognizing {
            "Recognizing text locally…".into()
        } else if !h.marked.is_empty() {
            format!("{} marked · Ctrl Space to toggle", h.marked.len())
        } else if !s.enabled {
            "Clipboard History".into()
        } else if s.paused {
            "Recording paused".into()
        } else {
            format!(
                "{}{}",
                s.backend,
                if s.memory {
                    "  ·  Memory only"
                } else {
                    "  ·  Encrypted"
                }
            )
        };
        let primary = if self.menu.is_some() {
            Some("Select")
        } else if editing {
            Some("Save")
        } else if !s.enabled {
            None
        } else if !h.marked.is_empty() {
            Some("Copy Marked")
        } else if h.current().is_some() {
            Some("Copy & Close")
        } else if !s.paused && s.items.is_empty() {
            Some("Save Text")
        } else {
            None
        };
        div()
            .id("clipboard")
            .key_context("Clipboard")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.surface)
            .text_color(t.text())
            .font_family(font::FAMILY)
            .text_size(text::BODY)
            .border(size::BORDER)
            .border_color(t.border())
            .rounded(radius::WINDOW)
            .on_action(cx.listener(Self::clip_action))
            .on_action(cx.listener(Self::search_action))
            .child(
                div()
                    .h(size::HEADER_HEIGHT)
                    .flex_shrink_0()
                    .px(space::XL)
                    .flex()
                    .items_center()
                    .gap(space::L)
                    .child(
                        div()
                            .id("back")
                            .role(Role::Button)
                            .aria_label("Back")
                            .size(size::ICON)
                            .rounded_full()
                            .bg(t.selection())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.border_strong()))
                            .child("‹")
                            .on_click(cx.listener(|this, _, w, cx| this.clip_action(&Back, w, cx))),
                    )
                    .child(self.input.clone())
                    .when(s.enabled && !editing, |header| {
                        header.child(ui::pill(&t).child(self.clip_button(
                            h.filter.map_or("All Types", Kind::label),
                            &["Ctrl", "P"],
                            Filter,
                            &t,
                            cx,
                        )))
                    }),
            )
            .when_some(
                s.extension.filter(|stage| {
                    *stage != Stage::Active
                        && !s.items.is_empty()
                        && self.menu.is_none()
                        && !editing
                }),
                |root, stage| {
                    let (_, detail, label) = stage.instructions();
                    root.child(
                        div()
                            .px(space::XL)
                            .flex()
                            .items_center()
                            .gap(space::M)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(text::SMALL)
                                    .text_color(t.text_secondary())
                                    .child(detail),
                            )
                            .child(ui::pill(&t).child(self.clip_button(
                                label,
                                &[],
                                Extension(stage.request()),
                                &t,
                                cx,
                            ))),
                    )
                },
            )
            .child(body)
            .child(
                div()
                    .mx(space::M)
                    .my(space::M)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(space::M)
                    .child(
                        div()
                            .pl(space::M)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(text::SMALL)
                            .text_color(if h.message.is_some() || s.warning.is_some() {
                                t.red
                            } else {
                                t.text_secondary()
                            })
                            .child(status),
                    )
                    .when(s.enabled, |footer| {
                        footer.child(
                            ui::pill(&t)
                                .when_some(primary, |pill, label| {
                                    pill.child(self.clip_button(label, &["↵"], Enter, &t, cx))
                                })
                                .when(!editing, |pill| {
                                    pill.child(self.clip_button(
                                        "Actions",
                                        &["Ctrl", "K"],
                                        Actions,
                                        &t,
                                        cx,
                                    ))
                                }),
                        )
                    }),
            )
    }
}

fn swatch(c: u32, diameter: gpui::Pixels, t: Theme) -> Div {
    div()
        .size(diameter)
        .rounded_full()
        .border(size::BORDER)
        .border_color(t.border_strong())
        .bg(Theme::swatch(c))
}
fn empty(title: &'static str, detail: &'static str, t: Theme) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(space::M)
        .px(space::XL)
        .child(div().text_size(text::TITLE).child(title))
        .child(div().text_color(t.text_secondary()).child(detail))
}
fn preview(e: &Entry, t: Theme) -> Div {
    let elapsed = crate::search_state::now().saturating_sub(e.copied);
    let age = match elapsed {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", elapsed / 60),
        3600..86400 => format!("{} hr ago", elapsed / 3600),
        _ => format!("{} days ago", elapsed / 86400),
    };
    let area = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .p(space::XL)
        .gap(space::L)
        .overflow_hidden();
    let area = if let Some(image) = &e.preview {
        area.child(
            img(image.clone())
                .size_full()
                .object_fit(gpui::ObjectFit::Contain),
        )
    } else if let Some(c) = e.swatch() {
        area.items_center()
            .justify_center()
            .child(swatch(c, size::SWATCH, t))
            .child(e.text().trim().to_owned())
    } else {
        let value = e.text();
        let end = value.floor_char_boundary(8192.min(value.len()));
        area.child(
            div()
                .id(("preview", e.id))
                .overflow_y_scroll()
                .child(value[..end].to_owned())
                .when(end < value.len(), |d| d.child("…")),
        )
    };
    let mut info = div()
        .flex_shrink_0()
        .border_t(size::BORDER)
        .border_color(t.border())
        .p(space::XL)
        .flex()
        .flex_col()
        .gap(space::M)
        .text_size(text::SMALL)
        .child(
            div()
                .text_size(text::CAPTION)
                .text_color(t.text_secondary())
                .child("Information"),
        );
    let mut fields = vec![
        ("Type", e.kind.label().to_owned()),
        ("Last copied", age),
        ("Times copied", e.count.to_string()),
    ];
    if let Some(source) = &e.source {
        fields.insert(0, ("Application", source.clone()));
    }
    if !e.recognized.is_empty() {
        fields.push((
            "Recognized text",
            e.recognized
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect(),
        ));
    }
    if e.kind == Kind::Image {
        fields.push(("Size", format!("{} KiB", e.data.len().div_ceil(1024))));
    }
    for (name, value) in fields {
        info = info.child(
            div()
                .flex()
                .justify_between()
                .gap(space::M)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(t.text_secondary())
                        .child(name),
                )
                .child(div().truncate().child(value)),
        );
    }
    div()
        .border_l(size::BORDER)
        .border_color(t.border())
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(area)
        .child(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_all_terms_and_keeps_selection_across_capture() {
        let mut h = History::new(std::sync::mpsc::sync_channel(1).0);
        for (i, value) in ["pinned", "Project DÉMO", "https://example.org/project"]
            .iter()
            .enumerate()
        {
            let mut e = Entry::new("text/plain", value.as_bytes().to_vec(), None).unwrap();
            e.id = i as u64;
            e.pinned = i == 0;
            h.state.items.push(Arc::new(e));
        }
        h.refresh(Some(2));
        assert_eq!(h.selected, 2);
        assert_eq!(h.visual_row(), 3);
        h.query = "démo PROJECT".into();
        h.refresh(None);
        assert_eq!(h.rows.len(), 1);
        assert_eq!(h.current().unwrap().id, 1);
        h.filter = Some(Kind::Link);
        h.refresh(None);
        assert!(h.rows.is_empty());
        h.query.clear();
        h.refresh(None);
        assert_eq!(h.current().unwrap().id, 2);
        h.reset();
        assert!(h.current().is_none() && h.filter.is_none());
    }
}
