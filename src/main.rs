mod catalog;
mod clipboard;
mod clipboard_ui;
mod input;
mod ipc;
mod portal;
mod profiles;
mod scope;
mod search_state;
mod search_ui;
mod setup;
mod theme;
mod ui;
mod update;
mod update_ui;

use anyhow::{Context as _, Result, bail};
use catalog::{Hit, Snapshot};
use gpui::{
    AccessibleAction, AnyElement, App, Bounds, Context, Entity, Focusable, Global, KeyBinding,
    Pixels, Render, Role, ScrollStrategy, Subscription, UniformListScrollHandle, Window,
    WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div, img, point,
    prelude::*, size, uniform_list,
};
use input::TextInput;
use search_state::SearchState;
use search_ui::{Menu, SearchAction};
use serde_json::{Value, json};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use theme::{Theme, font, radius, space, text};

actions!(
    launcher,
    [Next, Previous, Launch, Dismiss, ToggleUpdate, Quit]
);

struct Runtime {
    restart: std::sync::mpsc::Sender<update::Restart>,
    view: Entity<Launcher>,
    window: Option<WindowHandle<Launcher>>,
    events: async_channel::Sender<portal::Event>,
    setup: Option<setup::State>,
}
impl Global for Runtime {}

struct Launcher {
    clip: clipboard_ui::History,
    input: Entity<TextInput>,
    catalog: Snapshot,
    results: Vec<Hit>,
    state: SearchState,
    saves: Option<async_channel::Sender<SearchState>>,
    storage_error: Option<String>,
    feedback: Option<ui::Toast>,
    menu: Option<Menu>,
    editing_alias: Option<String>,
    query: String,
    selected: usize,
    scroll: UniformListScrollHandle,
    error: Option<String>,
    updates: update_ui::Updates,
    render_count: u64,
    /// One-time message about desktop setup, such as the shortcut to use.
    notice: Option<ui::Toast>,
    _input_subscription: Subscription,
    window_subscriptions: Vec<Subscription>,
}

impl Launcher {
    fn new(
        clips: std::sync::mpsc::SyncSender<clipboard::Command>,
        mut catalog: Snapshot,
        state: SearchState,
        saves: Option<async_channel::Sender<SearchState>>,
        cx: &mut Context<Self>,
    ) -> Self {
        catalog.add_commands();
        catalog.apply_aliases(&state);
        let results = catalog.search("", &state);
        let input = cx.new(TextInput::new);
        let subscription = cx.observe(&input, |this, input, cx| {
            let query = input.read(cx).text().to_owned();
            if this.clip.open {
                this.clip_query(query, cx);
            } else if this.picking_profile() {
                this.filter_profiles(&query, cx);
            } else if this.editing_alias.is_none() && this.query != query {
                this.update_results(query, cx);
            }
        });
        Self {
            clip: clipboard_ui::History::new(clips),
            input,
            results,
            catalog,
            state,
            feedback: None,
            storage_error: saves
                .is_none()
                .then(|| "Cannot read search data. Changes are temporary.".into()),
            saves,
            menu: None,
            editing_alias: None,
            query: String::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            error: None,
            updates: Default::default(),
            render_count: 0,
            notice: None,
            _input_subscription: subscription,
            window_subscriptions: Vec::new(),
        }
    }

    fn update_results(&mut self, query: String, cx: &mut Context<Self>) {
        self.updates.open = false;
        self.menu = None;
        self.feedback = None;
        self.query = query;
        self.error = None;
        self.rerank(None, cx);
    }

    fn selected_app(&self) -> Option<&catalog::Application> {
        self.results
            .get(self.selected)
            .map(|hit| &self.catalog.apps[hit.index])
    }

    fn position_for(&self, id: &str) -> Option<usize> {
        self.results
            .iter()
            .position(|hit| self.catalog.apps[hit.index].id == id)
    }

    fn rerank(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        self.results = self.catalog.search(&self.query, &self.state);
        self.selected = selected.and_then(|id| self.position_for(&id)).unwrap_or(0);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Top);
        cx.notify();
    }

    fn refresh(&mut self, mut snapshot: Snapshot, cx: &mut Context<Self>) {
        let selected = self.selected_app().map(|app| app.id.clone());
        snapshot.add_commands();
        snapshot.apply_aliases(&self.state);
        self.catalog = snapshot;
        self.rerank(selected.clone(), cx);
        // Never retarget an open action menu if its app disappeared.
        if !self.clip.open
            && !self.picking_profile()
            && self.editing_alias.is_none()
            && self.selected_app().map(|app| &app.id) != selected.as_ref()
        {
            self.menu = None;
        }
    }

    fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.clip.reset();
        self.editing_alias = None;
        self.input.update(cx, |input, cx| {
            input.search_prompt = None;
            input.set_alias_mode(false);
            input.set_text(&query, window, cx);
        });
        self.update_results(query, cx);
    }

    fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title("klauncher");
        // Every show starts from an empty search, whichever way the last window closed.
        self.set_query(String::new(), window, cx);
        window.focus(&self.input.focus_handle(cx), cx);
        Theme::apply(window.appearance(), cx);
        self.window_subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    window.focus(&this.input.focus_handle(cx), cx);
                } else {
                    hide_after_focus_loss(window, cx);
                }
            }),
            // Follow the desktop's light or dark style while the window is open.
            cx.observe_window_appearance(window, |this, window, cx| {
                if Theme::apply(window.appearance(), cx) {
                    this.input.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            }),
        ];
        window.on_window_should_close(cx, |_, cx| {
            cx.update_global::<Runtime, _>(|runtime, _| runtime.window = None);
            true
        });
    }

    fn next(&mut self, _: &Next, _: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        self.updates.open = false;
        if let Some(menu) = &mut self.menu {
            menu.navigate(true);
            cx.notify();
            return;
        }
        self.selected = (self.selected + 1).min(self.results.len().saturating_sub(1));
        // Keep one row below the selection visible so the selection stays clear
        // of the floating action button.
        self.scroll
            .scroll_to_item(self.selected + 1, ScrollStrategy::Bottom);
        cx.notify();
    }

    fn previous(&mut self, _: &Previous, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        self.updates.open = false;
        if let Some(menu) = &mut self.menu {
            menu.navigate(false);
            cx.notify();
            return;
        }
        if self.selected == 0 && self.query.is_empty() && !self.state.history.is_empty() {
            self.search_action(&SearchAction::History, window, cx);
            return;
        }
        self.selected = self.selected.saturating_sub(1);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Top);
        cx.notify();
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        if self.updates.open {
            self.updates.open = false;
            cx.notify();
            return;
        }
        if self.menu.is_some() {
            self.close_menu(window, cx);
            return;
        }
        // Like Raycast, the first Escape clears the search and the next one hides.
        if !self.query.is_empty() {
            self.set_query(String::new(), window, cx);
            return;
        }
        self.close(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clip.open {
            self.set_query(String::new(), window, cx);
        }
        self.updates.open = false;
        self.notice = None;
        window.remove_window();
        cx.update_global::<Runtime, _>(|runtime, _| runtime.window = None);
    }

    /// Hides the window at once and starts the application in the background.
    /// A failed launch reopens the window with the error.
    fn launch(&mut self, _: &Launch, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        if self.updates.open {
            self.install_update(cx);
            return;
        }
        if let Some(menu) = &self.menu {
            if let Some(action) = menu.current() {
                self.search_action(&action, window, cx);
            }
            return;
        }
        let Some(app) = self.selected_app().cloned() else {
            self.set_query(String::new(), window, cx);
            return;
        };
        if app.id == catalog::CLIPBOARD_ID {
            self.open_clipboard(window, cx);
            return;
        }
        let profile = self
            .state
            .preferred_profiles
            .get(&app.id)
            .map(|p| p.id.clone());
        self.launch_app(app, profile, window, cx);
    }

    fn launch_app(
        &mut self,
        app: catalog::Application,
        profile: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = app.id.clone();
        let query = self.query.clone();
        self.error = None;
        self.close(window, cx);
        let profile_launch = profile.is_some();
        let task = cx
            .background_executor()
            .spawn(async move { catalog::launch(&app, profile.as_deref()) });
        cx.spawn(async move |view, cx| {
            let Err(error) = task.await else {
                let _ = view.update(cx, |this, cx| {
                    let selected = this.selected_app().map(|app| app.id.clone());
                    this.state.record(id, &query, search_state::now());
                    this.persist();
                    this.rerank(selected, cx);
                });
                return;
            };
            log::warn!("Launch failed: {error:#}");
            cx.update(|cx| {
                let restore = profile_launch && cx.global::<Runtime>().window.is_none();
                if show_window(cx).is_ok() {
                    if restore && let Some(handle) = cx.global::<Runtime>().window {
                        let _ = handle.update(cx, |this, window, cx| {
                            this.set_query(query, window, cx);
                            this.rerank(Some(id), cx);
                        });
                    }
                    let _ = view.update(cx, |this, cx| {
                        this.error = Some(error.to_string());
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// The bottom-left message. A launch failure takes priority over the
    /// first-run setup message.
    fn toast(&self) -> Option<ui::Toast> {
        self.error
            .clone()
            .map(ui::Toast::failure)
            .or_else(|| self.storage_error.clone().map(ui::Toast::failure))
            .or_else(|| self.feedback.clone())
            .or_else(|| self.notice.clone())
    }

    /// Names the list as Raycast does: every application before a search,
    /// matches during one.
    fn section_label(&self) -> &'static str {
        if self.query.trim().is_empty() {
            "Applications"
        } else {
            "Results"
        }
    }

    fn open_result(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Pointer and accessibility events can refer to the previous frame.
        // Resolve the displayed app again after typing or a catalog refresh.
        if self.menu.is_none()
            && !self.updates.open
            && let Some(position) = self.position_for(id)
        {
            self.selected = position;
            self.launch(&Launch, window, cx);
        }
    }

    fn row(&self, position: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = *Theme::global(cx);
        let hit = &self.results[position];
        let index = hit.index;
        let app = &self.catalog.apps[index];
        let selected = position == self.selected;
        let icon = if let Some(path) = &self.catalog.icons[index] {
            img(path.clone()).size(theme::size::ICON).into_any_element()
        } else {
            div()
                .size(theme::size::ICON)
                .rounded(radius::ICON_FALLBACK)
                .bg(theme.selection())
                .flex()
                .items_center()
                .justify_center()
                .text_size(text::CAPTION)
                .text_color(theme.text_secondary())
                .child(app.name.chars().next().unwrap_or('?').to_string())
                .into_any_element()
        };
        let weak = cx.weak_entity();
        let id = gpui::SharedString::from(app.id.clone());
        let click_id = id.clone();
        div()
            .id(id.clone())
            .role(Role::ListBoxOption)
            .accessibility_id(format!("app-{}", app.id))
            .aria_label(app.name.clone())
            .aria_selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_result(&click_id, window, cx);
            }))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_result(&id, window, cx);
                });
            })
            .h(theme::size::ROW_HEIGHT)
            .w_full()
            .px(space::M)
            .rounded(radius::ROW)
            .flex()
            .items_center()
            .gap(space::L)
            .cursor_pointer()
            .when(selected, |row| row.bg(theme.selection()))
            .when(!selected, |row| row.hover(|style| style.bg(theme.hover())))
            .child(icon)
            .child(self.result_label(app, hit, theme))
            .child(self.accessory(app, hit, theme))
            .into_any_element()
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count += 1;
        if self.clip.open {
            return self.render_clipboard(cx).into_any_element();
        }
        let theme = *Theme::global(cx);
        div()
            .id("launcher")
            .key_context("Launcher")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.surface)
            .text_color(theme.text())
            .font_family(font::FAMILY)
            .text_size(text::BODY)
            .border(theme::size::BORDER)
            .border_color(theme.border())
            .rounded(radius::WINDOW)
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::launch))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::search_action))
            .on_action(cx.listener(|this, _: &ToggleUpdate, _, cx| {
                if this.input.read(cx).is_composing()
                    || this.menu.is_some()
                    || this.updates.available.is_none()
                {
                    cx.propagate();
                } else {
                    this.updates.open = !this.updates.open;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .h(theme::size::HEADER_HEIGHT)
                    .flex_shrink_0()
                    .px(space::XL)
                    .flex()
                    .items_center()
                    .when(self.picking_profile(), |header| {
                        header.gap(space::L).child(
                            div()
                                .id("profile-back")
                                .role(Role::Button)
                                .aria_label("Back to applications")
                                .size(theme::size::ICON)
                                .rounded(radius::ICON_FALLBACK)
                                .bg(theme.selection())
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child("←")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.dismiss(&Dismiss, window, cx)
                                })),
                        )
                    })
                    .child(self.input.clone()),
            )
            .child(if let Some(menu) = &self.menu {
                menu.render(theme, cx).into_any_element()
            } else if self.results.is_empty() {
                self.empty_results(theme, cx).into_any_element()
            } else {
                // One empty trailing row lets the last result scroll above the
                // floating pills while the list still reaches the bottom edge.
                let list = uniform_list(
                    "applications",
                    self.results.len() + 1,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|position| {
                                if position < this.results.len() {
                                    this.row(position, cx)
                                } else {
                                    div().h(theme::size::ROW_HEIGHT).into_any_element()
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .px(space::M)
                .flex_1();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("section-label")
                            .role(Role::Label)
                            .aria_value(self.section_label())
                            .h(theme::size::SECTION_HEIGHT)
                            .flex_shrink_0()
                            .px(space::XL)
                            .flex()
                            .items_center()
                            .text_size(text::CAPTION)
                            .text_color(theme.text_secondary())
                            .child(self.section_label()),
                    )
                    .child(list)
                    .into_any_element()
            })
            .when_some(self.toast(), |root, toast| {
                root.child(
                    div()
                        .absolute()
                        .bottom(space::M)
                        .left(if self.updates.available.is_some() {
                            theme::size::PILL_HEIGHT + space::XL
                        } else {
                            space::M
                        })
                        .child(toast.render(&theme)),
                )
            })
            .when(!self.updates.open, |root| {
                root.child(self.action_bar(theme, cx))
            })
            .when(self.menu.is_none(), |root| {
                root.when_some(self.updates.available.as_ref(), |root, update| {
                    root.child(self.update_controls(update, theme, cx))
                })
            })
            .into_any_element()
    }
}

fn hide_window(cx: &mut App) {
    let window = cx.update_global::<Runtime, _>(|runtime, _| runtime.window.take());
    if let Some(window) = window {
        let _ = window.update(cx, |view, window, cx| {
            if view.clip.open {
                view.set_query(String::new(), window, cx);
            }
            window.remove_window()
        });
    }
}

/// How long the window may stay inactive before it hides. On X11 a desktop key
/// grab, such as the Alt+Space shortcut itself, briefly takes focus. The delay
/// lets that shortcut toggle the window instead of hiding and reopening it.
const FOCUS_LOSS_GRACE: std::time::Duration = std::time::Duration::from_millis(150);

/// Hides the window, as Raycast does, when the user clicks or switches away.
fn hide_after_focus_loss(window: &mut Window, cx: &mut App) {
    let Some(handle) = window.window_handle().downcast::<Launcher>() else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(FOCUS_LOSS_GRACE).await;
        cx.update(|cx| {
            let still_inactive = handle
                .update(cx, |_, window, _| !window.is_window_active())
                .unwrap_or(false);
            if still_inactive && cx.global::<Runtime>().window == Some(handle) {
                hide_window(cx);
            }
        });
    })
    .detach();
}

fn unix_micros() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_micros())
}

/// Logs, at debug level, when the first frame of a new window was drawn and
/// when the compositor asked for the frame after it.
fn trace_first_frame(window: WindowHandle<Launcher>, started: Instant, cx: &mut App) {
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let _ = window.update(cx, |_, window, _| {
        window.on_next_frame(move |window, _| {
            let first_frame = started.elapsed();
            window.on_next_frame(move |_, _| {
                log::debug!(
                    "show timing: first frame {first_frame:?}, next frame {:?}, unix_us={}",
                    started.elapsed(),
                    unix_micros()
                );
            });
        });
    });
}

/// Places the window in the upper third of the primary display. X11 window
/// managers honor the position; Wayland compositors choose their own.
fn launcher_bounds(cx: &App) -> Bounds<Pixels> {
    let window = size(theme::size::WINDOW_WIDTH, theme::size::WINDOW_HEIGHT);
    let Some(display) = cx.primary_display() else {
        return Bounds::centered(None, window, cx);
    };
    let area = display.visible_bounds();
    let window = window.min(&area.size);
    let origin = point(
        area.origin.x + (area.size.width - window.width) / 2.,
        area.origin.y + (area.size.height - window.height) * theme::size::WINDOW_TOP_FRACTION,
    );
    Bounds::new(origin, window)
}

fn show_window(cx: &mut App) -> Result<()> {
    let started = Instant::now();
    cx.global::<Runtime>().view.read(cx).check_updates_on_open();
    if let Some(window) = cx.global::<Runtime>().window
        && window
            .update(cx, |view, window, cx| {
                window.activate_window();
                window.focus(&view.input.focus_handle(cx), cx);
            })
            .is_ok()
    {
        return Ok(());
    }
    let view = cx.global::<Runtime>().view.clone();
    let bounds = launcher_bounds(cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(setup::APP_ID.into()),
            is_resizable: false,
            ..Default::default()
        },
        |window, cx| {
            log::debug!("show timing: native window {:?}", started.elapsed());
            view.update(cx, |view, cx| view.attach(window, cx));
            view
        },
    )?;
    log::debug!("show timing: open_window {:?}", started.elapsed());
    trace_first_frame(window, started, cx);
    cx.update_global::<Runtime, _>(|runtime, _| runtime.window = Some(window));
    Ok(())
}

fn status(cx: &mut App) -> Value {
    let window = cx.global::<Runtime>().window;
    let (visible, active, focused) = window
        .and_then(|window| {
            window
                .update(cx, |view, window, cx| {
                    (
                        true,
                        window.is_window_active(),
                        view.input.focus_handle(cx).is_focused(window),
                    )
                })
                .ok()
        })
        .unwrap_or((false, false, false));
    let view = cx.global::<Runtime>().view.read(cx);
    json!({"version":env!("CARGO_PKG_VERSION"), "pid":std::process::id(), "backend":cx.compositor_name(), "visible":visible,
        "active":active,"input_focused":focused,"query":view.query,
        "clipboard_open":visible && view.clip.open,"clipboard_enabled":view.clip.state.enabled,"clipboard_paused":view.clip.state.paused,
        "applications":view.catalog.apps.len().saturating_sub(1),"matches":view.results.len(),
        "selected":view.selected_app().map(|app| &app.id),
        "menu":view.menu.as_ref().map(|menu| &menu.title),
        "sensitivity":view.state.sensitivity, "storage_error":view.storage_error,
        "launch_error":view.error,"render_count":view.render_count,
        "setup":cx.global::<Runtime>().setup})
}

/// Runs first-run setup off the UI thread and starts the portal listener
/// when setup chose it. Results arrive as [`portal::Event`]s.
fn start_integration(cx: &mut App, first_run: bool) {
    let events = cx.global::<Runtime>().events.clone();
    cx.background_executor()
        .spawn(async move {
            if first_run && let Some(result) = setup::ensure() {
                let notice = match result {
                    Ok(state) => {
                        log::info!("Desktop setup: {}", state.summary());
                        state.toast()
                    }
                    Err(error) => ui::Toast::failure(format!("Shortcut setup failed: {error:#}")),
                };
                let _ = events.send(portal::Event::Notice(notice)).await;
            }
            let state = setup::load();
            if matches!(&state, Some(state) if state.shortcut == setup::Shortcut::Portal) {
                portal::listen(events.clone());
            }
            let _ = events.send(portal::Event::Setup(state)).await;
        })
        .detach();
}

fn handle_event(event: portal::Event, cx: &mut App) {
    match event {
        portal::Event::Toggle => {
            handle_command(ipc::Command::Toggle, cx);
        }
        portal::Event::Setup(state) => {
            cx.update_global::<Runtime, _>(|runtime, _| runtime.setup = state);
        }
        portal::Event::Notice(notice) => {
            let view = cx.global::<Runtime>().view.clone();
            view.update(cx, |view, cx| {
                view.notice = Some(notice);
                cx.notify();
            });
        }
    }
}

fn handle_command(command: ipc::Command, cx: &mut App) -> Value {
    log::debug!("command received, unix_us={}", unix_micros());
    match command {
        ipc::Command::Show {
            query,
            activation_token,
        } => {
            if activation_token.is_some() {
                log::debug!(
                    "External activation token forwarding is not available through this GPUI API"
                );
            }
            if let Err(error) = show_window(cx) {
                return json!({"error":error.to_string()});
            }
            if let (Some(query), Some(window)) = (query, cx.global::<Runtime>().window) {
                let _ = window.update(cx, |view, window, cx| {
                    view.set_query(query, window, cx);
                });
            }
        }
        ipc::Command::Clipboard | ipc::Command::ClipboardToggle => {
            if matches!(command, ipc::Command::ClipboardToggle)
                && cx.global::<Runtime>().window.is_some()
                && cx.global::<Runtime>().view.read(cx).clip.open
            {
                hide_window(cx);
            } else {
                if let Err(error) = show_window(cx) {
                    return json!({"error":error.to_string()});
                }
                if let Some(window) = cx.global::<Runtime>().window {
                    let _ = window.update(cx, |view, w, cx| view.open_clipboard(w, cx));
                }
            }
        }
        ipc::Command::ClipboardPause { paused: p } => {
            let clip = &cx.global::<Runtime>().view.read(cx).clip;
            if !clip.state.enabled {
                return json!({"error":"Enable Clipboard History in klauncher first"});
            }
            if clip.send.try_send(clipboard::Command::Pause(p)).is_err() {
                return json!({"error":"Clipboard service busy"});
            }
            return json!({"requested":true});
        }
        ipc::Command::Toggle => {
            if cx.global::<Runtime>().window.is_some() {
                hide_window(cx);
            } else if let Err(error) = show_window(cx) {
                return json!({"error":error.to_string()});
            }
        }
        ipc::Command::Hide => hide_window(cx),
        ipc::Command::Background | ipc::Command::Status => {}
        ipc::Command::Reload => start_integration(cx, false),
        ipc::Command::Quit => {
            cx.quit();
            return json!({"quitting":true});
        }
    }
    status(cx)
}

fn parse_args() -> Result<Option<ipc::Command>> {
    let mut args = std::env::args().skip(1);
    let mut command = ipc::Command::Show {
        query: None,
        activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
    };
    while let Some(arg) = args.next() {
        command = match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "klauncher — native application launcher\n\nUsage: klauncher [--show | --toggle | --hide | --background | --status | --quit]\n       klauncher --clipboard | --clipboard-toggle | --clipboard-pause | --clipboard-resume\n       klauncher --install-clipboard-extension\n       klauncher --query TEXT\n       klauncher --list [QUERY]\n       klauncher --setup | --remove-setup\n\nKeyboard: type to search, ↑/↓ to select, Enter to open, Esc to clear or hide, Ctrl+K for actions, Ctrl+H for history, Ctrl+Q to quit.\nClicking outside the window hides it.\n\nThe first run sets up Alt+Space and starts klauncher at login. --setup repeats\nthat, and --remove-setup reverts it. --background starts without a window."
                );
                return Ok(None);
            }
            "--list" => {
                let mut catalog = Snapshot::list();
                let state = SearchState::load()?;
                catalog.apply_aliases(&state);
                let query = args.collect::<Vec<_>>().join(" ");
                let matches: Vec<_> = catalog
                    .search(&query, &state)
                    .into_iter()
                    .map(|hit| &catalog.apps[hit.index])
                    .collect();
                println!("{}", serde_json::to_string_pretty(&matches)?);
                return Ok(None);
            }
            "--show" => ipc::Command::Show {
                query: None,
                activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
            },
            "--install-clipboard-extension" => {
                clipboard::extension::install()?;
                println!(
                    "Installed klauncher Clipboard for GNOME Shell 50. Sign out and back in, then enable klauncher Clipboard in Extensions."
                );
                return Ok(None);
            }
            "--clipboard" => ipc::Command::Clipboard,
            "--clipboard-toggle" => ipc::Command::ClipboardToggle,
            "--clipboard-pause" => ipc::Command::ClipboardPause { paused: true },
            "--clipboard-resume" => ipc::Command::ClipboardPause { paused: false },
            "--toggle" => ipc::Command::Toggle,
            "--background" => ipc::Command::Background,
            "--setup" => {
                let state = setup::run()?;
                println!("{}", state.summary());
                // A running process rereads the setup; otherwise start one so
                // the shortcut works now rather than after the next login.
                if ipc::start(&ipc::Command::Reload).is_err() {
                    use std::os::unix::process::CommandExt;
                    std::process::Command::new(setup::executable()?)
                        .arg("--background")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .process_group(0)
                        .spawn()
                        .context("Could not start klauncher in the background")?;
                }
                return Ok(None);
            }
            "--remove-setup" => {
                for line in setup::remove()? {
                    println!("{line}");
                }
                return Ok(None);
            }
            "--hide" => ipc::Command::Hide,
            "--status" => ipc::Command::Status,
            "--quit" => ipc::Command::Quit,
            "--query" => ipc::Command::Show {
                query: Some(args.next().context("--query needs text")?),
                activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
            },
            _ => bail!("Unknown argument: {arg}"),
        };
    }
    Ok(Some(command))
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,klauncher=info"),
    )
    .init();
    let Some(command) = parse_args()? else {
        return Ok(());
    };
    let server = match ipc::start(&command)? {
        ipc::Instance::Forwarded(response) => {
            println!("{}", serde_json::to_string_pretty(&response)?);
            if let Some(error) = response.get("error").and_then(Value::as_str) {
                bail!("{error}");
            }
            return Ok(());
        }
        ipc::Instance::Primary(server) => server,
    };
    let requests = server.requests.clone();
    let clipboard = clipboard::Service::start();
    let clips = clipboard.send.clone();
    let updates = clipboard.updates.clone();
    let catalogs = catalog::watch();
    let catalog = catalogs.recv_blocking()?;
    log::info!("Discovered {} applications", catalog.apps.len());
    let (reports, storage_reports) = async_channel::bounded(1);
    let (state, writer) = match SearchState::load() {
        Ok(state) => (state, Some(search_state::Writer::start(reports))),
        Err(err) => {
            log::warn!("Search data unavailable: {err:#}");
            (SearchState::default(), None)
        }
    };
    let saves = writer.as_ref().map(|w| w.queue.clone());
    let (restart, restarting) = std::sync::mpsc::channel();
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_app_identity(setup::APP_ID, "klauncher");
        font::load(cx);
        Theme::apply(cx.window_appearance(), cx);
        input::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("down", Next, Some("Launcher")),
            KeyBinding::new("up", Previous, Some("Launcher")),
            KeyBinding::new("enter", Launch, Some("Launcher")),
            KeyBinding::new("escape", Dismiss, Some("Launcher")),
            KeyBinding::new("ctrl-u", ToggleUpdate, Some("Launcher")),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        search_ui::bind_keys(cx);
        clipboard_ui::bind_keys(cx);
        let view = cx.new(|cx| Launcher::new(clips, catalog, state, saves, cx));
        let launcher = view.clone();
        cx.spawn(async move |cx| {
            while let Ok(state) = updates.recv().await {
                launcher.update(cx, |view, cx| view.clip_update(state, cx));
            }
        })
        .detach();
        let launcher = view.clone();
        cx.spawn(async move |cx| {
            while let Ok(error) = storage_reports.recv().await {
                launcher.update(cx, |view, cx| {
                    view.storage_error = error;
                    cx.notify();
                });
            }
        })
        .detach();
        view.update(cx, Launcher::watch_updates);
        let launcher = view.clone();
        cx.spawn(async move |cx| {
            while let Ok(snapshot) = catalogs.recv().await {
                launcher.update(cx, |view, cx| view.refresh(snapshot, cx));
            }
        })
        .detach();
        let (events, event_receiver) = async_channel::bounded(8);
        cx.set_global(Runtime {
            restart,
            view,
            window: None,
            events,
            setup: None,
        });
        start_integration(cx, true);
        cx.spawn(async move |cx| {
            while let Ok(event) = event_receiver.recv().await {
                cx.update(|cx| handle_event(event, cx));
            }
        })
        .detach();
        let response = handle_command(command, cx);
        if let Some(error) = response.get("error").and_then(Value::as_str) {
            log::error!("{error}");
            cx.quit();
        }
        cx.spawn(async move |cx| {
            while let Ok(request) = requests.recv().await {
                let response = cx.update(|cx| handle_command(request.command, cx));
                let _ = request.reply.send(response);
            }
        })
        .detach();
    });
    clipboard.finish();
    if let Some(writer) = writer {
        writer.finish();
    }
    drop(server);
    if let Ok(restart) = restarting.try_recv() {
        use std::os::unix::process::CommandExt;
        let (path, mode) = match restart {
            update::Restart::Show(path) => (path, "--show"),
            update::Restart::Background(path) => (path, "--background"),
        };
        let mut command = std::process::Command::new(path);
        command.arg(mode);
        return Err(command.exec()).context("Restart klauncher");
    }
    Ok(())
}
